use crate::auth::{redact_error_message, AuthManager};
use crate::db::Database;
use crate::models::NodeHealthCheckRow;
use crate::proxy_pool::{normalize_country_code, region_label, ProxyPoolService};
use chrono::Utc;
use rand::RngCore;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct EgressInfo {
    pub ip: String,
    pub country_code: Option<String>,
    pub region: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct UdpCheckResult {
    pub node_id: String,
    pub port: Option<u16>,
    pub listener_up: bool,
    pub udp_ok: Option<bool>,
    pub checked_at: String,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PortProbeResult {
    pub listener_up: bool,
    pub proxy_connectivity_ok: bool,
    pub http_ok: bool,
    pub socks5_ok: bool,
    pub udp_ok: Option<bool>,
    pub latency_ms: Option<i64>,
    pub test_target: String,
    pub egress_ip: Option<String>,
    pub egress_country_code: Option<String>,
    pub egress_region: Option<String>,
    pub error_code: Option<String>,
    pub error_message_redacted: Option<String>,
}

pub struct HealthChecker {
    db: Database,
    auth: Arc<AuthManager>,
    proxy_pool: OnceLock<Arc<ProxyPoolService>>,
}

impl HealthChecker {
    pub fn new(db: Database, auth: Arc<AuthManager>) -> Self {
        Self {
            db,
            auth,
            proxy_pool: OnceLock::new(),
        }
    }

    pub fn attach_proxy_pool(&self, pool: Arc<ProxyPoolService>) {
        let _ = self.proxy_pool.set(pool);
    }

    /// Performs a comprehensive 3-tier health check on a node's local Mixed port:
    /// 1. listener_up (TCP port accepting connections)
    /// 2. proxy_connectivity_ok (both HTTP proxy and SOCKS5 proxy authenticated tests)
    /// 3. optional egress_ip query through the proxy
    pub async fn check_node(&self, node_id: &str, check_egress: bool) -> anyhow::Result<NodeHealthCheckRow> {
        let settings = self.db.get_settings()?;
        let port_alloc = self.db.get_port_for_node(node_id)?;
        let now = Utc::now().to_rfc3339();

        let Some(alloc) = port_alloc else {
            let row = NodeHealthCheckRow {
                id: Uuid::new_v4().to_string(),
                node_id: node_id.to_string(),
                checked_at: now,
                listener_status: "listener_down".to_string(),
                proxy_status: "skipped".to_string(),
                http_ok: false,
                socks5_ok: false,
                udp_ok: None,
                latency_ms: None,
                test_target: settings.health_check_target,
                egress_ip: None,
                egress_country_code: None,
                egress_region: None,
                error_code: Some("NO_PORT_ALLOCATED".to_string()),
                error_message_redacted: Some("节点尚未分配本地端口".to_string()),
            };
            let _ = self.db.insert_health_check(&row);
            return Ok(row);
        };

        let port = alloc.port;
        let connect_host = if settings.listen_ip == "0.0.0.0" || settings.listen_ip == "::" {
            "127.0.0.1".to_string()
        } else {
            settings.listen_ip.clone()
        };

        // 1. Check listener TCP status
        let listener_up = tokio::time::timeout(
            Duration::from_secs(2),
            TcpStream::connect((connect_host.as_str(), port)),
        )
        .await
        .map(|r| r.is_ok())
        .unwrap_or(false);

        if !listener_up {
            let row = NodeHealthCheckRow {
                id: Uuid::new_v4().to_string(),
                node_id: node_id.to_string(),
                checked_at: now,
                listener_status: "listener_down".to_string(),
                proxy_status: "proxy_failed".to_string(),
                http_ok: false,
                socks5_ok: false,
                udp_ok: None,
                latency_ms: None,
                test_target: settings.health_check_target,
                egress_ip: None,
                egress_country_code: None,
                egress_region: None,
                error_code: Some("LISTENER_NOT_OPEN".to_string()),
                error_message_redacted: Some(format!("本地端口 {} 未监听", port)),
            };
            let _ = self.db.insert_health_check(&row);
            return Ok(row);
        }

        let (proxy_user, proxy_pass) = self.auth.proxy_credentials();
        let creds = if settings.proxy_auth_enabled {
            Some((proxy_user.as_str(), proxy_pass.as_str()))
        } else {
            None
        };
        let target = settings.health_check_target.clone();

        // 2a. HTTP Proxy check
        let http_start = Instant::now();
        let http_res = test_http_proxy(&connect_host, port, creds, &target).await;
        let http_latency = http_start.elapsed().as_millis() as i64;
        let http_ok = http_res.is_ok();

        // 2b. SOCKS5 Proxy check
        let socks_start = Instant::now();
        let socks_res = test_socks5_proxy(&connect_host, port, creds, &target).await;
        let socks_latency = socks_start.elapsed().as_millis() as i64;
        let socks5_ok = socks_res.is_ok();

        let (proxy_status, latency_ms, error_code, error_msg) = if http_ok && socks5_ok {
            ("proxy_connectivity_ok".to_string(), Some((http_latency + socks_latency) / 2), None, None)
        } else if http_ok || socks5_ok {
            let lat = if http_ok { http_latency } else { socks_latency };
            let detail = match (&http_res, &socks_res) {
                (Err(e), Ok(_)) => format!("HTTP 代理失败: {}; SOCKS5 成功", redact_error_message(e)),
                (Ok(_), Err(e)) => format!("SOCKS5 代理失败: {}; HTTP 成功", redact_error_message(e)),
                _ => "部分协议失败".to_string(),
            };
            (
                "proxy_partial".to_string(),
                Some(lat),
                Some("PARTIAL_PROTOCOL_FAILURE".to_string()),
                Some(detail),
            )
        } else {
            let e1 = http_res.err().unwrap_or_default();
            let e2 = socks_res.err().unwrap_or_default();
            (
                "proxy_failed".to_string(),
                None,
                Some("PROXY_CONNECTIVITY_FAILED".to_string()),
                Some(redact_error_message(&format!("HTTP: {} | SOCKS5: {}", e1, e2))),
            )
        };

        // 3. Optional Egress Public IP & GeoIP region check + Real SOCKS5 UDP relay probe (run concurrently)
        let egress_fut = async {
            if check_egress && (http_ok || socks5_ok) {
                fetch_egress_info(&connect_host, port, creds, !http_ok && socks5_ok).await
            } else {
                None
            }
        };
        let udp_fut = async {
            if socks5_ok {
                Some(test_socks5_udp_proxy(&connect_host, port, creds).await.is_ok())
            } else {
                None
            }
        };
        let (egress_info, udp_ok) = tokio::join!(egress_fut, udp_fut);

        let (egress_ip, egress_country_code, egress_region) = match egress_info {
            Some(info) => (Some(info.ip), info.country_code, info.region),
            None => (None, None, None),
        };

        let row = NodeHealthCheckRow {
            id: Uuid::new_v4().to_string(),
            node_id: node_id.to_string(),
            checked_at: now,
            listener_status: "listener_up".to_string(),
            proxy_status,
            http_ok,
            socks5_ok,
            udp_ok,
            latency_ms,
            test_target: target,
            egress_ip,
            egress_country_code,
            egress_region,
            error_code,
            error_message_redacted: error_msg,
        };
        let _ = self.db.insert_health_check(&row);
        if let Some(ref ip) = row.egress_ip {
            let _ = self.db.update_node_egress(
                node_id,
                ip,
                row.egress_country_code.as_deref(),
                row.egress_region.as_deref(),
                &row.checked_at,
            );
        }
        if let Some(ok) = row.udp_ok {
            let _ = self.db.update_node_udp(node_id, ok, &row.checked_at);
        }
        if row.proxy_status == "proxy_connectivity_ok" {
            if let Some(pool) = self.proxy_pool.get() {
                pool.mark_recovered_by_health_check(port);
            }
        }
        Ok(row)
    }

    pub async fn check_listener_only(&self, host: &str, port: u16) -> bool {
        let connect_host = if host == "0.0.0.0" || host == "::" {
            "127.0.0.1"
        } else {
            host
        };
        tokio::time::timeout(
            Duration::from_secs(2),
            TcpStream::connect((connect_host, port)),
        )
        .await
        .map(|r| r.is_ok())
        .unwrap_or(false)
    }

    /// Fast, dedicated SOCKS5 `UDP ASSOCIATE` + dual-STUN probe for a single node without
    /// running HTTP/GeoIP checks. Persists verified `udp_ok` to `nodes` when listener is up.
    pub async fn check_node_udp_only(&self, node_id: &str) -> anyhow::Result<UdpCheckResult> {
        let settings = self.db.get_settings()?;
        let now = Utc::now().to_rfc3339();
        let Some(alloc) = self.db.get_port_for_node(node_id)? else {
            return Ok(UdpCheckResult {
                node_id: node_id.to_string(),
                port: None,
                listener_up: false,
                udp_ok: None,
                checked_at: now,
                error_message: Some("节点尚未分配本地端口".to_string()),
            });
        };

        let port = alloc.port;
        let connect_host = if settings.listen_ip == "0.0.0.0" || settings.listen_ip == "::" {
            "127.0.0.1".to_string()
        } else {
            settings.listen_ip.clone()
        };

        let listener_up = self.check_listener_only(&connect_host, port).await;
        if !listener_up {
            return Ok(UdpCheckResult {
                node_id: node_id.to_string(),
                port: Some(port),
                listener_up: false,
                udp_ok: None,
                checked_at: now,
                error_message: Some(format!("本地端口 {} 未监听", port)),
            });
        }

        let (proxy_user, proxy_pass) = self.auth.proxy_credentials();
        let creds = if settings.proxy_auth_enabled {
            Some((proxy_user.as_str(), proxy_pass.as_str()))
        } else {
            None
        };

        let (udp_ok, error_message) = match test_socks5_udp_proxy(&connect_host, port, creds).await
        {
            Ok(()) => (true, None),
            Err(e) => (false, Some(redact_error_message(&e))),
        };
        let _ = self.db.update_node_udp(node_id, udp_ok, &now);

        Ok(UdpCheckResult {
            node_id: node_id.to_string(),
            port: Some(port),
            listener_up: true,
            udp_ok: Some(udp_ok),
            checked_at: now,
            error_message,
        })
    }

    /// Probes an arbitrary local Mixed port (e.g. a proxy group port) for TCP listener,
    /// HTTP proxy, SOCKS5 proxy, and optional egress IP/GeoIP without persisting to `node_health_checks`.
    pub async fn check_port_direct(
        &self,
        port: u16,
        target_override: Option<&str>,
        check_egress: bool,
    ) -> anyhow::Result<PortProbeResult> {
        let settings = self.db.get_settings()?;
        let target = target_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or(settings.health_check_target);
        let connect_host = if settings.listen_ip == "0.0.0.0" || settings.listen_ip == "::" {
            "127.0.0.1".to_string()
        } else {
            settings.listen_ip.clone()
        };

        let listener_up = tokio::time::timeout(
            Duration::from_secs(2),
            TcpStream::connect((connect_host.as_str(), port)),
        )
        .await
        .map(|r| r.is_ok())
        .unwrap_or(false);

        if !listener_up {
            return Ok(PortProbeResult {
                listener_up: false,
                proxy_connectivity_ok: false,
                http_ok: false,
                socks5_ok: false,
                udp_ok: None,
                latency_ms: None,
                test_target: target,
                egress_ip: None,
                egress_country_code: None,
                egress_region: None,
                error_code: Some("LISTENER_NOT_OPEN".to_string()),
                error_message_redacted: Some(format!("本地端口 {} 未监听", port)),
            });
        }

        let (proxy_user, proxy_pass) = self.auth.proxy_credentials();
        let creds = if settings.proxy_auth_enabled {
            Some((proxy_user.as_str(), proxy_pass.as_str()))
        } else {
            None
        };

        let http_start = Instant::now();
        let http_res = test_http_proxy(&connect_host, port, creds, &target).await;
        let http_latency = http_start.elapsed().as_millis() as i64;
        let http_ok = http_res.is_ok();

        let socks_start = Instant::now();
        let socks_res = test_socks5_proxy(&connect_host, port, creds, &target).await;
        let socks_latency = socks_start.elapsed().as_millis() as i64;
        let socks5_ok = socks_res.is_ok();

        let (proxy_connectivity_ok, latency_ms, error_code, error_message_redacted) =
            if http_ok && socks5_ok {
                (true, Some((http_latency + socks_latency) / 2), None, None)
            } else if http_ok || socks5_ok {
                let lat = if http_ok { http_latency } else { socks_latency };
                let detail = match (&http_res, &socks_res) {
                    (Err(e), Ok(_)) => {
                        format!("HTTP 代理失败: {}; SOCKS5 成功", redact_error_message(e))
                    }
                    (Ok(_), Err(e)) => {
                        format!("SOCKS5 代理失败: {}; HTTP 成功", redact_error_message(e))
                    }
                    _ => "部分协议失败".to_string(),
                };
                (
                    false,
                    Some(lat),
                    Some("PARTIAL_PROTOCOL_FAILURE".to_string()),
                    Some(detail),
                )
            } else {
                let e1 = http_res.err().unwrap_or_default();
                let e2 = socks_res.err().unwrap_or_default();
                (
                    false,
                    None,
                    Some("PROXY_CONNECTIVITY_FAILED".to_string()),
                    Some(redact_error_message(&format!(
                        "HTTP: {} | SOCKS5: {}",
                        e1, e2
                    ))),
                )
            };

        let egress_fut = async {
            if check_egress && (http_ok || socks5_ok) {
                fetch_egress_info(&connect_host, port, creds, !http_ok && socks5_ok).await
            } else {
                None
            }
        };
        let udp_fut = async {
            if socks5_ok {
                Some(test_socks5_udp_proxy(&connect_host, port, creds).await.is_ok())
            } else {
                None
            }
        };
        let (egress_info, udp_ok) = tokio::join!(egress_fut, udp_fut);
        let (egress_ip, egress_country_code, egress_region) = match egress_info {
            Some(info) => (Some(info.ip), info.country_code, info.region),
            None => (None, None, None),
        };

        Ok(PortProbeResult {
            listener_up: true,
            proxy_connectivity_ok,
            http_ok,
            socks5_ok,
            udp_ok,
            latency_ms,
            test_target: target,
            egress_ip,
            egress_country_code,
            egress_region,
            error_code,
            error_message_redacted,
        })
    }
}

fn format_host_port(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{}]:{}", host, port)
    } else {
        format!("{}:{}", host, port)
    }
}

async fn test_http_proxy(
    host: &str,
    port: u16,
    creds: Option<(&str, &str)>,
    target_url: &str,
) -> Result<(), String> {
    let proxy_url = format!("http://{}", format_host_port(host, port));
    let mut proxy = reqwest::Proxy::all(&proxy_url).map_err(|e| e.to_string())?;
    if let Some((user, pass)) = creds {
        proxy = proxy.basic_auth(user, pass);
    }
    let client = reqwest::Client::builder()
        .proxy(proxy)
        .timeout(Duration::from_secs(10))
        .connect_timeout(Duration::from_secs(6))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(target_url)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let code = resp.status().as_u16();
    if (200..400).contains(&code) {
        Ok(())
    } else {
        Err(format!("HTTP status {}", code))
    }
}

async fn test_socks5_proxy(
    host: &str,
    port: u16,
    creds: Option<(&str, &str)>,
    target_url: &str,
) -> Result<(), String> {
    let proxy_url = match creds {
        Some((user, pass)) => format!("socks5h://{}:{}@{}", user, pass, format_host_port(host, port)),
        None => format!("socks5h://{}", format_host_port(host, port)),
    };
    let proxy = reqwest::Proxy::all(&proxy_url).map_err(|e| e.to_string())?;
    let client = reqwest::Client::builder()
        .proxy(proxy)
        .timeout(Duration::from_secs(10))
        .connect_timeout(Duration::from_secs(6))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(target_url)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let code = resp.status().as_u16();
    if (200..400).contains(&code) {
        Ok(())
    } else {
        Err(format!("HTTP status {}", code))
    }
}

const STUN_MAGIC_COOKIE: u32 = 0x2112_A442;
const STUN_TARGETS: &[(&str, u16)] = &[
    ("stun.cloudflare.com", 3478),
    ("stun.l.google.com", 19302),
];

fn build_stun_binding_request(tx_id: &[u8; 12]) -> [u8; 20] {
    let mut buf = [0u8; 20];
    buf[0..2].copy_from_slice(&0x0001u16.to_be_bytes()); // Binding Request
    buf[2..4].copy_from_slice(&0x0000u16.to_be_bytes()); // Message Length = 0
    buf[4..8].copy_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
    buf[8..20].copy_from_slice(tx_id);
    buf
}

fn build_socks5_udp_domain_packet(host: &str, port: u16, payload: &[u8]) -> Vec<u8> {
    let host_bytes = host.as_bytes();
    let mut pkt = Vec::with_capacity(4 + 1 + host_bytes.len() + 2 + payload.len());
    pkt.extend_from_slice(&[0x00, 0x00, 0x00, 0x03]); // RSV=0, FRAG=0, ATYP=Domain
    pkt.push(host_bytes.len().min(255) as u8);
    pkt.extend_from_slice(&host_bytes[..host_bytes.len().min(255)]);
    pkt.extend_from_slice(&port.to_be_bytes());
    pkt.extend_from_slice(payload);
    pkt
}

fn strip_socks5_udp_header(datagram: &[u8]) -> Option<&[u8]> {
    if datagram.len() < 4 || datagram[0] != 0x00 || datagram[1] != 0x00 || datagram[2] != 0x00 {
        return None;
    }
    let header_len = match datagram[3] {
        0x01 => 4 + 4 + 2, // IPv4
        0x03 => {
            if datagram.len() < 5 {
                return None;
            }
            4 + 1 + (datagram[4] as usize) + 2 // Domain
        }
        0x04 => 4 + 16 + 2, // IPv6
        _ => return None,
    };
    if datagram.len() < header_len {
        return None;
    }
    Some(&datagram[header_len..])
}

fn is_valid_stun_binding_response(payload: &[u8], expected_tx_ids: &[[u8; 12]]) -> bool {
    if payload.len() < 20 {
        return false;
    }
    let msg_type = u16::from_be_bytes([payload[0], payload[1]]);
    let magic = u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]);
    if msg_type != 0x0101 || magic != STUN_MAGIC_COOKIE {
        return false;
    }
    expected_tx_ids.iter().any(|tx| &payload[8..20] == tx)
}

/// Verifies true end-to-end UDP relay capability through a local SOCKS5/Mixed port using
/// RFC 1928 `UDP ASSOCIATE` (with optional RFC 1929 username/password auth) and dual-target
/// RFC 5389 STUN Binding Requests (`stun.cloudflare.com:3478` + `stun.l.google.com:19302`).
pub(crate) async fn test_socks5_udp_proxy(
    host: &str,
    port: u16,
    creds: Option<(&str, &str)>,
) -> Result<(), String> {
    test_socks5_udp_proxy_with_targets(host, port, creds, STUN_TARGETS, Duration::from_millis(3500))
        .await
}

async fn test_socks5_udp_proxy_with_targets(
    host: &str,
    port: u16,
    creds: Option<(&str, &str)>,
    targets: &[(&str, u16)],
    total_timeout: Duration,
) -> Result<(), String> {
    let deadline = Instant::now() + total_timeout;

    // 1. Open SOCKS5 TCP control channel (must remain open for the lifetime of the UDP association)
    let mut tcp = tokio::time::timeout(
        Duration::from_secs(3),
        TcpStream::connect((host, port)),
    )
    .await
    .map_err(|_| "SOCKS5 TCP connect timeout".to_string())?
    .map_err(|e| format!("SOCKS5 TCP connect failed: {}", e))?;

    let peer_ip = tcp
        .peer_addr()
        .map(|a| a.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));

    // 2. Method negotiation + optional RFC 1929 auth
    let handshake_timeout = Duration::from_secs(2);
    tokio::time::timeout(handshake_timeout, async {
        if let Some((user, pass)) = creds {
            tcp.write_all(&[0x05, 0x02, 0x00, 0x02])
                .await
                .map_err(|e| format!("SOCKS5 greeting write failed: {}", e))?;
            let mut resp = [0u8; 2];
            tcp.read_exact(&mut resp)
                .await
                .map_err(|e| format!("SOCKS5 greeting read failed: {}", e))?;
            if resp[0] != 0x05 {
                return Err(format!("Invalid SOCKS version: {}", resp[0]));
            }
            match resp[1] {
                0x00 => {}
                0x02 => {
                    let u = user.as_bytes();
                    let p = pass.as_bytes();
                    if u.len() > 255 || p.len() > 255 {
                        return Err("SOCKS5 credentials exceed 255 bytes".to_string());
                    }
                    let mut auth_req = Vec::with_capacity(3 + u.len() + p.len());
                    auth_req.push(0x01);
                    auth_req.push(u.len() as u8);
                    auth_req.extend_from_slice(u);
                    auth_req.push(p.len() as u8);
                    auth_req.extend_from_slice(p);
                    tcp.write_all(&auth_req)
                        .await
                        .map_err(|e| format!("SOCKS5 auth write failed: {}", e))?;
                    let mut auth_resp = [0u8; 2];
                    tcp.read_exact(&mut auth_resp)
                        .await
                        .map_err(|e| format!("SOCKS5 auth read failed: {}", e))?;
                    if auth_resp[1] != 0x00 {
                        return Err(format!("SOCKS5 auth rejected: status {}", auth_resp[1]));
                    }
                }
                other => return Err(format!("SOCKS5 auth method unsupported: {}", other)),
            }
        } else {
            tcp.write_all(&[0x05, 0x01, 0x00])
                .await
                .map_err(|e| format!("SOCKS5 greeting write failed: {}", e))?;
            let mut resp = [0u8; 2];
            tcp.read_exact(&mut resp)
                .await
                .map_err(|e| format!("SOCKS5 greeting read failed: {}", e))?;
            if resp != [0x05, 0x00] {
                return Err(format!("SOCKS5 no-auth rejected: {:?}", resp));
            }
        }

        // 3. Send UDP ASSOCIATE request (CMD = 0x03)
        tcp.write_all(&[0x05, 0x03, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
            .await
            .map_err(|e| format!("SOCKS5 UDP ASSOCIATE write failed: {}", e))?;
        Ok::<(), String>(())
    })
    .await
    .map_err(|_| "SOCKS5 handshake timeout".to_string())??;

    // 4. Parse UDP ASSOCIATE reply -> relay SocketAddr
    let relay_addr: SocketAddr = tokio::time::timeout(handshake_timeout, async {
        let mut hdr = [0u8; 4];
        tcp.read_exact(&mut hdr)
            .await
            .map_err(|e| format!("SOCKS5 UDP ASSOCIATE reply read failed: {}", e))?;
        if hdr[0] != 0x05 || hdr[1] != 0x00 {
            return Err(format!("SOCKS5 UDP ASSOCIATE rejected: rep={}", hdr[1]));
        }
        let relay_ip: IpAddr = match hdr[3] {
            0x01 => {
                let mut ip = [0u8; 4];
                tcp.read_exact(&mut ip)
                    .await
                    .map_err(|e| format!("SOCKS5 IPv4 read failed: {}", e))?;
                let v4 = Ipv4Addr::from(ip);
                if v4.is_unspecified() {
                    peer_ip
                } else {
                    IpAddr::V4(v4)
                }
            }
            0x04 => {
                let mut ip = [0u8; 16];
                tcp.read_exact(&mut ip)
                    .await
                    .map_err(|e| format!("SOCKS5 IPv6 read failed: {}", e))?;
                let v6 = Ipv6Addr::from(ip);
                if v6.is_unspecified() {
                    peer_ip
                } else {
                    IpAddr::V6(v6)
                }
            }
            0x03 => {
                let mut len = [0u8; 1];
                tcp.read_exact(&mut len)
                    .await
                    .map_err(|e| format!("SOCKS5 domain len read failed: {}", e))?;
                let mut domain = vec![0u8; len[0] as usize];
                tcp.read_exact(&mut domain)
                    .await
                    .map_err(|e| format!("SOCKS5 domain read failed: {}", e))?;
                String::from_utf8_lossy(&domain)
                    .parse::<IpAddr>()
                    .unwrap_or(peer_ip)
            }
            other => return Err(format!("Unsupported SOCKS5 ATYP: {}", other)),
        };
        let mut port_buf = [0u8; 2];
        tcp.read_exact(&mut port_buf)
            .await
            .map_err(|e| format!("SOCKS5 relay port read failed: {}", e))?;
        let relay_port = u16::from_be_bytes(port_buf);
        if relay_port == 0 {
            return Err("SOCKS5 relay returned port 0".to_string());
        }
        Ok::<SocketAddr, String>(SocketAddr::new(relay_ip, relay_port))
    })
    .await
    .map_err(|_| "SOCKS5 UDP ASSOCIATE reply timeout".to_string())??;

    // 5. Bind local UDP socket matching relay address family
    let bind_addr = if relay_addr.is_ipv6() {
        "[::]:0"
    } else {
        "0.0.0.0:0"
    };
    let udp = UdpSocket::bind(bind_addr)
        .await
        .map_err(|e| format!("Local UDP bind failed: {}", e))?;

    let mut tx_ids: Vec<[u8; 12]> = Vec::with_capacity(targets.len());
    let mut packets: Vec<Vec<u8>> = Vec::with_capacity(targets.len());
    {
        let mut rng = rand::thread_rng();
        for &(target_host, target_port) in targets {
            let mut tx = [0u8; 12];
            rng.fill_bytes(&mut tx);
            let stun_req = build_stun_binding_request(&tx);
            let pkt = build_socks5_udp_domain_packet(target_host, target_port, &stun_req);
            tx_ids.push(tx);
            packets.push(pkt);
        }
    }

    // Send initial wave to all STUN targets simultaneously
    for pkt in &packets {
        let _ = udp.send_to(pkt, relay_addr).await;
    }

    let retransmit_at = Instant::now() + Duration::from_millis(1200);
    let mut retransmitted = false;
    let mut recv_buf = [0u8; 2048];

    loop {
        let now = Instant::now();
        if now >= deadline {
            drop(tcp);
            return Err("SOCKS5 UDP STUN probe timed out".to_string());
        }
        let next_wait = if !retransmitted && now < retransmit_at {
            retransmit_at.min(deadline).saturating_duration_since(now)
        } else {
            deadline.saturating_duration_since(now)
        };

        match tokio::time::timeout(next_wait, udp.recv_from(&mut recv_buf)).await {
            Ok(Ok((n, _src))) => {
                if let Some(payload) = strip_socks5_udp_header(&recv_buf[..n]) {
                    if is_valid_stun_binding_response(payload, &tx_ids) {
                        drop(tcp);
                        return Ok(());
                    }
                }
            }
            Ok(Err(e)) => {
                drop(tcp);
                return Err(format!("UDP recv failed: {}", e));
            }
            Err(_) => {
                if !retransmitted && Instant::now() < deadline {
                    retransmitted = true;
                    for pkt in &packets {
                        let _ = udp.send_to(pkt, relay_addr).await;
                    }
                } else {
                    drop(tcp);
                    return Err("SOCKS5 UDP STUN probe timed out".to_string());
                }
            }
        }
    }
}

fn format_geoip_region(country_code: Option<&str>, country: Option<&str>, city: Option<&str>) -> Option<String> {
    let base_country = country_code
        .and_then(region_label)
        .map(|s| s.to_string())
        .or_else(|| {
            country
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
        })?;

    let cc_upper = country_code.map(|c| c.trim().to_uppercase());
    // City-state regions don't need redundant city suffixes like "香港 · 香港"
    if matches!(cc_upper.as_deref(), Some("HK" | "MO" | "SG")) {
        return Some(base_country);
    }

    if let Some(c) = city.map(str::trim).filter(|s| !s.is_empty()) {
        if !c.eq_ignore_ascii_case(&base_country)
            && !base_country.contains(c)
            && !c.contains(&base_country)
        {
            return Some(format!("{} · {}", base_country, c));
        }
    }
    Some(base_country)
}

fn parse_valid_ip(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    trimmed.parse::<IpAddr>().ok().map(|ip| ip.to_string())
}

async fn fetch_egress_info(
    host: &str,
    port: u16,
    creds: Option<(&str, &str)>,
    use_socks5: bool,
) -> Option<EgressInfo> {
    let proxy = if use_socks5 {
        let proxy_url = match creds {
            Some((user, pass)) => format!("socks5h://{}:{}@{}", user, pass, format_host_port(host, port)),
            None => format!("socks5h://{}", format_host_port(host, port)),
        };
        reqwest::Proxy::all(&proxy_url).ok()?
    } else {
        let proxy_url = format!("http://{}", format_host_port(host, port));
        let mut p = reqwest::Proxy::all(&proxy_url).ok()?;
        if let Some((user, pass)) = creds {
            p = p.basic_auth(user, pass);
        }
        p
    };

    let client = reqwest::Client::builder()
        .proxy(proxy)
        .timeout(Duration::from_secs(6))
        .connect_timeout(Duration::from_secs(4))
        .build()
        .ok()?;

    // Provider 1: ip-api.com (fast plain HTTP, returns Chinese country/city + countryCode + query IP)
    if let Ok(resp) = client
        .get("http://ip-api.com/json/?lang=zh-CN&fields=status,country,countryCode,regionName,city,query")
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<serde_json::Value>().await {
                if val.get("status").and_then(|v| v.as_str()) == Some("success") {
                    if let Some(ip) = val.get("query").and_then(|v| v.as_str()).and_then(parse_valid_ip) {
                        let cc = val
                            .get("countryCode")
                            .and_then(|v| v.as_str())
                            .and_then(normalize_country_code);
                        let country = val.get("country").and_then(|v| v.as_str());
                        let city = val.get("city").and_then(|v| v.as_str());
                        let region = format_geoip_region(cc.as_deref(), country, city);
                        return Some(EgressInfo {
                            ip,
                            country_code: cc,
                            region,
                        });
                    }
                }
            }
        }
    }

    // Provider 2: ipwho.is (HTTPS JSON with IP + country_code + city)
    if let Ok(resp) = client.get("https://ipwho.is/").send().await {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<serde_json::Value>().await {
                if val.get("success").and_then(|v| v.as_bool()) == Some(true) {
                    if let Some(ip) = val.get("ip").and_then(|v| v.as_str()).and_then(parse_valid_ip) {
                        let cc = val
                            .get("country_code")
                            .and_then(|v| v.as_str())
                            .and_then(normalize_country_code);
                        let country = val.get("country").and_then(|v| v.as_str());
                        let city = val.get("city").and_then(|v| v.as_str());
                        let region = format_geoip_region(cc.as_deref(), country, city);
                        return Some(EgressInfo {
                            ip,
                            country_code: cc,
                            region,
                        });
                    }
                }
            }
        }
    }

    // Provider 3: api.ipify.org (IP-only fallback)
    if let Ok(resp) = client
        .get("http://api.ipify.org?format=json")
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<serde_json::Value>().await {
                if let Some(ip) = val.get("ip").and_then(|v| v.as_str()).and_then(parse_valid_ip) {
                    return Some(EgressInfo {
                        ip,
                        country_code: None,
                        region: None,
                    });
                }
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_geoip_region_and_ip_validation() {
        assert_eq!(
            format_geoip_region(Some("HK"), Some("香港特别行政区"), Some("香港")),
            Some("香港".to_string())
        );
        assert_eq!(
            format_geoip_region(Some("JP"), Some("日本"), Some("东京")),
            Some("日本 · 东京".to_string())
        );
        assert_eq!(
            format_geoip_region(Some("UK"), Some("United Kingdom"), Some("London")),
            Some("英国 · London".to_string())
        );
        assert_eq!(
            format_geoip_region(Some("SG"), Some("Singapore"), Some("Singapore")),
            Some("新加坡".to_string())
        );
        assert_eq!(parse_valid_ip(" 203.0.113.42 \n"), Some("203.0.113.42".to_string()));
        assert_eq!(parse_valid_ip("not-an-ip"), None);
    }

    #[test]
    fn test_stun_and_socks5_udp_framing() {
        let tx = [1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let req = build_stun_binding_request(&tx);
        assert_eq!(&req[0..2], &[0x00, 0x01]);
        assert_eq!(&req[4..8], &STUN_MAGIC_COOKIE.to_be_bytes());
        assert_eq!(&req[8..20], &tx);

        // Wrap in SOCKS5 UDP domain packet and strip
        let pkt = build_socks5_udp_domain_packet("stun.cloudflare.com", 3478, &req);
        let stripped = strip_socks5_udp_header(&pkt).unwrap();
        assert_eq!(stripped, &req);

        // Valid STUN Binding Success Response
        let mut resp = [0u8; 20];
        resp[0..2].copy_from_slice(&0x0101u16.to_be_bytes());
        resp[4..8].copy_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
        resp[8..20].copy_from_slice(&tx);
        assert!(is_valid_stun_binding_response(&resp, &[tx]));
        assert!(!is_valid_stun_binding_response(&resp, &[[9u8; 12]]));
        assert!(!is_valid_stun_binding_response(&req, &[tx]));
    }

    #[tokio::test]
    async fn test_socks5_udp_probe_against_mock_relay_with_auth() {
        use tokio::net::TcpListener;

        let tcp_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let socks_port = tcp_listener.local_addr().unwrap().port();
        let udp_relay = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let relay_port = udp_relay.local_addr().unwrap().port();

        // Spawn mock SOCKS5 server requiring RFC 1929 auth ("u1" / "p1") + UDP ASSOCIATE
        let server_task = tokio::spawn(async move {
            let (mut stream, _) = tcp_listener.accept().await.unwrap();
            let mut g = [0u8; 4];
            stream.read_exact(&mut g).await.unwrap();
            assert_eq!(g[0], 0x05);
            // Select username/password auth (0x02)
            stream.write_all(&[0x05, 0x02]).await.unwrap();
            // Read RFC 1929 auth
            let mut ver_ulen = [0u8; 2];
            stream.read_exact(&mut ver_ulen).await.unwrap();
            let mut u = vec![0u8; ver_ulen[1] as usize];
            stream.read_exact(&mut u).await.unwrap();
            let mut plen = [0u8; 1];
            stream.read_exact(&mut plen).await.unwrap();
            let mut p = vec![0u8; plen[0] as usize];
            stream.read_exact(&mut p).await.unwrap();
            assert_eq!(u, b"u1");
            assert_eq!(p, b"p1");
            stream.write_all(&[0x01, 0x00]).await.unwrap();

            // Read UDP ASSOCIATE request
            let mut req = [0u8; 10];
            stream.read_exact(&mut req).await.unwrap();
            assert_eq!(req[1], 0x03);
            let mut rep = vec![0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0];
            rep.extend_from_slice(&relay_port.to_be_bytes());
            stream.write_all(&rep).await.unwrap();

            // Receive one STUN request on UDP relay and reply with valid STUN Binding Success Response
            let mut buf = [0u8; 1024];
            let (n, src) = udp_relay.recv_from(&mut buf).await.unwrap();
            let payload = strip_socks5_udp_header(&buf[..n]).unwrap();
            assert_eq!(&payload[0..2], &[0x00, 0x01]);
            let mut stun_resp = vec![0u8; 20];
            stun_resp[0..2].copy_from_slice(&0x0101u16.to_be_bytes());
            stun_resp[4..8].copy_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
            stun_resp[8..20].copy_from_slice(&payload[8..20]);
            let mut udp_reply = vec![0x00, 0x00, 0x00, 0x01, 1, 1, 1, 1, 0x0d, 0x96];
            udp_reply.extend_from_slice(&stun_resp);
            udp_relay.send_to(&udp_reply, src).await.unwrap();
            // Keep TCP open briefly
            let _ = tokio::time::sleep(Duration::from_millis(100)).await;
        });

        let res = test_socks5_udp_proxy_with_targets(
            "127.0.0.1",
            socks_port,
            Some(("u1", "p1")),
            &[("stun.mock.test", 3478)],
            Duration::from_secs(2),
        )
        .await;
        assert!(res.is_ok(), "Expected mock UDP probe to succeed: {:?}", res);
        server_task.await.unwrap();
    }
}

use crate::auth::{redact_error_message, redact_url};
use reqwest::redirect::Policy;
use serde::Serialize;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;
use url::Url;

const MAX_RESPONSE_BYTES: usize = 20 * 1024 * 1024; // 20 MB

#[derive(Debug, Clone, Serialize)]
pub struct FetchTestResult {
    pub ok: bool,
    pub resolved_url_redacted: String,
    pub http_status: Option<u16>,
    pub content_type: Option<String>,
    pub byte_size: usize,
    pub proxy_count: usize,
    pub protocols: std::collections::BTreeMap<String, usize>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone)]
pub struct FetchError {
    pub code: String,
    pub message: String,
}

pub struct SubscriptionFetcher {
    client: reqwest::Client,
}

impl SubscriptionFetcher {
    pub fn new() -> anyhow::Result<Self> {
        // Custom redirect policy: follow up to 5 redirects but check URL scheme at each hop
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(12))
            .redirect(Policy::none())
            .user_agent("clash-verge/v2.0.0")
            .build()?;
        Ok(Self { client })
    }

    pub fn resolve_url(
        source_type: &str,
        sub_store_ref: &str,
        sub_store_base_url: &str,
    ) -> Result<Url, FetchError> {
        let raw = if source_type == "direct_yaml"
            || sub_store_ref.starts_with("http://")
            || sub_store_ref.starts_with("https://")
        {
            sub_store_ref.trim().to_string()
        } else {
            let base = sub_store_base_url.trim_end_matches('/');
            let name = sub_store_ref.trim().trim_start_matches('/');
            format!("{}/download/{}?target=ClashMeta", base, name)
        };

        let url = Url::parse(&raw).map_err(|_| FetchError {
            code: "INVALID_SUBSCRIPTION_URL".to_string(),
            message: "订阅地址格式无效".to_string(),
        })?;

        if url.scheme() != "http" && url.scheme() != "https" {
            return Err(FetchError {
                code: "SSRF_SCHEME_BLOCKED".to_string(),
                message: "仅允许 http/https 协议的订阅地址".to_string(),
            });
        }
        Ok(url)
    }

    /// Validates target URL against SSRF rules.
    /// Allows configured local Sub-Store host:port explicitly.
    pub async fn validate_ssrf(
        url: &Url,
        sub_store_base_url: &str,
    ) -> Result<(), FetchError> {
        if url.scheme() != "http" && url.scheme() != "https" {
            return Err(FetchError {
                code: "SSRF_SCHEME_BLOCKED".to_string(),
                message: "仅允许 http/https 协议".to_string(),
            });
        }

        let host = url.host_str().ok_or_else(|| FetchError {
            code: "INVALID_SUBSCRIPTION_URL".to_string(),
            message: "订阅地址缺少主机名".to_string(),
        })?;
        let port = url.port_or_known_default().unwrap_or(80);

        // Explicit allowlist for configured local Sub-Store
        if let Ok(allowed) = Url::parse(sub_store_base_url) {
            let allowed_host = allowed.host_str().unwrap_or("");
            let allowed_port = allowed.port_or_known_default().unwrap_or(80);
            let same_loopback = (is_loopback_name(host) && is_loopback_name(allowed_host))
                || host.eq_ignore_ascii_case(allowed_host);
            if same_loopback && port == allowed_port {
                return Ok(());
            }
        }

        // Also allow localhost only in Rust unit/integration test mock servers when explicitly enabled via env
        if crate::config::env_with_legacy(
            "PORVEL_ALLOW_LOCALHOST_FETCH",
            "SUB_PROXY_ALLOW_LOCALHOST_FETCH",
        )
        .as_deref()
            == Some("1")
            && is_loopback_name(host)
        {
            return Ok(());
        }

        // Resolve DNS and inspect all IPs
        let addrs = tokio::net::lookup_host((host, port))
            .await
            .map_err(|e| FetchError {
                code: "DNS_RESOLUTION_FAILED".to_string(),
                message: format!("无法解析订阅主机 DNS: {}", redact_error_message(&e.to_string())),
            })?;

        let mut found_any = false;
        for sock in addrs {
            found_any = true;
            if is_blocked_ssrf_ip(sock.ip()) {
                return Err(FetchError {
                    code: "SSRF_IP_BLOCKED".to_string(),
                    message: format!(
                        "目标地址解析到受限地址 ({})，已被 SSRF 策略拦截",
                        redact_url(url.as_str())
                    ),
                });
            }
        }
        if !found_any {
            return Err(FetchError {
                code: "DNS_RESOLUTION_FAILED".to_string(),
                message: "DNS 解析未返回任何地址".to_string(),
            });
        }

        Ok(())
    }

    pub async fn fetch_yaml(
        &self,
        source_type: &str,
        sub_store_ref: &str,
        sub_store_base_url: &str,
    ) -> Result<(String, u16, Option<String>), FetchError> {
        let initial_url = Self::resolve_url(source_type, sub_store_ref, sub_store_base_url)?;
        let max_attempts = 3u32;

        let mut last_err = FetchError {
            code: "SUBSCRIPTION_FETCH_FAILED".to_string(),
            message: "订阅拉取失败".to_string(),
        };

        for attempt in 1..=max_attempts {
            match self
                .fetch_once_with_redirects(initial_url.clone(), sub_store_base_url)
                .await
            {
                Ok(res) => return Ok(res),
                Err((err, retryable, retry_after_secs)) => {
                    last_err = err;
                    if !retryable || attempt == max_attempts {
                        break;
                    }
                    let delay = retry_after_secs.unwrap_or(attempt as u64 * 2).min(15);
                    tokio::time::sleep(Duration::from_secs(delay)).await;
                }
            }
        }

        Err(last_err)
    }

    async fn fetch_once_with_redirects(
        &self,
        mut current_url: Url,
        sub_store_base_url: &str,
    ) -> Result<(String, u16, Option<String>), (FetchError, bool, Option<u64>)> {
        for _hop in 0..=5 {
            Self::validate_ssrf(&current_url, sub_store_base_url)
                .await
                .map_err(|e| (e, false, None))?;

            let resp = self
                .client
                .get(current_url.clone())
                .send()
                .await
                .map_err(|e| {
                    let code = if e.is_timeout() {
                        "SUBSCRIPTION_TIMEOUT"
                    } else {
                        "SUBSCRIPTION_NETWORK_ERROR"
                    };
                    (
                        FetchError {
                            code: code.to_string(),
                            message: redact_error_message(&e.to_string()),
                        },
                        true,
                        None,
                    )
                })?;

            let status = resp.status();
            if status.is_redirection() {
                if let Some(loc) = resp.headers().get(reqwest::header::LOCATION) {
                    if let Ok(loc_str) = loc.to_str() {
                        if let Ok(next) = current_url.join(loc_str) {
                            current_url = next;
                            continue;
                        }
                    }
                }
                return Err((
                    FetchError {
                        code: "INVALID_REDIRECT".to_string(),
                        message: "订阅重定向目标无效".to_string(),
                    },
                    false,
                    None,
                ));
            }

            if status.as_u16() == 401 || status.as_u16() == 403 {
                return Err((
                    FetchError {
                        code: "SUBSCRIPTION_AUTH_FAILED".to_string(),
                        message: format!("订阅认证失败 (HTTP {})", status.as_u16()),
                    },
                    false,
                    None,
                ));
            }
            if status.as_u16() == 429 {
                let retry_after = resp
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok());
                return Err((
                    FetchError {
                        code: "SUBSCRIPTION_RATE_LIMITED".to_string(),
                        message: "订阅请求频率受限 (HTTP 429)".to_string(),
                    },
                    true,
                    retry_after,
                ));
            }
            if status.is_server_error() {
                return Err((
                    FetchError {
                        code: "SUBSCRIPTION_UPSTREAM_5XX".to_string(),
                        message: format!("订阅源服务端错误 (HTTP {})", status.as_u16()),
                    },
                    true,
                    None,
                ));
            }
            if !status.is_success() {
                return Err((
                    FetchError {
                        code: "SUBSCRIPTION_HTTP_ERROR".to_string(),
                        message: format!("订阅返回异常状态码 HTTP {}", status.as_u16()),
                    },
                    false,
                    None,
                ));
            }

            let content_type = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());

            if let Some(cl) = resp.content_length() {
                if cl as usize > MAX_RESPONSE_BYTES {
                    return Err((
                        FetchError {
                            code: "SUBSCRIPTION_TOO_LARGE".to_string(),
                            message: "订阅响应体积超过 20MB 限制".to_string(),
                        },
                        false,
                        None,
                    ));
                }
            }

            let bytes = resp.bytes().await.map_err(|e| {
                (
                    FetchError {
                        code: "SUBSCRIPTION_READ_ERROR".to_string(),
                        message: redact_error_message(&e.to_string()),
                    },
                    true,
                    None,
                )
            })?;

            if bytes.len() > MAX_RESPONSE_BYTES {
                return Err((
                    FetchError {
                        code: "SUBSCRIPTION_TOO_LARGE".to_string(),
                        message: "订阅响应体积超过 20MB 限制".to_string(),
                    },
                    false,
                    None,
                ));
            }

            let text = String::from_utf8_lossy(&bytes).to_string();
            let trimmed_lower = text.trim_start().chars().take(256).collect::<String>().to_lowercase();
            if trimmed_lower.starts_with("<!doctype html")
                || trimmed_lower.starts_with("<html")
                || trimmed_lower.contains("<head>")
                || trimmed_lower.contains("<title>")
            {
                return Err((
                    FetchError {
                        code: "SUBSCRIPTION_RETURNED_HTML".to_string(),
                        message: "订阅返回了 HTML 页面（可能是登录页或错误页），已拒绝解析".to_string(),
                    },
                    false,
                    None,
                ));
            }

            return Ok((text, status.as_u16(), content_type));
        }

        Err((
            FetchError {
                code: "TOO_MANY_REDIRECTS".to_string(),
                message: "订阅重定向次数过多".to_string(),
            },
            false,
            None,
        ))
    }
}

fn is_loopback_name(host: &str) -> bool {
    let h = host.to_lowercase();
    h == "localhost" || h == "127.0.0.1" || h == "::1" || h == "[::1]"
}

fn is_blocked_ssrf_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_v4(v4),
        IpAddr::V6(v6) => is_blocked_v6(v6),
    }
}

fn is_blocked_v4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_link_local() // covers 169.254.169.254 cloud metadata
        || ip.is_broadcast()
        || ip.is_multicast()
        || octets[0] == 0
        // Block private management ranges except if explicitly allowed via Sub-Store allowlist
        || (octets[0] == 10)
        || (octets[0] == 172 && (16..=31).contains(&octets[1]))
        || (octets[0] == 192 && octets[1] == 168)
}

fn is_blocked_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_blocked_v4(v4);
    }
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (ip.segments()[0] & 0xfe00) == 0xfc00 // fc00::/7 unique local
        || (ip.segments()[0] & 0xffc0) == 0xfe80 // fe80::/10 link-local
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ssrf_blocks_metadata_and_loopback() {
        assert!(is_blocked_ssrf_ip(IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254))));
        assert!(is_blocked_ssrf_ip(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))));
        assert!(is_blocked_ssrf_ip(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1))));
        assert!(!is_blocked_ssrf_ip(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))));
    }

    #[tokio::test]
    async fn test_ssrf_allows_configured_sub_store() {
        let u = Url::parse("http://127.0.0.1:3001/download/airportA?target=ClashMeta").unwrap();
        let res = SubscriptionFetcher::validate_ssrf(&u, "http://127.0.0.1:3001").await;
        assert!(res.is_ok());

        let bad = Url::parse("http://127.0.0.1:8765/api/v1/system/settings").unwrap();
        let res2 = SubscriptionFetcher::validate_ssrf(&bad, "http://127.0.0.1:3001").await;
        assert!(res2.is_err());
    }
}

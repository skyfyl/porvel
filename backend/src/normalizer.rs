use crate::auth::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map as JsonMap, Value as JsonValue};
use std::collections::BTreeMap;

/// Supported Mihomo 1.19.x outbound proxy protocols
const SUPPORTED_PROTOCOLS: &[&str] = &[
    "ss",
    "ssr",
    "vmess",
    "vless",
    "trojan",
    "hysteria",
    "hysteria2",
    "tuic",
    "wireguard",
    "anytls",
    "socks5",
    "http",
    "snell",
    "ssh",
    "mieru",
    "masque",
    "sudoku",
];

/// Display-only fields excluded from config_fingerprint calculation
const DISPLAY_ONLY_FIELDS: &[&str] = &["name", "comment", "_comment", "sub_name", "subName"];

/// Sensitive fields redacted from API responses and logs
const SENSITIVE_FIELDS: &[&str] = &[
    "password",
    "uuid",
    "private-key",
    "private_key",
    "psk",
    "auth-str",
    "auth_str",
    "obfs-password",
    "obfs_password",
    "short-id",
    "short_id",
    "public-key",
    "public_key",
    "secret",
    "token",
    "username",
    "preshared-key",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NormalizedNode {
    pub source_node_id: Option<String>,
    pub display_name: String,
    pub protocol: String,
    pub server: String,
    pub server_port: i64,
    pub config_fingerprint: String,
    /// Full canonical JSON of Mihomo proxy config (without `name` overwritten yet)
    pub normalized_config_json: String,
    pub compatible: bool,
    pub incompatible_reason: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ParseError {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StaticInvalidLine {
    pub line: usize,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StaticPreviewEntry {
    pub name: String,
    pub protocol: String,
    pub server: String,
    pub port: u16,
    pub has_auth: bool,
}

#[derive(Debug, Clone)]
pub struct StaticParseResult {
    pub nodes: Vec<NormalizedNode>,
    pub invalid_lines: Vec<StaticInvalidLine>,
    pub protocols: BTreeMap<String, usize>,
    pub preview: Vec<StaticPreviewEntry>,
}

/// Counts non-empty, non-comment lines in a static proxy list (safe for DTO summary).
pub fn count_static_list_entries(raw: &str) -> usize {
    raw.lines()
        .enumerate()
        .filter(|(idx, line)| {
            let trimmed = if *idx == 0 {
                line.trim_start_matches('\u{feff}').trim()
            } else {
                line.trim()
            };
            !trimmed.is_empty() && !trimmed.starts_with('#') && !trimmed.starts_with("//")
        })
        .count()
}

/// Parses a newline-delimited static HTTP/SOCKS5 proxy list into normalized Mihomo proxy nodes.
///
/// Supported per-line formats (ignoring blank lines and `#` / `//` comment lines, with optional
/// trailing `#remark` or `|remark`):
/// 1. `http://[user:pass@]host:port` / `https://[user:pass@]host:port`
/// 2. `socks5://[user:pass@]host:port` / `socks5h://[user:pass@]host:port` / `socks://[user:pass@]host:port`
/// 3. `host:port:user:pass` (uses `default_protocol`)
/// 4. `user:pass@host:port` (uses `default_protocol`)
/// 5. `host:port` (uses `default_protocol`)
pub fn parse_static_proxy_list(raw: &str, default_protocol: &str) -> StaticParseResult {
    let default_proto = match default_protocol.trim().to_ascii_lowercase().as_str() {
        "socks5" | "socks5h" | "socks" => "socks5",
        _ => "http",
    };

    let mut nodes = Vec::new();
    let mut invalid_lines = Vec::new();
    let mut protocols: BTreeMap<String, usize> = BTreeMap::new();
    let mut preview = Vec::new();

    for (idx, raw_line) in raw.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = if idx == 0 {
            raw_line.trim_start_matches('\u{feff}').trim()
        } else {
            raw_line.trim()
        };
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            continue;
        }

        match parse_single_static_line(trimmed, default_proto) {
            Ok(parsed) => {
                let display_name = parsed
                    .remark
                    .filter(|r| !r.is_empty())
                    .unwrap_or_else(|| format!("{}-{}:{}", parsed.protocol, parsed.server, parsed.port));

                let has_auth = parsed.username.is_some();
                let mut obj = JsonMap::new();
                obj.insert("name".to_string(), JsonValue::String(display_name.clone()));
                obj.insert("type".to_string(), JsonValue::String(parsed.protocol.clone()));
                obj.insert("server".to_string(), JsonValue::String(parsed.server.clone()));
                obj.insert("port".to_string(), JsonValue::Number((parsed.port as i64).into()));
                obj.insert("udp".to_string(), JsonValue::Bool(true));
                if parsed.tls {
                    obj.insert("tls".to_string(), JsonValue::Bool(true));
                }
                if let Some(u) = parsed.username {
                    obj.insert("username".to_string(), JsonValue::String(u));
                }
                if let Some(p) = parsed.password {
                    obj.insert("password".to_string(), JsonValue::String(p));
                }

                let json_val = JsonValue::Object(obj);
                if let Some(node) = normalize_proxy_value(&json_val, nodes.len()) {
                    *protocols.entry(node.protocol.clone()).or_insert(0) += 1;
                    preview.push(StaticPreviewEntry {
                        name: node.display_name.clone(),
                        protocol: node.protocol.clone(),
                        server: node.server.clone(),
                        port: parsed.port,
                        has_auth,
                    });
                    nodes.push(node);
                } else {
                    invalid_lines.push(StaticInvalidLine {
                        line: line_no,
                        reason: "Failed to normalize proxy entry".to_string(),
                    });
                }
            }
            Err(reason) => {
                invalid_lines.push(StaticInvalidLine {
                    line: line_no,
                    reason,
                });
            }
        }
    }

    StaticParseResult {
        nodes,
        invalid_lines,
        protocols,
        preview,
    }
}

struct ParsedStaticLine {
    protocol: String,
    tls: bool,
    server: String,
    port: u16,
    username: Option<String>,
    password: Option<String>,
    remark: Option<String>,
}

fn parse_single_static_line(line: &str, default_proto: &str) -> Result<ParsedStaticLine, String> {
    if line.contains("://") {
        parse_scheme_static_line(line)
    } else {
        parse_schemeless_static_line(line, default_proto)
    }
}

fn parse_scheme_static_line(line: &str) -> Result<ParsedStaticLine, String> {
    // Allow trailing `|remark` when `|` appears before any `#` fragment
    let hash_pos = line.find('#');
    let pipe_pos = line.find('|');
    let (url_part, pipe_remark) = match (pipe_pos, hash_pos) {
        (Some(p), Some(h)) if p < h => {
            let (u, r) = line.split_at(p);
            (u.trim(), Some(r[1..].trim().to_string()).filter(|s| !s.is_empty()))
        }
        (Some(p), None) => {
            let (u, r) = line.split_at(p);
            (u.trim(), Some(r[1..].trim().to_string()).filter(|s| !s.is_empty()))
        }
        _ => (line, None),
    };

    let (scheme_raw, rest_after_scheme) = url_part
        .split_once("://")
        .ok_or_else(|| "Invalid URL syntax".to_string())?;
    let scheme = scheme_raw.trim().to_ascii_lowercase();
    let (protocol, tls) = match scheme.as_str() {
        "http" => ("http".to_string(), false),
        "https" => ("http".to_string(), true),
        "socks5" | "socks5h" | "socks" => ("socks5".to_string(), false),
        other => return Err(format!("Unsupported protocol scheme: {}", other)),
    };

    // Detect whether an explicit port is present before `url::Url` strips default ports (80/443)
    let authority_end = rest_after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(rest_after_scheme.len());
    let authority = &rest_after_scheme[..authority_end];
    let host_port_part = authority
        .rsplit_once('@')
        .map(|(_, hp)| hp)
        .unwrap_or(authority);
    let has_explicit_port = if host_port_part.starts_with('[') {
        host_port_part
            .find("]:")
            .map(|idx| !host_port_part[idx + 2..].is_empty())
            .unwrap_or(false)
    } else {
        host_port_part
            .rsplit_once(':')
            .map(|(_, p)| !p.is_empty())
            .unwrap_or(false)
    };

    // Normalize non-standard `socks://` / `socks5h://` to `socks5://` for url::Url parsing
    let parse_target = if matches!(scheme.as_str(), "socks5h" | "socks") {
        format!("socks5://{}", rest_after_scheme)
    } else {
        url_part.to_string()
    };

    let parsed = url::Url::parse(&parse_target).map_err(|_| "Invalid proxy URL format".to_string())?;

    let raw_host = parsed
        .host_str()
        .ok_or_else(|| "Missing proxy host".to_string())?;
    let server = normalize_host(raw_host)?;

    let port = parsed
        .port()
        .or_else(|| {
            if has_explicit_port {
                parsed.port_or_known_default()
            } else {
                None
            }
        })
        .filter(|&p| p > 0)
        .ok_or_else(|| "Missing or invalid port".to_string())?;

    let username = if !parsed.username().is_empty() {
        Some(percent_decode_str(parsed.username()))
    } else {
        None
    };
    let password = parsed.password().map(percent_decode_str);

    let remark = pipe_remark.or_else(|| {
        parsed
            .fragment()
            .map(percent_decode_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    });

    Ok(ParsedStaticLine {
        protocol,
        tls,
        server,
        port,
        username,
        password,
        remark,
    })
}

fn parse_schemeless_static_line(line: &str, default_proto: &str) -> Result<ParsedStaticLine, String> {
    // Split optional trailing `#remark` or `|remark` at the earliest delimiter
    let remark_pos = line
        .char_indices()
        .find(|&(_, c)| c == '#' || c == '|')
        .map(|(i, _)| i);
    let (spec, remark) = match remark_pos {
        Some(pos) => {
            let (left, right) = line.split_at(pos);
            let rem = right[1..].trim();
            (
                left.trim(),
                if rem.is_empty() {
                    None
                } else {
                    Some(rem.to_string())
                },
            )
        }
        None => (line.trim(), None),
    };

    if spec.is_empty() {
        return Err("Empty proxy specification".to_string());
    }

    // Format 4: `user:pass@host:port`
    if let Some((auth_part, host_port_part)) = spec.rsplit_once('@') {
        let (user, pass) = auth_part
            .split_once(':')
            .ok_or_else(|| "Invalid credentials format (expected user:pass@host:port)".to_string())?;
        if user.trim().is_empty() {
            return Err("Username cannot be empty".to_string());
        }
        let (server, port) = parse_host_port(host_port_part)?;
        return Ok(ParsedStaticLine {
            protocol: default_proto.to_string(),
            tls: false,
            server,
            port,
            username: Some(user.to_string()),
            password: Some(pass.to_string()),
            remark,
        });
    }

    // IPv6 bracketed forms: `[ipv6]:port` or `[ipv6]:port:user:pass`
    if let Some(after_open) = spec.strip_prefix('[') {
        let close_idx = after_open
            .find(']')
            .ok_or_else(|| "Unclosed IPv6 bracket".to_string())?;
        let host_raw = &after_open[..close_idx];
        let rest = &after_open[close_idx + 1..];
        let after_colon = rest
            .strip_prefix(':')
            .ok_or_else(|| "Missing port after IPv6 address".to_string())?;
        let parts: Vec<&str> = after_colon.splitn(3, ':').collect();
        let server = normalize_host(host_raw)?;
        return match parts.len() {
            1 => {
                let port = parse_port(parts[0])?;
                Ok(ParsedStaticLine {
                    protocol: default_proto.to_string(),
                    tls: false,
                    server,
                    port,
                    username: None,
                    password: None,
                    remark,
                })
            }
            3 => {
                let port = parse_port(parts[0])?;
                if parts[1].trim().is_empty() {
                    return Err("Username cannot be empty".to_string());
                }
                Ok(ParsedStaticLine {
                    protocol: default_proto.to_string(),
                    tls: false,
                    server,
                    port,
                    username: Some(parts[1].to_string()),
                    password: Some(parts[2].to_string()),
                    remark,
                })
            }
            _ => Err("Invalid proxy format (expected host:port or host:port:user:pass)".to_string()),
        };
    }

    // Standard forms: `host:port` or `host:port:user:pass`
    let parts: Vec<&str> = spec.splitn(4, ':').collect();
    match parts.len() {
        2 => {
            let server = normalize_host(parts[0])?;
            let port = parse_port(parts[1])?;
            Ok(ParsedStaticLine {
                protocol: default_proto.to_string(),
                tls: false,
                server,
                port,
                username: None,
                password: None,
                remark,
            })
        }
        4 => {
            let server = normalize_host(parts[0])?;
            let port = parse_port(parts[1])?;
            if parts[2].trim().is_empty() {
                return Err("Username cannot be empty".to_string());
            }
            Ok(ParsedStaticLine {
                protocol: default_proto.to_string(),
                tls: false,
                server,
                port,
                username: Some(parts[2].to_string()),
                password: Some(parts[3].to_string()),
                remark,
            })
        }
        _ => Err("Invalid proxy format (expected host:port, user:pass@host:port, host:port:user:pass, or URL)".to_string()),
    }
}

fn parse_host_port(hp: &str) -> Result<(String, u16), String> {
    let trimmed = hp.trim();
    if let Some(after_open) = trimmed.strip_prefix('[') {
        let close_idx = after_open
            .find(']')
            .ok_or_else(|| "Unclosed IPv6 bracket".to_string())?;
        let host_raw = &after_open[..close_idx];
        let port_raw = after_open[close_idx + 1..]
            .strip_prefix(':')
            .ok_or_else(|| "Missing port".to_string())?;
        Ok((normalize_host(host_raw)?, parse_port(port_raw)?))
    } else {
        let (host_raw, port_raw) = trimmed
            .rsplit_once(':')
            .ok_or_else(|| "Missing port".to_string())?;
        if host_raw.contains(':') {
            return Err("IPv6 addresses must be enclosed in brackets".to_string());
        }
        Ok((normalize_host(host_raw)?, parse_port(port_raw)?))
    }
}

fn normalize_host(raw: &str) -> Result<String, String> {
    let trimmed = raw
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if trimmed.is_empty() {
        return Err("Host cannot be empty".to_string());
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c == '/' || c == '@') {
        return Err("Invalid host characters".to_string());
    }
    Ok(trimmed)
}

fn parse_port(raw: &str) -> Result<u16, String> {
    let trimmed = raw.trim();
    let port: u16 = trimmed
        .parse()
        .map_err(|_| "Invalid port number (must be 1-65535)".to_string())?;
    if port == 0 {
        return Err("Port must be between 1 and 65535".to_string());
    }
    Ok(port)
}

fn percent_decode_str(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn parse_mihomo_yaml_proxies(yaml_text: &str) -> Result<Vec<NormalizedNode>, ParseError> {
    if yaml_text.trim().is_empty() {
        return Err(ParseError {
            code: "YAML_EMPTY".to_string(),
            message: "订阅 YAML 内容为空".to_string(),
        });
    }

    let doc: serde_yaml::Value = serde_yaml::from_str(yaml_text).map_err(|e| ParseError {
        code: "YAML_PARSE_FAILED".to_string(),
        message: format!("YAML 解析失败: {}", e),
    })?;

    let root = doc.as_mapping().ok_or_else(|| ParseError {
        code: "YAML_ROOT_NOT_MAP".to_string(),
        message: "YAML 根节点必须是对象".to_string(),
    })?;

    let proxies_key = serde_yaml::Value::String("proxies".to_string());
    let proxies_val = root.get(&proxies_key).ok_or_else(|| ParseError {
        code: "PROXIES_KEY_MISSING".to_string(),
        message: "YAML 中缺少 proxies 字段".to_string(),
    })?;

    let proxies_seq = proxies_val.as_sequence().ok_or_else(|| ParseError {
        code: "PROXIES_NOT_LIST".to_string(),
        message: "YAML 中 proxies 字段不是列表".to_string(),
    })?;

    let mut result = Vec::with_capacity(proxies_seq.len());
    for (idx, item) in proxies_seq.iter().enumerate() {
        let json_val = yaml_to_json(item);
        match normalize_proxy_value(&json_val, idx) {
            Some(node) => result.push(node),
            None => {
                // Keep a record as incompatible rather than silently dropping
                result.push(NormalizedNode {
                    source_node_id: None,
                    display_name: format!("unnamed_node_{}", idx + 1),
                    protocol: "unknown".to_string(),
                    server: "".to_string(),
                    server_port: 0,
                    config_fingerprint: sha256_hex(format!("invalid_idx_{}", idx).as_bytes()),
                    normalized_config_json: "{}".to_string(),
                    compatible: false,
                    incompatible_reason: Some("节点条目不是有效的对象结构".to_string()),
                });
            }
        }
    }

    Ok(result)
}

pub fn normalize_proxy_value(val: &JsonValue, idx: usize) -> Option<NormalizedNode> {
    let obj = val.as_object()?;

    let display_name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("node_{}", idx + 1));

    let source_node_id = obj
        .get("id")
        .or_else(|| obj.get("_id"))
        .or_else(|| obj.get("node_id"))
        .and_then(|v| match v {
            JsonValue::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
            JsonValue::Number(n) => Some(n.to_string()),
            _ => None,
        });

    let protocol = obj
        .get("type")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_lowercase())
        .unwrap_or_else(|| "unknown".to_string());

    let server = obj
        .get("server")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_lowercase())
        .unwrap_or_default();

    let server_port = obj
        .get("port")
        .and_then(|v| match v {
            JsonValue::Number(n) => n.as_i64(),
            JsonValue::String(s) => s.trim().parse::<i64>().ok(),
            _ => None,
        })
        .unwrap_or(0);

    // Build canonical object for Mihomo runtime (all keys recursively sorted, drop null/empty display annotations)
    let mut full_map = BTreeMap::new();
    let mut fp_map = BTreeMap::new();

    for (k, v) in obj {
        let canon_v = canonicalize_json(v);
        // Normalize `type` to lowercase and `server` to lowercase trimmed, `port` to integer when valid
        let norm_v = if k == "type" {
            JsonValue::String(protocol.clone())
        } else if k == "server" {
            JsonValue::String(server.clone())
        } else if k == "port" && server_port > 0 {
            JsonValue::Number(server_port.into())
        } else {
            canon_v
        };

        if !DISPLAY_ONLY_FIELDS.contains(&k.as_str()) {
            fp_map.insert(k.clone(), norm_v.clone());
        }
        if k != "name" && k != "_comment" && k != "comment" && k != "sub_name" && k != "subName" {
            full_map.insert(k.clone(), norm_v);
        }
    }

    let fp_json = serde_json::to_string(&fp_map).unwrap_or_default();
    let config_fingerprint = sha256_hex(fp_json.as_bytes());
    let normalized_config_json = serde_json::to_string(&full_map).unwrap_or_else(|_| "{}".to_string());

    let incompatible_reason = check_protocol_compatibility(&protocol, &server, server_port, obj);
    let compatible = incompatible_reason.is_none();

    Some(NormalizedNode {
        source_node_id,
        display_name,
        protocol,
        server,
        server_port,
        config_fingerprint,
        normalized_config_json,
        compatible,
        incompatible_reason,
    })
}

fn check_protocol_compatibility(
    protocol: &str,
    server: &str,
    server_port: i64,
    obj: &JsonMap<String, JsonValue>,
) -> Option<String> {
    if !SUPPORTED_PROTOCOLS.contains(&protocol) {
        return Some(format!("不支持的协议类型: {}", protocol));
    }
    if server.is_empty() {
        return Some("缺少 server 地址".to_string());
    }
    if !(1..=65535).contains(&server_port) {
        return Some(format!("server port 无效: {}", server_port));
    }

    let has_non_empty = |key: &str| -> bool {
        obj.get(key)
            .map(|v| match v {
                JsonValue::String(s) => !s.trim().is_empty(),
                JsonValue::Number(_) => true,
                _ => false,
            })
            .unwrap_or(false)
    };

    match protocol {
        "ss" => {
            if !has_non_empty("cipher") {
                return Some("SS 节点缺少 cipher 字段".to_string());
            }
            if !has_non_empty("password") {
                return Some("SS 节点缺少 password 字段".to_string());
            }
        }
        "ssr" => {
            if !has_non_empty("cipher") || !has_non_empty("password") || !has_non_empty("protocol") {
                return Some("SSR 节点缺少 cipher/password/protocol 字段".to_string());
            }
        }
        "vmess" | "vless" => {
            if !has_non_empty("uuid") {
                return Some(format!("{} 节点缺少 uuid 字段", protocol.to_uppercase()));
            }
        }
        "trojan" | "anytls" => {
            if !has_non_empty("password") {
                return Some(format!("{} 节点缺少 password 字段", protocol));
            }
        }
        "hysteria2" => {
            if !has_non_empty("password") {
                return Some("Hysteria2 节点缺少 password 字段".to_string());
            }
        }
        "tuic" => {
            if !has_non_empty("token") && (!has_non_empty("uuid") || !has_non_empty("password")) {
                return Some("TUIC 节点缺少 uuid/password 或 token 字段".to_string());
            }
        }
        "wireguard" => {
            if !has_non_empty("private-key") && !has_non_empty("private_key") {
                return Some("WireGuard 节点缺少 private-key 字段".to_string());
            }
        }
        _ => {}
    }

    None
}

/// Converts serde_yaml::Value to serde_json::Value while preserving nested structures.
pub fn yaml_to_json(v: &serde_yaml::Value) -> JsonValue {
    match v {
        serde_yaml::Value::Null => JsonValue::Null,
        serde_yaml::Value::Bool(b) => JsonValue::Bool(*b),
        serde_yaml::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                JsonValue::Number(i.into())
            } else if let Some(u) = n.as_u64() {
                JsonValue::Number(u.into())
            } else if let Some(f) = n.as_f64() {
                serde_json::Number::from_f64(f)
                    .map(JsonValue::Number)
                    .unwrap_or(JsonValue::Null)
            } else {
                JsonValue::Null
            }
        }
        serde_yaml::Value::String(s) => JsonValue::String(s.clone()),
        serde_yaml::Value::Sequence(seq) => JsonValue::Array(seq.iter().map(yaml_to_json).collect()),
        serde_yaml::Value::Mapping(map) => {
            let mut m = JsonMap::new();
            for (k, val) in map {
                let key = match k {
                    serde_yaml::Value::String(s) => s.clone(),
                    serde_yaml::Value::Number(n) => n.to_string(),
                    serde_yaml::Value::Bool(b) => b.to_string(),
                    _ => continue,
                };
                m.insert(key, yaml_to_json(val));
            }
            JsonValue::Object(m)
        }
        serde_yaml::Value::Tagged(t) => yaml_to_json(&t.value),
    }
}

/// Recursively sorts object keys so canonical JSON is 100% deterministic.
fn canonicalize_json(v: &JsonValue) -> JsonValue {
    match v {
        JsonValue::Object(map) => {
            let mut sorted: BTreeMap<String, JsonValue> = BTreeMap::new();
            for (k, val) in map {
                sorted.insert(k.clone(), canonicalize_json(val));
            }
            let mut out = JsonMap::new();
            for (k, val) in sorted {
                out.insert(k, val);
            }
            JsonValue::Object(out)
        }
        JsonValue::Array(arr) => JsonValue::Array(arr.iter().map(canonicalize_json).collect()),
        other => other.clone(),
    }
}

/// Infers whether a node's Mihomo proxy config declares UDP relay enabled.
/// Note: Subscription configs frequently set `udp: true` even when the upstream server
/// does not actually forward UDP packets; runtime verification (`udp_ok`) is authoritative.
pub fn infer_node_udp_configured(protocol: &str, normalized_config_json: &str) -> bool {
    let proto = protocol.trim().to_lowercase();
    if matches!(proto.as_str(), "http" | "ssh") {
        return false;
    }
    let explicit_udp = serde_json::from_str::<JsonValue>(normalized_config_json)
        .ok()
        .and_then(|v| v.get("udp").and_then(|u| u.as_bool()));

    if matches!(
        proto.as_str(),
        "hysteria" | "hysteria2" | "tuic" | "wireguard" | "masque"
    ) {
        return explicit_udp.unwrap_or(true);
    }

    explicit_udp.unwrap_or(false)
}

/// Produces a strictly redacted summary of node configuration safe to return to the Web UI.
pub fn build_redacted_config_summary(normalized_config_json: &str) -> JsonValue {
    let Ok(JsonValue::Object(map)) = serde_json::from_str::<JsonValue>(normalized_config_json)
    else {
        return json!({});
    };
    let mut summary = JsonMap::new();
    let safe_keys = [
        "type",
        "server",
        "port",
        "cipher",
        "tls",
        "sni",
        "servername",
        "network",
        "udp",
        "alpn",
        "flow",
        "client-fingerprint",
        "skip-cert-verify",
        "alterId",
        "protocol",
        "obfs",
        "up",
        "down",
    ];
    for k in safe_keys {
        if let Some(v) = map.get(k) {
            summary.insert(k.to_string(), v.clone());
        }
    }
    if map.contains_key("reality-opts") {
        summary.insert("reality_enabled".to_string(), JsonValue::Bool(true));
    }
    if map.contains_key("ws-opts") {
        summary.insert("ws_enabled".to_string(), JsonValue::Bool(true));
    }
    if map.contains_key("grpc-opts") {
        summary.insert("grpc_enabled".to_string(), JsonValue::Bool(true));
    }
    // Indicate presence of sensitive credentials without exposing values
    let mut redacted_fields = Vec::new();
    for k in SENSITIVE_FIELDS {
        if map.contains_key(*k) {
            redacted_fields.push(JsonValue::String((*k).to_string()));
        }
    }
    summary.insert("redacted_secret_fields".to_string(), JsonValue::Array(redacted_fields));
    JsonValue::Object(summary)
}

/// Sanitizes a node display name for inclusion in Mihomo proxy name.
pub fn sanitize_mihomo_segment(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' || ('\u{4e00}'..='\u{9fff}').contains(&c)
            {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('_');
    let truncated: String = trimmed.chars().take(28).collect();
    if truncated.is_empty() {
        "node".to_string()
    } else {
        truncated
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fingerprint_ignores_name_and_key_order() {
        let yaml1 = r#"
proxies:
  - name: "香港 01"
    type: ss
    server: hk.example.com
    port: 443
    cipher: aes-128-gcm
    password: "secret-password"
    udp: true
"#;
        let yaml2 = r#"
proxies:
  - { password: "secret-password", udp: true, port: 443, cipher: aes-128-gcm, server: "HK.EXAMPLE.COM", type: SS, name: "香港 01 - 新名字" }
"#;
        let n1 = &parse_mihomo_yaml_proxies(yaml1).unwrap()[0];
        let n2 = &parse_mihomo_yaml_proxies(yaml2).unwrap()[0];
        assert_eq!(n1.config_fingerprint, n2.config_fingerprint);
        assert_ne!(n1.display_name, n2.display_name);
        assert!(n1.compatible);
    }

    #[test]
    fn test_fingerprint_changes_when_connection_param_changes() {
        let yaml1 = r#"
proxies:
  - name: "HK1"
    type: vless
    server: hk.example.com
    port: 443
    uuid: "11111111-1111-1111-1111-111111111111"
    tls: true
    servername: example.com
    reality-opts:
      public-key: "abc"
      short-id: "01"
"#;
        let yaml2 = r#"
proxies:
  - name: "HK1"
    type: vless
    server: hk.example.com
    port: 443
    uuid: "11111111-1111-1111-1111-111111111111"
    tls: true
    servername: example.com
    reality-opts:
      public-key: "def"
      short-id: "01"
"#;
        let n1 = &parse_mihomo_yaml_proxies(yaml1).unwrap()[0];
        let n2 = &parse_mihomo_yaml_proxies(yaml2).unwrap()[0];
        assert_ne!(n1.config_fingerprint, n2.config_fingerprint);
    }

    #[test]
    fn test_redacted_summary_never_exposes_secrets() {
        let yaml = r#"
proxies:
  - name: "SecretNode"
    type: vless
    server: s.example.com
    port: 443
    uuid: "super-secret-uuid-9999"
    tls: true
    reality-opts:
      public-key: "secret-pub-key"
      short-id: "secret-sid"
"#;
        let n = &parse_mihomo_yaml_proxies(yaml).unwrap()[0];
        let summary = build_redacted_config_summary(&n.normalized_config_json);
        let s = serde_json::to_string(&summary).unwrap();
        assert!(!s.contains("super-secret-uuid-9999"));
        assert!(!s.contains("secret-pub-key"));
        assert!(!s.contains("secret-sid"));
        assert_eq!(summary["reality_enabled"], JsonValue::Bool(true));
    }

    #[test]
    fn test_incompatible_protocol_flagged() {
        let yaml = r#"
proxies:
  - name: "WeirdNode"
    type: bogusproto
    server: a.com
    port: 443
  - name: "BadVless"
    type: vless
    server: a.com
    port: 443
"#;
        let nodes = parse_mihomo_yaml_proxies(yaml).unwrap();
        assert!(!nodes[0].compatible);
        assert!(!nodes[1].compatible);
    }

    #[test]
    fn test_infer_node_udp_configured() {
        // Inherently UDP/QUIC protocols default to true unless explicitly disabled
        assert!(infer_node_udp_configured("hysteria2", r#"{"type":"hysteria2","server":"a.com","port":443}"#));
        assert!(!infer_node_udp_configured("hysteria2", r#"{"type":"hysteria2","udp":false}"#));
        assert!(infer_node_udp_configured("tuic", r#"{"type":"tuic"}"#));
        assert!(infer_node_udp_configured("wireguard", r#"{"type":"wireguard"}"#));

        // HTTP/SSH outbounds never support UDP even if udp:true is present
        assert!(!infer_node_udp_configured("http", r#"{"type":"http","udp":true}"#));
        assert!(!infer_node_udp_configured("ssh", r#"{"type":"ssh","udp":true}"#));

        // Standard TCP-based proxy protocols respect explicit udp flag (default false)
        assert!(infer_node_udp_configured("vless", r#"{"type":"vless","udp":true}"#));
        assert!(!infer_node_udp_configured("vless", r#"{"type":"vless"}"#));
        assert!(!infer_node_udp_configured("ss", r#"{"type":"ss","udp":false}"#));
    }

    #[test]
    fn test_parse_static_proxy_list_all_formats_and_diagnostics() {
        let raw = r#"
# Comment line
// Another comment

http://alice:SecretPass1@1.2.3.4:8080#US East 01
https://bob:SecretPass2@proxy.example.com:443|EU Secure
socks5://carol:SecretPass3@5.6.7.8:1080#JP Tokyo
socks5h://9.10.11.12:1081|SG Socks
socks://13.14.15.16:1082
17.18.19.20:3128:dave:SecretPass4 # UK ISP
eve:SecretPass5@21.22.23.24:3129|DE DC
25.26.27.28:80
http://29.30.31.32:80
[2001:db8::1]:8080:frank:SecretPass6#IPv6 Node

ftp://bad.example.com:21
not-a-valid-line
1.2.3.4:99999
http://missing-port.example.com
"#;

        let res = parse_static_proxy_list(raw, "socks5");
        assert_eq!(res.nodes.len(), 10);
        assert_eq!(res.invalid_lines.len(), 4);
        assert_eq!(res.preview.len(), 10);
        assert_eq!(count_static_list_entries(raw), 14);

        // 1. http:// with auth & #remark
        assert_eq!(res.nodes[0].display_name, "US East 01");
        assert_eq!(res.nodes[0].protocol, "http");
        assert_eq!(res.nodes[0].server, "1.2.3.4");
        assert_eq!(res.nodes[0].server_port, 8080);
        assert!(res.nodes[0].compatible);
        assert!(res.preview[0].has_auth);

        // 2. https:// sets tls: true and |remark
        assert_eq!(res.nodes[1].display_name, "EU Secure");
        assert_eq!(res.nodes[1].protocol, "http");
        assert_eq!(res.nodes[1].server_port, 443);
        let cfg1: JsonValue = serde_json::from_str(&res.nodes[1].normalized_config_json).unwrap();
        assert_eq!(cfg1["tls"], JsonValue::Bool(true));
        assert_eq!(cfg1["udp"], JsonValue::Bool(true));

        // 3-5. socks5 / socks5h / socks
        assert_eq!(res.nodes[2].protocol, "socks5");
        assert_eq!(res.nodes[2].display_name, "JP Tokyo");
        assert_eq!(res.nodes[3].protocol, "socks5");
        assert_eq!(res.nodes[3].display_name, "SG Socks");
        assert_eq!(res.nodes[4].protocol, "socks5");
        assert_eq!(res.nodes[4].display_name, "socks5-13.14.15.16:1082");
        assert!(!res.preview[4].has_auth);

        // 6. host:port:user:pass uses default_protocol ("socks5")
        assert_eq!(res.nodes[5].protocol, "socks5");
        assert_eq!(res.nodes[5].display_name, "UK ISP");
        let cfg5: JsonValue = serde_json::from_str(&res.nodes[5].normalized_config_json).unwrap();
        assert_eq!(cfg5["username"], "dave");
        assert_eq!(cfg5["password"], "SecretPass4");

        // 7. user:pass@host:port uses default_protocol
        assert_eq!(res.nodes[6].protocol, "socks5");
        assert_eq!(res.nodes[6].display_name, "DE DC");
        assert!(res.preview[6].has_auth);

        // 8. host:port uses default_protocol
        assert_eq!(res.nodes[7].protocol, "socks5");
        assert_eq!(res.nodes[7].server_port, 80);

        // 9. http://host:80 preserves explicit default port 80
        assert_eq!(res.nodes[8].protocol, "http");
        assert_eq!(res.nodes[8].server_port, 80);

        // 10. IPv6 bracketed form
        assert_eq!(res.nodes[9].server, "2001:db8::1");
        assert_eq!(res.nodes[9].display_name, "IPv6 Node");

        // Preview and invalid diagnostics MUST NEVER expose any password
        let preview_json = serde_json::to_string(&res.preview).unwrap();
        let invalid_json = serde_json::to_string(&res.invalid_lines).unwrap();
        for secret in ["SecretPass1", "SecretPass2", "SecretPass3", "SecretPass4", "SecretPass5", "SecretPass6"] {
            assert!(!preview_json.contains(secret));
            assert!(!invalid_json.contains(secret));
        }
    }
}

use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CookieSecureMode {
    Auto,
    Always,
    Never,
}

impl CookieSecureMode {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("true" | "1" | "always" | "yes" | "on") => Self::Always,
            Some("false" | "0" | "never" | "no" | "off") => Self::Never,
            _ => Self::Auto,
        }
    }
}

/// Reads the primary `PORVEL_*` environment variable first, falling back to legacy `SUB_PROXY_*`.
pub fn env_with_legacy(primary: &str, legacy: &str) -> Option<String> {
    std::env::var(primary)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            std::env::var(legacy)
                .ok()
                .filter(|v| !v.trim().is_empty())
        })
}

fn env_non_empty(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn parse_bool_env(raw: Option<&str>) -> bool {
    matches!(
        raw.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("true" | "1" | "yes" | "on")
    )
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub bind_addr: String,
    pub ext_bind_addr: String,
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub secrets_path: PathBuf,
    pub admin_creds_path: PathBuf,
    pub mihomo_binary: PathBuf,
    pub mihomo_dir: PathBuf,
    pub mihomo_backups_dir: PathBuf,
    pub mihomo_controller_port: u16,
    pub logs_dir: PathBuf,
    pub frontend_dist_dir: PathBuf,
    pub detected_lan_ip: String,
    pub public_host: Option<String>,
    pub allowed_origins: Vec<String>,
    pub trust_proxy: bool,
    pub cookie_secure: CookieSecureMode,
    pub initial_admin_password: Option<String>,
}

impl AppConfig {
    pub fn from_env() -> Self {
        let data_dir = env_with_legacy("PORVEL_DATA_DIR", "SUB_PROXY_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("./runtime"));

        let bind_addr = env_with_legacy("PORVEL_BIND_ADDR", "SUB_PROXY_BIND_ADDR")
            .unwrap_or_else(|| "127.0.0.1:8765".to_string());

        let ext_bind_addr = env_with_legacy("PORVEL_EXT_BIND_ADDR", "SUB_PROXY_EXT_BIND_ADDR")
            .unwrap_or_else(|| "0.0.0.0:8766".to_string());

        let mihomo_binary = env_with_legacy("PORVEL_MIHOMO_BIN", "SUB_PROXY_MIHOMO_BIN")
            .map(PathBuf::from)
            .unwrap_or_else(detect_mihomo_binary);

        let mihomo_controller_port = env_with_legacy(
            "PORVEL_MIHOMO_CONTROLLER_PORT",
            "SUB_PROXY_MIHOMO_CONTROLLER_PORT",
        )
        .and_then(|v| v.trim().parse::<u16>().ok())
        .unwrap_or(19090);

        let frontend_dist_dir = env_with_legacy("PORVEL_FRONTEND_DIST", "SUB_PROXY_FRONTEND_DIST")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("../frontend/dist"));

        let initial_admin_password =
            env_with_legacy("PORVEL_ADMIN_PASSWORD", "SUB_PROXY_ADMIN_PASSWORD");

        let public_host = env_non_empty("PORVEL_PUBLIC_HOST");

        let allowed_origins = env_non_empty("PORVEL_ALLOWED_ORIGINS")
            .map(|raw| {
                raw.split(',')
                    .map(|s| s.trim().trim_end_matches('/').to_string())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let trust_proxy = parse_bool_env(env_non_empty("PORVEL_TRUST_PROXY").as_deref());
        let cookie_secure =
            CookieSecureMode::parse(env_non_empty("PORVEL_COOKIE_SECURE").as_deref());

        let detected_lan_ip = public_host
            .clone()
            .or_else(detect_lan_ip)
            .unwrap_or_else(|| "127.0.0.1".to_string());

        let mihomo_dir = data_dir.join("mihomo");
        let mihomo_backups_dir = mihomo_dir.join("backups");
        let logs_dir = data_dir.join("logs");

        Self {
            bind_addr,
            ext_bind_addr,
            db_path: data_dir.join("sub-proxy.db"),
            secrets_path: data_dir.join("secrets.json"),
            admin_creds_path: data_dir.join("admin-credentials.txt"),
            mihomo_binary,
            mihomo_dir,
            mihomo_backups_dir,
            mihomo_controller_port,
            logs_dir,
            frontend_dist_dir,
            detected_lan_ip,
            public_host,
            allowed_origins,
            trust_proxy,
            cookie_secure,
            initial_admin_password,
            data_dir,
        }
    }

    /// Builds a desktop-friendly configuration that respects `PORVEL_*` / `SUB_PROXY_*` env
    /// overrides when set, and otherwise auto-selects free ports for admin, external API, and
    /// Mihomo controller so Porvel Desktop can coexist cleanly with any existing local services.
    pub fn for_desktop(default_data_dir: PathBuf, bundled_mihomo: Option<PathBuf>) -> Self {
        let data_dir = env_with_legacy("PORVEL_DATA_DIR", "SUB_PROXY_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or(default_data_dir);

        let bind_addr = env_with_legacy("PORVEL_BIND_ADDR", "SUB_PROXY_BIND_ADDR").unwrap_or_else(
            || match find_free_tcp_port("127.0.0.1", 8765, 8799, None) {
                Some(port) => format!("127.0.0.1:{}", port),
                None => "127.0.0.1:0".to_string(),
            },
        );
        let chosen_admin_port = parse_port_from_addr(&bind_addr);

        let ext_bind_addr = env_with_legacy("PORVEL_EXT_BIND_ADDR", "SUB_PROXY_EXT_BIND_ADDR")
            .unwrap_or_else(|| {
                match find_free_tcp_port("0.0.0.0", 8766, 8799, chosen_admin_port) {
                    Some(port) => format!("0.0.0.0:{}", port),
                    None => "0.0.0.0:0".to_string(),
                }
            });

        let mihomo_binary = env_with_legacy("PORVEL_MIHOMO_BIN", "SUB_PROXY_MIHOMO_BIN")
            .map(PathBuf::from)
            .or_else(|| bundled_mihomo.filter(|p| p.exists()))
            .unwrap_or_else(detect_mihomo_binary);

        let mihomo_controller_port = env_with_legacy(
            "PORVEL_MIHOMO_CONTROLLER_PORT",
            "SUB_PROXY_MIHOMO_CONTROLLER_PORT",
        )
        .and_then(|v| v.trim().parse::<u16>().ok())
        .unwrap_or_else(|| {
            find_free_tcp_port("127.0.0.1", 19090, 19190, None).unwrap_or(19090)
        });

        let frontend_dist_dir = env_with_legacy("PORVEL_FRONTEND_DIST", "SUB_PROXY_FRONTEND_DIST")
            .map(PathBuf::from)
            .unwrap_or_else(|| data_dir.join("frontend-dist-override"));

        let initial_admin_password =
            env_with_legacy("PORVEL_ADMIN_PASSWORD", "SUB_PROXY_ADMIN_PASSWORD");

        let public_host = env_non_empty("PORVEL_PUBLIC_HOST");

        let allowed_origins = env_non_empty("PORVEL_ALLOWED_ORIGINS")
            .map(|raw| {
                raw.split(',')
                    .map(|s| s.trim().trim_end_matches('/').to_string())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let trust_proxy = parse_bool_env(env_non_empty("PORVEL_TRUST_PROXY").as_deref());
        let cookie_secure =
            CookieSecureMode::parse(env_non_empty("PORVEL_COOKIE_SECURE").as_deref());

        let detected_lan_ip = public_host
            .clone()
            .or_else(detect_lan_ip)
            .unwrap_or_else(|| "127.0.0.1".to_string());

        let mihomo_dir = data_dir.join("mihomo");
        let mihomo_backups_dir = mihomo_dir.join("backups");
        let logs_dir = data_dir.join("logs");

        Self {
            bind_addr,
            ext_bind_addr,
            db_path: data_dir.join("sub-proxy.db"),
            secrets_path: data_dir.join("secrets.json"),
            admin_creds_path: data_dir.join("admin-credentials.txt"),
            mihomo_binary,
            mihomo_dir,
            mihomo_backups_dir,
            mihomo_controller_port,
            logs_dir,
            frontend_dist_dir,
            detected_lan_ip,
            public_host,
            allowed_origins,
            trust_proxy,
            cookie_secure,
            initial_admin_password,
            data_dir,
        }
    }

    pub fn for_test(data_dir: PathBuf, controller_port: u16) -> Self {
        let mihomo_dir = data_dir.join("mihomo");
        let mihomo_backups_dir = mihomo_dir.join("backups");
        let logs_dir = data_dir.join("logs");
        Self {
            bind_addr: "127.0.0.1:0".to_string(),
            ext_bind_addr: "127.0.0.1:0".to_string(),
            db_path: data_dir.join("sub-proxy.db"),
            secrets_path: data_dir.join("secrets.json"),
            admin_creds_path: data_dir.join("admin-credentials.txt"),
            mihomo_binary: detect_mihomo_binary(),
            mihomo_dir,
            mihomo_backups_dir,
            mihomo_controller_port: controller_port,
            logs_dir,
            frontend_dist_dir: data_dir.join("dist_missing"),
            detected_lan_ip: "127.0.0.1".to_string(),
            public_host: None,
            allowed_origins: Vec::new(),
            trust_proxy: false,
            cookie_secure: CookieSecureMode::Auto,
            initial_admin_password: Some("test-admin-pass-12345".to_string()),
            data_dir,
        }
    }

    pub fn ensure_dirs(&self) -> anyhow::Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(&self.mihomo_dir)?;
        std::fs::create_dir_all(&self.mihomo_backups_dir)?;
        std::fs::create_dir_all(&self.logs_dir)?;
        set_dir_permissions_0700(&self.data_dir);
        set_dir_permissions_0700(&self.mihomo_dir);
        set_dir_permissions_0700(&self.mihomo_backups_dir);
        Ok(())
    }

    pub fn current_config_path(&self) -> PathBuf {
        self.mihomo_dir.join("current.yaml")
    }

    pub fn candidate_config_path(&self) -> PathBuf {
        self.mihomo_dir.join("candidate.yaml")
    }

    pub fn mihomo_log_path(&self) -> PathBuf {
        self.logs_dir.join("mihomo.log")
    }

    pub fn mihomo_pid_path(&self) -> PathBuf {
        self.mihomo_dir.join("mihomo.pid")
    }

    pub fn connection_logs_db_path(&self) -> PathBuf {
        self.data_dir.join("connection-logs.db")
    }
}

pub fn parse_port_from_addr(addr: &str) -> Option<u16> {
    addr.rsplit(':')
        .next()
        .and_then(|p| p.trim().parse::<u16>().ok())
        .filter(|&p| p > 0)
}

fn is_tcp_port_available(bind_ip: &str, port: u16) -> bool {
    if std::net::TcpListener::bind((bind_ip, port)).is_err() {
        return false;
    }
    if bind_ip == "0.0.0.0" && std::net::TcpListener::bind(("127.0.0.1", port)).is_err() {
        return false;
    }
    true
}

fn find_free_tcp_port(bind_ip: &str, start: u16, end: u16, skip: Option<u16>) -> Option<u16> {
    for port in start..=end {
        if skip == Some(port) {
            continue;
        }
        if is_tcp_port_available(bind_ip, port) {
            return Some(port);
        }
    }
    None
}

pub fn set_file_permissions_0600(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path) {
            let mut perms = meta.permissions();
            perms.set_mode(0o600);
            let _ = std::fs::set_permissions(path, perms);
        }
    }
}

pub fn set_dir_permissions_0700(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path) {
            let mut perms = meta.permissions();
            perms.set_mode(0o700);
            let _ = std::fs::set_permissions(path, perms);
        }
    }
}

pub fn detect_mihomo_binary() -> PathBuf {
    let candidates = [
        "/usr/local/bin/mihomo",
        "/usr/bin/mihomo",
        "/opt/homebrew/bin/mihomo",
        "/opt/homebrew/opt/mihomo/bin/mihomo",
        "./mihomo",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.exists() {
            return p;
        }
    }
    PathBuf::from("mihomo")
}

fn is_virtual_iface(iface: &str) -> bool {
    let lower = iface.trim().to_ascii_lowercase();
    lower.is_empty()
        || lower.starts_with("lo")
        || lower.starts_with("utun")
        || lower.starts_with("tun")
        || lower.starts_with("tap")
        || lower.starts_with("bridge")
        || lower.starts_with("br-")
        || lower.starts_with("docker")
        || lower.starts_with("veth")
        || lower.starts_with("virbr")
        || lower.starts_with("cni")
        || lower.starts_with("flannel")
        || lower.starts_with("tailscale")
        || lower.starts_with("wg")
        || lower.starts_with("zt")
        || lower.starts_with("cali")
        || lower.starts_with("kube")
        || lower.starts_with("awdl")
        || lower.starts_with("llw")
        || lower.starts_with("gif")
        || lower.starts_with("stf")
        || lower.starts_with("ipsec")
        || lower.starts_with("ppp")
        || lower.starts_with("ap")
        || lower.contains("vethernet")
}

fn is_preferred_physical_iface(iface: &str) -> bool {
    let lower = iface.trim().to_ascii_lowercase();
    lower.starts_with("en")
        || lower.starts_with("eth")
        || lower.starts_with("wl")
        || lower.starts_with("em")
        || lower.starts_with("wi-fi")
        || lower.starts_with("ethernet")
}

fn is_cgnat_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (64..=127).contains(&o[1])
}

fn is_rfc1918_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 10
        || (o[0] == 172 && (16..=31).contains(&o[1]))
        || (o[0] == 192 && o[1] == 168)
}

fn is_usable_lan_ipv4(ip: Ipv4Addr) -> bool {
    !ip.is_loopback()
        && !ip.is_unspecified()
        && !ip.is_link_local()
        && !ip.is_multicast()
        && !ip.is_broadcast()
        && !is_cgnat_ipv4(ip)
}

fn select_best_lan_ipv4(ifaces: &[(String, Ipv4Addr)]) -> Option<Ipv4Addr> {
    let mut rfc1918_any: Option<Ipv4Addr> = None;
    let mut usable_any: Option<Ipv4Addr> = None;

    for (name, ip) in ifaces {
        if is_virtual_iface(name) || !is_usable_lan_ipv4(*ip) {
            continue;
        }
        if is_rfc1918_ipv4(*ip) {
            if is_preferred_physical_iface(name) {
                return Some(*ip);
            }
            if rfc1918_any.is_none() {
                rfc1918_any = Some(*ip);
            }
        } else if usable_any.is_none() {
            usable_any = Some(*ip);
        }
    }

    rfc1918_any.or(usable_any)
}

pub fn detect_lan_ip() -> Option<String> {
    // 0. Explicit override via PORVEL_PUBLIC_HOST (ideal for Docker Bridge / NAT / Cloud)
    if let Some(host) = env_non_empty("PORVEL_PUBLIC_HOST") {
        return Some(host);
    }

    // 1. Cross-platform network interface enumeration via `if-addrs`
    if let Ok(addrs) = if_addrs::get_if_addrs() {
        let ipv4_ifaces: Vec<(String, Ipv4Addr)> = addrs
            .into_iter()
            .filter_map(|iface| match iface.addr {
                if_addrs::IfAddr::V4(v4) => Some((iface.name, v4.ip)),
                _ => None,
            })
            .collect();
        if let Some(ip) = select_best_lan_ipv4(&ipv4_ifaces) {
            return Some(ip.to_string());
        }
    }

    // 2. Fallback: UDP connect trick (doesn't send packets)
    if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("8.8.8.8:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                match addr.ip() {
                    IpAddr::V4(v4) if is_usable_lan_ipv4(v4) => return Some(v4.to_string()),
                    IpAddr::V6(v6) if !v6.is_loopback() && !v6.is_unspecified() => {
                        return Some(v6.to_string())
                    }
                    _ => {}
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn test_lan_ip_classification() {
        assert!(is_rfc1918_ipv4("192.168.1.111".parse().unwrap()));
        assert!(is_rfc1918_ipv4("10.0.0.5".parse().unwrap()));
        assert!(is_rfc1918_ipv4("172.16.8.1".parse().unwrap()));
        assert!(!is_usable_lan_ipv4("127.0.0.1".parse().unwrap()));
        assert!(!is_usable_lan_ipv4("169.254.10.2".parse().unwrap()));
        assert!(!is_usable_lan_ipv4("100.75.229.12".parse().unwrap())); // Tailscale/CGNAT
        assert!(is_virtual_iface("utun4"));
        assert!(is_virtual_iface("bridge100"));
        assert!(is_virtual_iface("docker0"));
        assert!(is_virtual_iface("veth1234"));
        assert!(is_virtual_iface("br-abc123"));
        assert!(!is_virtual_iface("en9"));
        assert!(!is_virtual_iface("eth0"));
    }

    #[test]
    fn test_select_best_lan_ipv4_prefers_physical_rfc1918() {
        let ifaces = vec![
            ("lo0".to_string(), "127.0.0.1".parse().unwrap()),
            ("docker0".to_string(), "172.17.0.1".parse().unwrap()),
            ("utun3".to_string(), "100.64.0.1".parse().unwrap()),
            ("eth0".to_string(), "192.168.10.42".parse().unwrap()),
        ];
        assert_eq!(
            select_best_lan_ipv4(&ifaces),
            Some("192.168.10.42".parse().unwrap())
        );

        let public_only = vec![
            ("docker0".to_string(), "172.17.0.1".parse().unwrap()),
            ("ens3".to_string(), "203.0.113.10".parse().unwrap()),
        ];
        assert_eq!(
            select_best_lan_ipv4(&public_only),
            Some("203.0.113.10".parse().unwrap())
        );
    }

    #[test]
    fn test_env_with_legacy_priority_and_fallback() {
        let _guard = ENV_LOCK.lock().unwrap();
        let primary = "PORVEL_TEST_SAMPLE_VAR";
        let legacy = "SUB_PROXY_TEST_SAMPLE_VAR";

        std::env::remove_var(primary);
        std::env::remove_var(legacy);
        assert_eq!(env_with_legacy(primary, legacy), None);

        std::env::set_var(legacy, "legacy_val");
        assert_eq!(
            env_with_legacy(primary, legacy).as_deref(),
            Some("legacy_val")
        );

        std::env::set_var(primary, "porvel_val");
        assert_eq!(
            env_with_legacy(primary, legacy).as_deref(),
            Some("porvel_val")
        );

        // Blank primary falls back to legacy
        std::env::set_var(primary, "   ");
        assert_eq!(
            env_with_legacy(primary, legacy).as_deref(),
            Some("legacy_val")
        );

        std::env::remove_var(primary);
        std::env::remove_var(legacy);
    }

    #[test]
    fn test_cookie_secure_mode_parsing() {
        assert_eq!(CookieSecureMode::parse(None), CookieSecureMode::Auto);
        assert_eq!(CookieSecureMode::parse(Some("auto")), CookieSecureMode::Auto);
        assert_eq!(CookieSecureMode::parse(Some("true")), CookieSecureMode::Always);
        assert_eq!(CookieSecureMode::parse(Some("1")), CookieSecureMode::Always);
        assert_eq!(CookieSecureMode::parse(Some("false")), CookieSecureMode::Never);
        assert_eq!(CookieSecureMode::parse(Some("0")), CookieSecureMode::Never);
    }

    #[test]
    fn test_public_host_overrides_detect_lan_ip() {
        let _guard = ENV_LOCK.lock().unwrap();
        std::env::set_var("PORVEL_PUBLIC_HOST", "proxy.porvel.example");
        assert_eq!(detect_lan_ip().as_deref(), Some("proxy.porvel.example"));
        std::env::remove_var("PORVEL_PUBLIC_HOST");
    }

    #[test]
    fn test_for_desktop_avoids_occupied_ports_and_uses_bundled_mihomo() {
        let _guard = ENV_LOCK.lock().unwrap();
        // Clear any ambient overrides that could interfere
        for key in [
            "PORVEL_DATA_DIR",
            "SUB_PROXY_DATA_DIR",
            "PORVEL_BIND_ADDR",
            "SUB_PROXY_BIND_ADDR",
            "PORVEL_EXT_BIND_ADDR",
            "SUB_PROXY_EXT_BIND_ADDR",
            "PORVEL_MIHOMO_BIN",
            "SUB_PROXY_MIHOMO_BIN",
            "PORVEL_MIHOMO_CONTROLLER_PORT",
            "SUB_PROXY_MIHOMO_CONTROLLER_PORT",
        ] {
            std::env::remove_var(key);
        }

        // Hold 127.0.0.1:8765 and 127.0.0.1:19090 if they happen to be free
        let occupied_admin = std::net::TcpListener::bind("127.0.0.1:8765").ok();
        let occupied_ctrl = std::net::TcpListener::bind("127.0.0.1:19090").ok();

        let tmp = tempfile::TempDir::new().unwrap();
        let fake_mihomo = tmp.path().join("mihomo-bundled");
        std::fs::write(&fake_mihomo, b"dummy").unwrap();

        let cfg = AppConfig::for_desktop(tmp.path().to_path_buf(), Some(fake_mihomo.clone()));
        assert_eq!(cfg.data_dir, tmp.path());
        assert_eq!(cfg.mihomo_binary, fake_mihomo);

        let admin_port = parse_port_from_addr(&cfg.bind_addr);
        let ext_port = parse_port_from_addr(&cfg.ext_bind_addr);
        if occupied_admin.is_some() {
            assert_ne!(admin_port, Some(8765), "must skip occupied 8765");
        }
        if occupied_ctrl.is_some() {
            assert_ne!(cfg.mihomo_controller_port, 19090, "must skip occupied 19090");
        }
        assert_ne!(admin_port, ext_port, "admin and ext ports must not collide");

        drop(occupied_admin);
        drop(occupied_ctrl);
    }
}

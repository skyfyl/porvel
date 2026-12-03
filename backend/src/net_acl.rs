use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub const DEFAULT_EXTERNAL_IP_WHITELIST: &str =
    "127.0.0.1/32,::1/128,10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,fc00::/7,fe80::/10";

pub fn format_host_port(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{}]:{}", host, port)
    } else {
        format!("{}:{}", host, port)
    }
}

pub fn canonical_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(v4) => IpAddr::V4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                IpAddr::V4(v4)
            } else {
                IpAddr::V6(v6)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IpCidr {
    pub network: IpAddr,
    pub prefix_len: u8,
}

impl IpCidr {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let s = raw.trim();
        if s.is_empty() {
            return Err("空的 IP/CIDR 条目".to_string());
        }
        let (ip_str, prefix_opt) = match s.split_once('/') {
            Some((a, b)) => (a.trim(), Some(b.trim())),
            None => (s, None),
        };
        let ip: IpAddr = ip_str
            .parse()
            .map_err(|_| format!("无效的 IP 地址: {}", raw))?;
        let ip = canonical_ip(ip);
        let max_bits: u8 = match ip {
            IpAddr::V4(_) => 32,
            IpAddr::V6(_) => 128,
        };
        let prefix_len = match prefix_opt {
            Some(p) => {
                let n: u8 = p
                    .parse()
                    .map_err(|_| format!("无效的 CIDR 掩码长度: {}", raw))?;
                if n > max_bits {
                    return Err(format!("CIDR 掩码超出范围 (0..={}): {}", max_bits, raw));
                }
                n
            }
            None => max_bits,
        };
        Ok(Self {
            network: mask_ip(ip, prefix_len),
            prefix_len,
        })
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        let target = canonical_ip(ip);
        match (self.network, target) {
            (IpAddr::V4(net), IpAddr::V4(addr)) => {
                let mask = ipv4_mask(self.prefix_len);
                (u32::from(net) & mask) == (u32::from(addr) & mask)
            }
            (IpAddr::V6(net), IpAddr::V6(addr)) => {
                let mask = ipv6_mask(self.prefix_len);
                (u128::from(net) & mask) == (u128::from(addr) & mask)
            }
            _ => false,
        }
    }

    pub fn is_wildcard_all(&self) -> bool {
        self.prefix_len == 0
    }
}

fn ipv4_mask(prefix_len: u8) -> u32 {
    if prefix_len == 0 {
        0
    } else if prefix_len >= 32 {
        u32::MAX
    } else {
        u32::MAX << (32 - prefix_len)
    }
}

fn ipv6_mask(prefix_len: u8) -> u128 {
    if prefix_len == 0 {
        0
    } else if prefix_len >= 128 {
        u128::MAX
    } else {
        u128::MAX << (128 - prefix_len)
    }
}

fn mask_ip(ip: IpAddr, prefix_len: u8) -> IpAddr {
    match ip {
        IpAddr::V4(v4) => IpAddr::V4(Ipv4Addr::from(u32::from(v4) & ipv4_mask(prefix_len))),
        IpAddr::V6(v6) => IpAddr::V6(Ipv6Addr::from(u128::from(v6) & ipv6_mask(prefix_len))),
    }
}

pub fn parse_whitelist(raw: &str) -> Result<Vec<IpCidr>, String> {
    let mut rules = Vec::new();
    for part in raw.split(|c: char| c == ',' || c == '\n' || c == ';' || c.is_whitespace()) {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        rules.push(IpCidr::parse(trimmed)?);
    }
    if rules.is_empty() {
        return Err("IP 白名单至少需要包含一个有效 IP 或 CIDR 网段".to_string());
    }
    Ok(rules)
}

pub fn is_ip_allowed(ip: IpAddr, rules: &[IpCidr]) -> bool {
    let canon = canonical_ip(ip);
    rules.iter().any(|r| r.contains(canon))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_whitelist_allows_loopback_and_rfc1918_and_blocks_public() {
        let rules = parse_whitelist(DEFAULT_EXTERNAL_IP_WHITELIST).unwrap();
        assert!(is_ip_allowed("127.0.0.1".parse().unwrap(), &rules));
        assert!(is_ip_allowed("::1".parse().unwrap(), &rules));
        assert!(is_ip_allowed("192.168.1.133".parse().unwrap(), &rules));
        assert!(is_ip_allowed("10.20.30.40".parse().unwrap(), &rules));
        assert!(is_ip_allowed("172.16.0.5".parse().unwrap(), &rules));
        assert!(is_ip_allowed("172.31.255.254".parse().unwrap(), &rules));
        assert!(is_ip_allowed("fd12:3456::1".parse().unwrap(), &rules));
        assert!(is_ip_allowed("fe80::1".parse().unwrap(), &rules));

        // IPv4-mapped IPv6 must normalize and match IPv4 rules
        let mapped_lan: IpAddr = "::ffff:192.168.1.50".parse().unwrap();
        assert!(is_ip_allowed(mapped_lan, &rules));
        let mapped_pub: IpAddr = "::ffff:8.8.8.8".parse().unwrap();
        assert!(!is_ip_allowed(mapped_pub, &rules));

        // Public IPs must be rejected
        assert!(!is_ip_allowed("8.8.8.8".parse().unwrap(), &rules));
        assert!(!is_ip_allowed("172.32.0.1".parse().unwrap(), &rules));
        assert!(!is_ip_allowed("2606:4700:4700::1111".parse().unwrap(), &rules));
    }

    #[test]
    fn test_single_ip_and_invalid_cidr() {
        let rules = parse_whitelist("192.168.1.50, 2001:db8::1/128").unwrap();
        assert!(is_ip_allowed("192.168.1.50".parse().unwrap(), &rules));
        assert!(!is_ip_allowed("192.168.1.51".parse().unwrap(), &rules));
        assert!(is_ip_allowed("2001:db8::1".parse().unwrap(), &rules));

        assert!(parse_whitelist("").is_err());
        assert!(parse_whitelist("not-an-ip").is_err());
        assert!(parse_whitelist("192.168.1.1/33").is_err());
        assert!(parse_whitelist("::1/129").is_err());
    }

    #[test]
    fn test_wildcard_zero_prefix() {
        let r = IpCidr::parse("0.0.0.0/0").unwrap();
        assert!(r.is_wildcard_all());
        assert!(r.contains("8.8.8.8".parse().unwrap()));
    }
}

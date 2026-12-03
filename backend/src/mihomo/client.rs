use anyhow::{bail, Result};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MihomoVersion {
    pub meta: Option<bool>,
    pub version: String,
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    let opt = Option::<T>::deserialize(deserializer)?;
    Ok(opt.unwrap_or_default())
}

fn deserialize_u16_flexible<'de, D>(deserializer: D) -> std::result::Result<u16, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum PortVal {
        Num(u64),
        Str(String),
    }

    let opt = Option::<PortVal>::deserialize(deserializer)?;
    let parsed = match opt {
        None => 0,
        Some(PortVal::Num(n)) => u16::try_from(n).unwrap_or(0),
        Some(PortVal::Str(s)) => s.trim().parse::<u16>().unwrap_or(0),
    };
    Ok(parsed)
}

fn deserialize_u64_flexible<'de, D>(deserializer: D) -> std::result::Result<u64, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum NumVal {
        Num(u64),
        Signed(i64),
        Str(String),
    }

    let opt = Option::<NumVal>::deserialize(deserializer)?;
    let parsed = match opt {
        None => 0,
        Some(NumVal::Num(n)) => n,
        Some(NumVal::Signed(n)) => n.max(0) as u64,
        Some(NumVal::Str(s)) => s.trim().parse::<u64>().unwrap_or(0),
    };
    Ok(parsed)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MihomoConnectionMetadata {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub network: String,
    #[serde(rename = "type", default, deserialize_with = "deserialize_null_default")]
    pub conn_type: String,
    #[serde(rename = "sourceIP", default, deserialize_with = "deserialize_null_default")]
    pub source_ip: String,
    #[serde(rename = "destinationIP", default, deserialize_with = "deserialize_null_default")]
    pub destination_ip: String,
    #[serde(default, deserialize_with = "deserialize_u16_flexible")]
    pub source_port: u16,
    #[serde(default, deserialize_with = "deserialize_u16_flexible")]
    pub destination_port: u16,
    #[serde(rename = "inboundIP", default, deserialize_with = "deserialize_null_default")]
    pub inbound_ip: String,
    #[serde(default, deserialize_with = "deserialize_u16_flexible")]
    pub inbound_port: u16,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub inbound_name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub host: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub sniff_host: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MihomoConnection {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub metadata: MihomoConnectionMetadata,
    #[serde(default, deserialize_with = "deserialize_u64_flexible")]
    pub upload: u64,
    #[serde(default, deserialize_with = "deserialize_u64_flexible")]
    pub download: u64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub start: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub chains: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub rule: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub rule_payload: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MihomoConnectionsResponse {
    #[serde(default, deserialize_with = "deserialize_u64_flexible")]
    pub download_total: u64,
    #[serde(default, deserialize_with = "deserialize_u64_flexible")]
    pub upload_total: u64,
    #[serde(default, deserialize_with = "deserialize_u64_flexible")]
    pub memory: u64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub connections: Vec<MihomoConnection>,
}

#[derive(Clone)]
pub struct MihomoClient {
    base_url: String,
    secret: String,
    http: reqwest::Client,
}

impl MihomoClient {
    pub fn new(controller_port: u16, secret: String) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(5))
            .no_proxy()
            .build()?;
        Ok(Self {
            base_url: format!("http://127.0.0.1:{}", controller_port),
            secret,
            http,
        })
    }

    pub async fn version(&self) -> Result<MihomoVersion> {
        let resp = self
            .http
            .get(format!("{}/version", self.base_url))
            .header("Authorization", format!("Bearer {}", self.secret))
            .send()
            .await?;
        if !resp.status().is_success() {
            bail!("Mihomo Controller /version returned HTTP {}", resp.status());
        }
        Ok(resp.json::<MihomoVersion>().await?)
    }

    pub async fn reload_config(&self, abs_config_path: &Path) -> Result<()> {
        let payload = serde_json::json!({
            "path": abs_config_path.to_string_lossy()
        });
        let resp = self
            .http
            .put(format!("{}/configs?force=true", self.base_url))
            .header("Authorization", format!("Bearer {}", self.secret))
            .json(&payload)
            .send()
            .await?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            bail!("Mihomo 热重载失败 (HTTP {}): {}", status, body);
        }
        Ok(())
    }

    pub async fn proxy_count(&self) -> Result<usize> {
        let proxies = self.get_all_proxies().await?;
        Ok(proxies.len())
    }

    pub async fn get_all_proxies(&self) -> Result<HashMap<String, serde_json::Value>> {
        let resp = self
            .http
            .get(format!("{}/proxies", self.base_url))
            .header("Authorization", format!("Bearer {}", self.secret))
            .send()
            .await?;
        if !resp.status().is_success() {
            bail!("Mihomo Controller /proxies returned HTTP {}", resp.status());
        }
        let val: serde_json::Value = resp.json().await?;
        let map = val
            .get("proxies")
            .and_then(|p| p.as_object())
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        Ok(map)
    }

    pub async fn get_proxy(&self, name: &str) -> Result<serde_json::Value> {
        let resp = self
            .http
            .get(format!("{}/proxies/{}", self.base_url, name))
            .header("Authorization", format!("Bearer {}", self.secret))
            .send()
            .await?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            bail!(
                "Mihomo Controller /proxies/{} returned HTTP {}: {}",
                name,
                status,
                body
            );
        }
        Ok(resp.json::<serde_json::Value>().await?)
    }

    /// Triggers an on-demand delay test for a proxy group via `GET /group/{name}/delay?url=...&timeout=...`.
    /// Returns a map of `mihomo_name -> delay_ms` for reachable members.
    pub async fn group_delay(
        &self,
        group_name: &str,
        url: &str,
        timeout_ms: u32,
        expected_status: Option<&str>,
    ) -> Result<HashMap<String, u64>> {
        let http_timeout = Duration::from_millis(timeout_ms as u64 + 5000);
        let timeout_str = timeout_ms.to_string();
        let mut query: Vec<(&str, &str)> = vec![("url", url), ("timeout", &timeout_str)];
        if let Some(exp) = expected_status.map(str::trim).filter(|s| !s.is_empty()) {
            query.push(("expected", exp));
        }
        let resp = self
            .http
            .get(format!("{}/group/{}/delay", self.base_url, group_name))
            .header("Authorization", format!("Bearer {}", self.secret))
            .query(&query)
            .timeout(http_timeout)
            .send()
            .await?;

        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            // Mihomo returns 503/504 when all nodes in a group fail delay test; distinguish vs controller error
            if status.as_u16() == 503 || status.as_u16() == 504 {
                return Ok(HashMap::new());
            }
            bail!(
                "Mihomo Controller /group/{}/delay returned HTTP {}: {}",
                group_name,
                status,
                body
            );
        }
        let parsed: HashMap<String, u64> = serde_json::from_str(&body).unwrap_or_default();
        Ok(parsed)
    }

    /// Fetches active connections snapshot from Mihomo Controller `GET /connections`.
    pub async fn get_connections(&self) -> Result<MihomoConnectionsResponse> {
        let resp = self
            .http
            .get(format!("{}/connections", self.base_url))
            .header("Authorization", format!("Bearer {}", self.secret))
            .timeout(Duration::from_secs(3))
            .send()
            .await?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            bail!(
                "Mihomo Controller /connections returned HTTP {}: {}",
                status,
                body
            );
        }
        Ok(resp.json::<MihomoConnectionsResponse>().await?)
    }

    /// Closes a single active connection via `DELETE /connections/{id}`.
    /// Returns `Ok(true)` if closed, `Ok(false)` if Mihomo returned 404 (already closed).
    pub async fn close_connection(&self, conn_id: &str) -> Result<bool> {
        if conn_id.is_empty()
            || conn_id.contains('/')
            || conn_id.contains('?')
            || conn_id.contains('#')
            || conn_id.contains("..")
        {
            bail!("Invalid connection ID");
        }
        let resp = self
            .http
            .delete(format!("{}/connections/{}", self.base_url, conn_id))
            .header("Authorization", format!("Bearer {}", self.secret))
            .timeout(Duration::from_secs(5))
            .send()
            .await?;
        let status = resp.status();
        if status.is_success() {
            return Ok(true);
        }
        if status.as_u16() == 404 {
            return Ok(false);
        }
        let body = resp.text().await.unwrap_or_default();
        bail!(
            "Mihomo Controller DELETE /connections/{} returned HTTP {}: {}",
            conn_id,
            status,
            body
        );
    }

    /// Closes all active connections via `DELETE /connections`.
    pub async fn close_all_connections(&self) -> Result<()> {
        let resp = self
            .http
            .delete(format!("{}/connections", self.base_url))
            .header("Authorization", format!("Bearer {}", self.secret))
            .timeout(Duration::from_secs(5))
            .send()
            .await?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            bail!(
                "Mihomo Controller DELETE /connections returned HTTP {}: {}",
                status,
                body
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_deserialize_connections_null_and_flexible_ports() {
        // 1. connections: null
        let raw_null = r#"{"downloadTotal":100,"uploadTotal":50,"memory":1024,"connections":null}"#;
        let parsed: MihomoConnectionsResponse = serde_json::from_str(raw_null).unwrap();
        assert_eq!(parsed.download_total, 100);
        assert_eq!(parsed.upload_total, 50);
        assert_eq!(parsed.memory, 1024);
        assert!(parsed.connections.is_empty());

        // 2. inboundPort as string vs integer, chains null
        let raw_mixed = r#"{
            "downloadTotal": 2048,
            "uploadTotal": 512,
            "memory": 4096,
            "connections": [
                {
                    "id": "conn-1",
                    "metadata": {
                        "network": "tcp",
                        "type": "HTTP Connect",
                        "sourceIP": "192.168.1.25",
                        "destinationIP": "1.1.1.1",
                        "sourcePort": "54321",
                        "destinationPort": 443,
                        "inboundPort": "30000",
                        "inboundName": "listener_30000",
                        "host": "api.openai.com",
                        "sniffHost": ""
                    },
                    "upload": 120,
                    "download": 900,
                    "start": "2026-11-29T12:00:00Z",
                    "chains": ["A01__HK01__abcd", "GRP__11111111"]
                },
                {
                    "id": "conn-2",
                    "metadata": {
                        "network": "udp",
                        "type": "Socks5",
                        "sourceIP": "127.0.0.1",
                        "destinationIP": "8.8.8.8",
                        "sourcePort": 60000,
                        "destinationPort": "53",
                        "inboundPort": 20001,
                        "inboundName": "listener_20001",
                        "host": ""
                    },
                    "upload": 10,
                    "download": 20,
                    "start": "2026-11-29T12:00:01Z",
                    "chains": null
                }
            ]
        }"#;
        let resp: MihomoConnectionsResponse = serde_json::from_str(raw_mixed).unwrap();
        assert_eq!(resp.connections.len(), 2);
        assert_eq!(resp.connections[0].metadata.inbound_port, 30000);
        assert_eq!(resp.connections[0].metadata.source_port, 54321);
        assert_eq!(resp.connections[0].metadata.destination_port, 443);
        assert_eq!(resp.connections[0].chains.len(), 2);

        assert_eq!(resp.connections[1].metadata.inbound_port, 20001);
        assert_eq!(resp.connections[1].metadata.source_port, 60000);
        assert_eq!(resp.connections[1].metadata.destination_port, 53);
        assert!(resp.connections[1].chains.is_empty());
    }
}

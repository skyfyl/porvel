use crate::config::{set_file_permissions_0600, AppConfig};
use crate::error::{AppError, AppResult};
use chrono::{DateTime, Duration, Utc};
use hmac::{Hmac, Mac};
use rand::distributions::Alphanumeric;
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::RwLock;
use subtle::ConstantTimeEq;

type HmacSha256 = Hmac<Sha256>;

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecretsStore {
    pub admin_username: String,
    pub admin_password_salt: String,
    pub admin_password_hash: String,
    pub mihomo_secret: String,
    pub proxy_username: String,
    pub proxy_password: String,
    pub session_signing_key: String,
    #[serde(default = "default_true")]
    pub setup_completed: bool,
}

#[derive(Debug, Clone)]
pub struct SessionInfo {
    pub username: String,
    pub csrf_token: String,
    pub expires_at: DateTime<Utc>,
}

pub struct AuthManager {
    secrets: RwLock<SecretsStore>,
    secrets_path: std::path::PathBuf,
    sessions: RwLock<HashMap<String, SessionInfo>>,
}

impl AuthManager {
    pub fn load_or_init(cfg: &AppConfig) -> anyhow::Result<Self> {
        if cfg.secrets_path.exists() {
            let content = std::fs::read_to_string(&cfg.secrets_path)?;
            let secrets: SecretsStore = serde_json::from_str(&content)?;
            set_file_permissions_0600(&cfg.secrets_path);
            return Ok(Self {
                secrets: RwLock::new(secrets),
                secrets_path: cfg.secrets_path.clone(),
                sessions: RwLock::new(HashMap::new()),
            });
        }

        let admin_username = "admin".to_string();
        let initial_pw = cfg
            .initial_admin_password
            .clone()
            .unwrap_or_else(|| random_alnum(20));
        let salt = random_alnum(24);
        let hash = hash_password(&salt, &initial_pw);

        let setup_completed = cfg.initial_admin_password.is_some();
        let secrets = SecretsStore {
            admin_username: admin_username.clone(),
            admin_password_salt: salt,
            admin_password_hash: hash,
            mihomo_secret: random_alnum(32),
            proxy_username: format!("pv_{}", random_alnum(8).to_lowercase()),
            proxy_password: random_alnum(24),
            session_signing_key: random_alnum(48),
            setup_completed,
        };

        let json_str = serde_json::to_string_pretty(&secrets)?;
        std::fs::write(&cfg.secrets_path, json_str)?;
        set_file_permissions_0600(&cfg.secrets_path);

        // Write initial admin credentials file with strict 0600 permissions for first-time local setup
        let creds_note = format!(
            "# Porvel Initial Admin Credentials (chmod 600)\n# Complete the Setup Wizard or change password in Web UI -> Settings after first login.\nusername={}\npassword={}\n",
            admin_username, initial_pw
        );
        std::fs::write(&cfg.admin_creds_path, creds_note)?;
        set_file_permissions_0600(&cfg.admin_creds_path);

        Ok(Self {
            secrets: RwLock::new(secrets),
            secrets_path: cfg.secrets_path.clone(),
            sessions: RwLock::new(HashMap::new()),
        })
    }

    pub fn is_setup_completed(&self) -> bool {
        self.secrets.read().unwrap().setup_completed
    }

    fn issue_session(&self, username: &str) -> (String, SessionInfo) {
        let token = random_alnum(48);
        let csrf = random_alnum(32);
        let info = SessionInfo {
            username: username.to_string(),
            csrf_token: csrf,
            expires_at: Utc::now() + Duration::hours(24),
        };
        let mut sessions = self.sessions.write().unwrap();
        let now = Utc::now();
        sessions.retain(|_, v| v.expires_at > now);
        sessions.insert(token.clone(), info.clone());
        (token, info)
    }

    pub fn complete_setup(&self, username: &str, password: &str) -> AppResult<(String, SessionInfo)> {
        let clean_user = username.trim();
        if clean_user.is_empty() {
            return Err(AppError::bad_request(
                "INVALID_USERNAME",
                "管理员用户名不能为空",
            ));
        }
        if password.len() < 8 {
            return Err(AppError::bad_request(
                "WEAK_PASSWORD",
                "密码长度至少 8 位",
            ));
        }

        {
            let mut sec = self.secrets.write().unwrap();
            if sec.setup_completed {
                return Err(AppError::forbidden(
                    "SETUP_ALREADY_COMPLETED",
                    "初始化向导已完成，请直接登录",
                ));
            }
            let new_salt = random_alnum(24);
            sec.admin_username = clean_user.to_string();
            sec.admin_password_hash = hash_password(&new_salt, password);
            sec.admin_password_salt = new_salt;
            sec.setup_completed = true;
            let json_str = serde_json::to_string_pretty(&*sec)
                .map_err(|e| AppError::internal(e.to_string()))?;
            std::fs::write(&self.secrets_path, json_str)
                .map_err(|e| AppError::internal(e.to_string()))?;
            set_file_permissions_0600(&self.secrets_path);
        }

        Ok(self.issue_session(clean_user))
    }

    pub fn verify_login(&self, username: &str, password: &str) -> AppResult<(String, SessionInfo)> {
        let sec = self.secrets.read().unwrap();
        if username != sec.admin_username {
            return Err(AppError::unauthorized("INVALID_CREDENTIALS", "用户名或密码错误"));
        }
        let candidate = hash_password(&sec.admin_password_salt, password);
        let ok: bool = candidate.as_bytes().ct_eq(sec.admin_password_hash.as_bytes()).into();
        if !ok {
            return Err(AppError::unauthorized("INVALID_CREDENTIALS", "用户名或密码错误"));
        }
        drop(sec);

        Ok(self.issue_session(username))
    }

    pub fn validate_session(&self, token: &str) -> Option<SessionInfo> {
        let sessions = self.sessions.read().unwrap();
        let info = sessions.get(token)?;
        if info.expires_at > Utc::now() {
            Some(info.clone())
        } else {
            None
        }
    }

    pub fn revoke_session(&self, token: &str) {
        let mut sessions = self.sessions.write().unwrap();
        sessions.remove(token);
    }

    pub fn change_password(&self, old_password: &str, new_password: &str) -> AppResult<()> {
        if new_password.len() < 8 {
            return Err(AppError::bad_request(
                "WEAK_PASSWORD",
                "新密码长度至少 8 位",
            ));
        }
        let mut sec = self.secrets.write().unwrap();
        let candidate = hash_password(&sec.admin_password_salt, old_password);
        let ok: bool = candidate.as_bytes().ct_eq(sec.admin_password_hash.as_bytes()).into();
        if !ok {
            return Err(AppError::unauthorized("INVALID_CREDENTIALS", "当前密码错误"));
        }
        let new_salt = random_alnum(24);
        sec.admin_password_hash = hash_password(&new_salt, new_password);
        sec.admin_password_salt = new_salt;
        let json_str = serde_json::to_string_pretty(&*sec)
            .map_err(|e| AppError::internal(e.to_string()))?;
        std::fs::write(&self.secrets_path, json_str)
            .map_err(|e| AppError::internal(e.to_string()))?;
        set_file_permissions_0600(&self.secrets_path);
        Ok(())
    }

    pub fn generate_proxy_credentials() -> (String, String) {
        (
            format!("pv_{}", random_alnum(8).to_lowercase()),
            random_alnum(24),
        )
    }

    pub fn set_proxy_credentials(&self, username: String, password: String) -> AppResult<(String, String)> {
        let mut sec = self.secrets.write().unwrap();
        sec.proxy_username = username;
        sec.proxy_password = password;
        let creds = (sec.proxy_username.clone(), sec.proxy_password.clone());
        let json_str = serde_json::to_string_pretty(&*sec)
            .map_err(|e| AppError::internal(e.to_string()))?;
        std::fs::write(&self.secrets_path, json_str)
            .map_err(|e| AppError::internal(e.to_string()))?;
        set_file_permissions_0600(&self.secrets_path);
        Ok(creds)
    }

    pub fn rotate_proxy_credentials(&self) -> AppResult<(String, String)> {
        let (u, p) = Self::generate_proxy_credentials();
        self.set_proxy_credentials(u, p)
    }

    pub fn mihomo_secret(&self) -> String {
        self.secrets.read().unwrap().mihomo_secret.clone()
    }

    pub fn proxy_credentials(&self) -> (String, String) {
        let sec = self.secrets.read().unwrap();
        (sec.proxy_username.clone(), sec.proxy_password.clone())
    }
}

pub fn random_alnum(len: usize) -> String {
    rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(len)
        .map(char::from)
        .collect()
}

fn hash_password(salt: &str, password: &str) -> String {
    // Iterative HMAC-SHA256 stretching (10,000 rounds)
    let mut current = {
        let mut mac = HmacSha256::new_from_slice(salt.as_bytes()).expect("hmac key");
        mac.update(password.as_bytes());
        mac.finalize().into_bytes().to_vec()
    };
    for _ in 0..10_000 {
        let mut mac = HmacSha256::new_from_slice(salt.as_bytes()).expect("hmac key");
        mac.update(&current);
        mac.update(password.as_bytes());
        current = mac.finalize().into_bytes().to_vec();
    }
    hex::encode(current)
}

/// Redacts sensitive query strings, credentials, and long path tokens in URLs and error messages.
pub fn redact_url(input: &str) -> String {
    if let Ok(parsed) = url::Url::parse(input) {
        let host = parsed.host_str().unwrap_or("unknown");
        let port_part = parsed
            .port()
            .map(|p| format!(":{}", p))
            .unwrap_or_default();
        let path_prefix = parsed
            .path_segments()
            .and_then(|mut segs| segs.next())
            .filter(|s| !s.is_empty())
            .map(|s| format!("/{}/***", s))
            .unwrap_or_else(|| "/***".to_string());
        format!("{}://{}{}{}", parsed.scheme(), host, port_part, path_prefix)
    } else {
        // Not a URL (e.g. Sub-Store subscription name)
        input.to_string()
    }
}

pub fn redact_error_message(msg: &str) -> String {
    let mut out = String::with_capacity(msg.len());
    for token in msg.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        let lower = token.to_lowercase();
        let trimmed = token.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | '.' | ';' | '"' | '\''));
        let trimmed_lower = trimmed.to_lowercase();
        if trimmed_lower.starts_with("http://")
            || trimmed_lower.starts_with("https://")
            || trimmed_lower.starts_with("socks5://")
            || trimmed_lower.starts_with("socks5h://")
        {
            out.push_str(&redact_url(trimmed));
        } else if lower.contains("password=")
            || lower.contains("token=")
            || lower.contains("secret=")
            || lower.contains("uuid=")
            || lower.contains("authorization:")
            || lower.contains("bearer ")
        {
            out.push_str("<REDACTED>");
        } else {
            out.push_str(token);
        }
    }
    if out.len() > 500 {
        let mut cutoff = 500;
        while cutoff > 0 && !out.is_char_boundary(cutoff) {
            cutoff -= 1;
        }
        out.truncate(cutoff);
        out.push_str("...");
    }
    out
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_redact_url_hides_tokens() {
        let u = "https://sub.example.com/link/SECRETTOKEN123?clash=1&token=xyz";
        let r = redact_url(u);
        assert_eq!(r, "https://sub.example.com/link/***");
        assert!(!r.contains("SECRETTOKEN123"));
        assert!(!r.contains("xyz"));
    }

    #[test]
    fn test_redact_error_message_scrubs_urls_and_secrets() {
        let msg = "failed fetching https://example.com/s/secret123?k=v with password=abc and socks5h://sp_user:SuperSecretPass99@127.0.0.1:20000";
        let r = redact_error_message(msg);
        assert!(!r.contains("secret123"));
        assert!(!r.contains("password=abc"));
        assert!(!r.contains("SuperSecretPass99"));
        assert!(!r.contains("sp_user"));
        assert!(r.contains("https://example.com/s/***"));
        assert!(r.contains("socks5h://127.0.0.1:20000/***"));
    }

    #[test]
    fn test_redact_error_message_utf8_truncation_never_panics() {
        // 200 Chinese chars = 600 bytes; byte index 500 is mid-char (500 % 3 == 2)
        let msg = "中".repeat(200);
        let r = redact_error_message(&msg);
        assert!(r.ends_with("..."));
        assert!(r.len() <= 503);
    }
}

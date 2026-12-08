use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context, Result};
use base64::Engine;

/// Panel runtime configuration, read once from the environment.
#[derive(Clone, Debug)]
pub struct Config {
    /// Public panel origin, e.g. `https://panel.example.com`.
    pub app_url: String,
    pub database_url: String,
    pub redis_url: Option<String>,
    /// Raw 32 byte key used to encrypt node tokens at rest.
    pub app_key: [u8; 32],
    pub bind_addr: SocketAddr,
    pub frontend_dir: Option<PathBuf>,
    /// Status written by the privileged panel updater.
    pub update_status_path: PathBuf,
    /// Drop a request here to wake the systemd updater path unit.
    pub update_request_path: PathBuf,
    pub session_lifetime_hours: i64,
    pub trust_proxy: bool,
    pub bootstrap: Option<BootstrapAdmin>,
}

#[derive(Clone, Debug)]
pub struct BootstrapAdmin {
    pub email: String,
    pub username: String,
    pub password: String,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let app_url = required("APP_URL")?;
        let database_url = required("DATABASE_URL")?;

        let raw_key = std::env::var("APP_KEY").unwrap_or_default();
        let app_key = decode_key(&raw_key).context(
            "APP_KEY must be 32 bytes encoded as base64 (44 chars) or hex (64 chars); generate one with `openssl rand -base64 32`",
        )?;

        let bind_addr = std::env::var("BIND_ADDR")
            .unwrap_or_else(|_| "0.0.0.0:3000".into())
            .parse()
            .context("BIND_ADDR must be a valid socket address such as 0.0.0.0:3000")?;

        let frontend_dir = std::env::var("FRONTEND_DIR")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_dir());

        let update_status_path = std::env::var("BLOOMING_UPDATE_STATUS_PATH")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/var/lib/blooming/update-status.json"));
        let update_request_path = std::env::var("BLOOMING_UPDATE_REQUEST_PATH")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/var/lib/blooming/update.request"));

        let session_lifetime_hours = std::env::var("SESSION_LIFETIME_HOURS")
            .ok()
            .and_then(|value| value.parse().ok())
            .filter(|hours: &i64| *hours > 0)
            .unwrap_or(720);

        let trust_proxy = std::env::var("TRUST_PROXY")
            .map(|value| matches!(value.as_str(), "1" | "true" | "TRUE" | "yes"))
            .unwrap_or(false);

        let bootstrap = match (
            std::env::var("BOOTSTRAP_ADMIN_EMAIL").ok(),
            std::env::var("BOOTSTRAP_ADMIN_PASSWORD").ok(),
        ) {
            (Some(email), Some(password)) if !email.is_empty() && !password.is_empty() => {
                Some(BootstrapAdmin {
                    email,
                    username: std::env::var("BOOTSTRAP_ADMIN_USERNAME")
                        .unwrap_or_else(|_| "admin".into()),
                    password,
                })
            }
            _ => None,
        };

        Ok(Self {
            app_url: app_url.trim_end_matches('/').to_string(),
            database_url,
            redis_url: std::env::var("REDIS_URL").ok().filter(|v| !v.is_empty()),
            app_key,
            bind_addr,
            frontend_dir,
            update_status_path,
            update_request_path,
            session_lifetime_hours,
            trust_proxy,
            bootstrap,
        })
    }

    pub fn secure_cookies(&self) -> bool {
        self.app_url.starts_with("https://")
    }

    /// Host portion of `APP_URL`, used for same-origin checks.
    pub fn app_host(&self) -> String {
        self.app_url
            .split("://")
            .nth(1)
            .unwrap_or(&self.app_url)
            .split('/')
            .next()
            .unwrap_or_default()
            .to_string()
    }
}

fn required(key: &str) -> Result<String> {
    std::env::var(key).with_context(|| format!("{key} is required"))
}

fn decode_key(raw: &str) -> Result<[u8; 32]> {
    let raw = raw.trim();
    if raw.len() == 64 && raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        let bytes = hex::decode(raw)?;
        let mut key = [0u8; 32];
        key.copy_from_slice(&bytes);
        return Ok(key);
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(raw)?;
    anyhow::ensure!(bytes.len() == 32, "decoded key is not 32 bytes");
    let mut key = [0u8; 32];
    key.copy_from_slice(&bytes);
    Ok(key)
}

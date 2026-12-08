use std::sync::Arc;
use std::time::Duration;

use reqwest::Client;
use serde_json::{json, Value};

use crate::config::Config;

/// Fire-and-forget callback client. Retries with exponential backoff so a
/// panel restart never loses installation or backup results.
#[derive(Clone)]
pub struct PanelReporter {
    inner: Arc<Inner>,
}

struct Inner {
    http: Client,
    base: String,
    token: String,
}

impl PanelReporter {
    pub fn new(config: &Config) -> anyhow::Result<Self> {
        let http = Client::builder()
            .timeout(Duration::from_secs(10))
            .danger_accept_invalid_certs(!config.verify_panel_tls)
            .user_agent(format!("blooming-daemon/{}", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            inner: Arc::new(Inner {
                http,
                base: config.panel_url().to_string(),
                token: config.token.clone(),
            }),
        })
    }

    pub fn install(&self, uuid: &str, status: &str, log: &str, error: Option<&str>) {
        self.send(
            format!("/api/remote/servers/{uuid}/install"),
            json!({ "status": status, "log": log, "error": error }),
        );
    }

    pub fn backup(
        &self,
        uuid: &str,
        backup_uuid: &str,
        status: &str,
        bytes: u64,
        checksum: &str,
        error: Option<&str>,
    ) {
        self.send(
            format!("/api/remote/servers/{uuid}/backup"),
            json!({
                "backup_uuid": backup_uuid,
                "status": status,
                "bytes": bytes,
                "checksum": checksum,
                "error": error,
            }),
        );
    }

    fn send(&self, path: String, body: Value) {
        let inner = self.inner.clone();
        tokio::spawn(async move {
            let url = format!("{}{}", inner.base, path);
            let mut delay = Duration::from_secs(5);
            for attempt in 0..7 {
                let result = inner
                    .http
                    .post(&url)
                    .bearer_auth(&inner.token)
                    .json(&body)
                    .send()
                    .await;
                match result {
                    Ok(response) if response.status().is_success() => return,
                    Ok(response) => {
                        tracing::warn!(url = %url, status = %response.status(), "panel callback rejected");
                        if response.status().is_client_error() {
                            return;
                        }
                    }
                    Err(err) => {
                        tracing::debug!(url = %url, attempt, error = %err, "panel callback failed");
                    }
                }
                tokio::time::sleep(delay).await;
                delay = (delay * 2).min(Duration::from_secs(300));
            }
        });
    }

    /// Validate SFTP credentials against the panel. Returns the server UUID
    /// when the panel accepts the username/password pair.
    pub async fn authenticate_sftp(&self, username: &str, password: &str) -> Option<String> {
        #[derive(serde::Deserialize)]
        struct AuthResponse {
            server_uuid: String,
        }

        let url = format!("{}/api/remote/sftp/auth", self.inner.base);
        let response = self
            .inner
            .http
            .post(&url)
            .header("x-blooming-node", &self.inner.token)
            .basic_auth(username, Some(password))
            .json(&json!({ "username": username }))
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        response
            .json::<AuthResponse>()
            .await
            .ok()
            .map(|r| r.server_uuid)
    }
}

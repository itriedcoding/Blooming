use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use parking_lot::Mutex;
use sqlx::PgPool;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::cache::{Cache, RateLimiter};
use crate::config::Config;
use crate::crypto::Encryptor;
use crate::models::Node;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub cfg: Arc<Config>,
    pub cache: Cache,
    pub limiter: RateLimiter,
    pub encryptor: Arc<Encryptor>,
    pub http: reqwest::Client,
    /// Wakes the job worker immediately after an enqueue.
    pub job_notify: Arc<Notify>,
    pub started_at: Instant,
    /// Per-node HTTP clients keyed by (node id, verify_tls) so self-signed
    /// node certificates work without rebuilding a TLS stack per request.
    node_http: Arc<Mutex<HashMap<(Uuid, bool), reqwest::Client>>>,
}

impl AppState {
    pub fn new(db: PgPool, cfg: Arc<Config>, cache: Cache) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(30))
            .user_agent(format!("blooming-panel/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("unable to build HTTP client");

        Self {
            encryptor: Arc::new(Encryptor::new(&cfg.app_key)),
            limiter: RateLimiter::new(cache.clone()),
            cache,
            db,
            cfg,
            http,
            job_notify: Arc::new(Notify::new()),
            started_at: Instant::now(),
            node_http: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn http_for(&self, node: &Node) -> reqwest::Client {
        if let Some(client) = self.node_http.lock().get(&(node.id, node.verify_tls)) {
            return client.clone();
        }
        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(120))
            .danger_accept_invalid_certs(!node.verify_tls)
            .user_agent(format!("blooming-panel/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_else(|_| self.http.clone());
        self.node_http
            .lock()
            .insert((node.id, node.verify_tls), client.clone());
        client
    }
}

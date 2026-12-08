use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::console::ConsoleHub;

pub const MIB: i64 = 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Limits {
    #[serde(default = "default_memory")]
    pub memory_mb: i64,
    #[serde(default)]
    pub swap_mb: i64,
    #[serde(default = "default_disk")]
    pub disk_mb: i64,
    /// Percent of a single CPU core. 100 = one core, 200 = two cores, 0 = unlimited.
    #[serde(default = "default_cpu")]
    pub cpu_percent: i64,
    #[serde(default = "default_io")]
    pub io_weight: i64,
    #[serde(default = "default_pids")]
    pub pids_limit: i64,
    #[serde(default)]
    pub oom_disabled: bool,
    #[serde(default)]
    pub cpu_pinning: Option<String>,
}

fn default_memory() -> i64 {
    512
}
fn default_disk() -> i64 {
    2048
}
fn default_cpu() -> i64 {
    100
}
fn default_io() -> i64 {
    500
}
fn default_pids() -> i64 {
    256
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory_mb: default_memory(),
            swap_mb: 0,
            disk_mb: default_disk(),
            cpu_percent: default_cpu(),
            io_weight: default_io(),
            pids_limit: default_pids(),
            oom_disabled: false,
            cpu_pinning: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AllocationSpec {
    #[serde(default = "default_ip")]
    pub ip: String,
    pub port: u16,
}

fn default_ip() -> String {
    "0.0.0.0".into()
}

/// The egg subset the daemon needs at runtime.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct EggRuntime {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub startup: String,
    #[serde(default)]
    pub config: serde_json::Value,
    #[serde(default)]
    pub scripts: serde_json::Value,
    #[serde(default)]
    pub file_denylist: Vec<String>,
    #[serde(default)]
    pub features: Vec<String>,
}

/// Complete desired state for one server. Must match the panel contract.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ServerConfig {
    pub uuid: String,
    pub uuid_short: String,
    pub name: String,
    #[serde(default)]
    pub suspended: bool,
    pub image: String,
    pub startup: String,
    #[serde(default)]
    pub environment: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub limits: Limits,
    #[serde(default)]
    pub allocations: Vec<AllocationSpec>,
    #[serde(default = "default_backup_limit")]
    pub backup_limit: i64,
    #[serde(default)]
    pub egg: EggRuntime,
}

fn default_backup_limit() -> i64 {
    3
}

impl ServerConfig {
    pub fn container_name(&self) -> String {
        format!("blooming-{}", self.uuid_short)
    }

    pub fn primary_port(&self) -> u16 {
        self.allocations.first().map(|a| a.port).unwrap_or(25565)
    }

    pub fn primary_ip(&self) -> String {
        self.allocations
            .first()
            .map(|a| a.ip.clone())
            .unwrap_or_else(|| "0.0.0.0".into())
    }

    /// Environment passed to install and runtime containers.
    pub fn container_env(&self) -> Vec<String> {
        let mut env = self.environment.clone();
        env.entry("SERVER_MEMORY".into())
            .or_insert_with(|| self.limits.memory_mb.to_string());
        env.entry("SERVER_PORT".into())
            .or_insert_with(|| self.primary_port().to_string());
        env.entry("SERVER_IP".into())
            .or_insert_with(|| "0.0.0.0".into());
        env.entry("SERVER_UUID".into())
            .or_insert_with(|| self.uuid.clone());
        env.entry("TZ".into()).or_insert_with(|| "UTC".into());
        env.into_iter().map(|(k, v)| format!("{k}={v}")).collect()
    }

    pub fn startup_done_markers(&self) -> Vec<String> {
        let Some(startup) = self.egg.config.get("startup") else {
            return Vec::new();
        };
        match startup.get("done") {
            Some(serde_json::Value::String(s)) => vec![s.clone()],
            Some(serde_json::Value::Array(items)) => items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn stop_command(&self) -> Option<String> {
        self.egg
            .config
            .get("stop")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
    }

    pub fn stop_timeout(&self) -> u64 {
        self.egg
            .config
            .get("stop_timeout")
            .and_then(|v| v.as_u64())
            .unwrap_or(30)
            .clamp(5, 300)
    }
}

/// Per-server in-memory state. Reconstructed from the panel and from
/// `{data_dir}/servers/{uuid}/.blooming/config.json` on boot.
pub struct ServerEntry {
    pub config: std::sync::RwLock<ServerConfig>,
    pub starting: AtomicBool,
    pub installing: AtomicBool,
    pub install_status: Mutex<String>,
    pub console: ConsoleHub,
    disk_cache: Mutex<Option<(Instant, u64)>>,
}

impl ServerEntry {
    pub fn new(config: ServerConfig) -> Self {
        Self {
            config: std::sync::RwLock::new(config),
            starting: AtomicBool::new(false),
            installing: AtomicBool::new(false),
            install_status: Mutex::new("pending".to_string()),
            console: ConsoleHub::new(),
            disk_cache: Mutex::new(None),
        }
    }

    pub fn config(&self) -> ServerConfig {
        self.config.read().expect("server config lock").clone()
    }

    pub fn set_config(&self, config: ServerConfig) {
        *self.config.write().expect("server config lock") = config;
    }

    /// Disk usage of the volume, cached for 60 seconds to avoid repeated walks.
    pub fn disk_usage(&self, dir: &std::path::Path) -> u64 {
        let mut cache = self.disk_cache.lock().expect("disk cache lock");
        if let Some((at, bytes)) = *cache {
            if at.elapsed() < std::time::Duration::from_secs(60) {
                return bytes;
            }
        }
        let bytes = crate::files::dir_size(dir);
        *cache = Some((Instant::now(), bytes));
        bytes
    }

    pub fn invalidate_disk(&self) {
        *self.disk_cache.lock().expect("disk cache lock") = None;
    }

    pub fn set_install_status(&self, status: &str) {
        *self.install_status.lock().expect("install status lock") = status.to_string();
    }

    pub fn get_install_status(&self) -> String {
        self.install_status
            .lock()
            .expect("install status lock")
            .clone()
    }
}

/// All known servers, keyed by UUID.
pub struct ServerStore {
    servers: std::sync::RwLock<HashMap<String, Arc<ServerEntry>>>,
    root: std::path::PathBuf,
}

impl ServerStore {
    /// Load configurations persisted by an earlier run. Missing or corrupt
    /// entries are skipped and re-sent by the panel on sync.
    pub fn load(root: std::path::PathBuf) -> Self {
        let mut map = HashMap::new();
        if let Ok(entries) = std::fs::read_dir(&root) {
            for entry in entries.flatten() {
                let path = entry.path().join(".blooming/config.json");
                let Ok(raw) = std::fs::read(&path) else {
                    continue;
                };
                match serde_json::from_slice::<ServerConfig>(&raw) {
                    Ok(cfg) => {
                        map.insert(cfg.uuid.clone(), Arc::new(ServerEntry::new(cfg)));
                    }
                    Err(err) => {
                        tracing::warn!(path = %path.display(), error = %err, "skipping unreadable server config");
                    }
                }
            }
        }
        tracing::info!(count = map.len(), "loaded persisted server configurations");
        Self {
            servers: std::sync::RwLock::new(map),
            root,
        }
    }

    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    pub fn get(&self, uuid: &str) -> Option<Arc<ServerEntry>> {
        self.servers
            .read()
            .expect("server store lock")
            .get(uuid)
            .cloned()
    }

    pub fn list(&self) -> Vec<Arc<ServerEntry>> {
        self.servers
            .read()
            .expect("server store lock")
            .values()
            .cloned()
            .collect()
    }

    pub fn len(&self) -> usize {
        self.servers.read().expect("server store lock").len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Insert or update a server, persisting the configuration to disk.
    /// Returns the entry and whether it was newly created.
    pub fn upsert(&self, config: ServerConfig) -> (Arc<ServerEntry>, bool) {
        let dir = self.root.join(&config.uuid);
        if let Err(err) = std::fs::create_dir_all(dir.join(".blooming")) {
            tracing::error!(uuid = %config.uuid, error = %err, "unable to create server directory");
        }
        let persisted = serde_json::to_vec_pretty(&config).unwrap_or_default();
        let path = dir.join(".blooming/config.json");
        if let Err(err) = std::fs::write(&path, persisted) {
            tracing::error!(path = %path.display(), error = %err, "unable to persist server config");
        }
        crate::files::set_private_dir(&dir);

        let mut guard = self.servers.write().expect("server store lock");
        if let Some(entry) = guard.get(&config.uuid) {
            entry.set_config(config);
            (entry.clone(), false)
        } else {
            let entry = Arc::new(ServerEntry::new(config));
            guard.insert(entry.config().uuid.clone(), entry.clone());
            (entry, true)
        }
    }

    pub fn remove(&self, uuid: &str) -> Option<Arc<ServerEntry>> {
        self.servers
            .write()
            .expect("server store lock")
            .remove(uuid)
    }
}

/// Shared application state.
#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub docker: Arc<bollard::Docker>,
    pub store: Arc<ServerStore>,
    pub panel: crate::panel::PanelReporter,
    pub started: Instant,
}

impl AppState {
    pub fn server_dir(&self, uuid: &str) -> std::path::PathBuf {
        self.config.server_dir(uuid)
    }

    pub fn entry(&self, uuid: &str) -> Result<Arc<ServerEntry>, crate::error::ApiError> {
        self.store
            .get(uuid)
            .ok_or_else(|| crate::error::ApiError::not_found("server not found"))
    }

    pub fn subscriber_count(&self) -> usize {
        self.store
            .list()
            .iter()
            .map(|s| s.console.subscribers())
            .sum()
    }
}

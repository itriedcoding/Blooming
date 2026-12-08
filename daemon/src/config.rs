use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;

/// Daemon configuration, loaded from `/etc/blooming/config.toml` unless
/// `BLOOMING_CONFIG` points elsewhere.
#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    /// Panel-generated node identifier.
    pub uuid: String,
    /// Panel-generated node token (`blm_...`).
    pub token: String,
    /// Panel base URL, used for callbacks and SFTP authentication.
    pub panel_url: String,

    #[serde(default = "default_bind")]
    pub bind: String,
    #[serde(default = "default_data_dir")]
    pub data_dir: PathBuf,
    #[serde(default = "default_docker_socket")]
    pub docker_socket: String,
    #[serde(default = "default_cert")]
    pub tls_cert: PathBuf,
    #[serde(default = "default_key")]
    pub tls_key: PathBuf,

    #[serde(default = "default_true")]
    pub sftp_enabled: bool,
    #[serde(default = "default_sftp_bind")]
    pub sftp_bind: String,

    #[serde(default)]
    pub backup_dir: Option<PathBuf>,

    /// Seconds a graceful stop command may take before SIGTERM.
    #[serde(default = "default_stop_timeout")]
    pub stop_timeout: u64,
    /// Verify the panel certificate when sending callbacks.
    #[serde(default = "default_true")]
    pub verify_panel_tls: bool,
    /// Maximum number of servers the daemon will accept from the panel.
    #[serde(default = "default_max_servers")]
    pub max_servers: usize,
}

fn default_bind() -> String {
    "0.0.0.0:8443".into()
}
fn default_data_dir() -> PathBuf {
    PathBuf::from("/var/lib/blooming")
}
fn default_docker_socket() -> String {
    "/var/run/docker.sock".into()
}
fn default_cert() -> PathBuf {
    PathBuf::from("/etc/blooming/tls/cert.pem")
}
fn default_key() -> PathBuf {
    PathBuf::from("/etc/blooming/tls/key.pem")
}
fn default_sftp_bind() -> String {
    "0.0.0.0:2022".into()
}
fn default_stop_timeout() -> u64 {
    30
}
fn default_max_servers() -> usize {
    4096
}
fn default_true() -> bool {
    true
}

impl Config {
    pub fn load() -> Result<Self> {
        let path =
            std::env::var("BLOOMING_CONFIG").unwrap_or_else(|_| "/etc/blooming/config.toml".into());
        Self::load_from(Path::new(&path))
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path).with_context(|| {
            format!("unable to read daemon configuration at {}", path.display())
        })?;
        let cfg: Config =
            toml::from_str(&raw).with_context(|| format!("invalid TOML in {}", path.display()))?;
        cfg.validate()?;
        Ok(cfg)
    }

    fn validate(&self) -> Result<()> {
        if self.token.len() < 24 || !self.token.starts_with("blm_") {
            anyhow::bail!("token must be a panel generated node token (blm_...)");
        }
        if self.uuid.trim().is_empty() {
            anyhow::bail!("uuid is required");
        }
        if self.panel_url.trim().is_empty() {
            anyhow::bail!("panel_url is required");
        }
        if self.max_servers == 0 {
            anyhow::bail!("max_servers must be greater than zero");
        }
        Ok(())
    }

    pub fn servers_root(&self) -> PathBuf {
        self.data_dir.join("servers")
    }

    pub fn server_dir(&self, uuid: &str) -> PathBuf {
        self.servers_root().join(uuid)
    }

    pub fn backups_root(&self) -> PathBuf {
        self.backup_dir
            .clone()
            .unwrap_or_else(|| self.data_dir.join("backups"))
    }

    pub fn sftp_host_key_path(&self) -> PathBuf {
        self.data_dir.join("sftp_host_ed25519")
    }

    pub fn panel_url(&self) -> &str {
        self.panel_url.trim_end_matches('/')
    }

    /// Create every directory the daemon writes to, with restrictive permissions.
    pub fn ensure_directories(&self) -> Result<()> {
        for dir in [
            self.data_dir.clone(),
            self.servers_root(),
            self.backups_root(),
            self.tls_cert
                .parent()
                .unwrap_or(&self.data_dir)
                .to_path_buf(),
        ] {
            std::fs::create_dir_all(&dir)
                .with_context(|| format!("unable to create {}", dir.display()))?;
        }
        set_dir_mode(&self.data_dir);
        set_dir_mode(&self.servers_root());
        set_dir_mode(&self.backups_root());
        Ok(())
    }
}

fn set_dir_mode(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path) {
            let mut perms = meta.permissions();
            perms.set_mode(0o750);
            let _ = std::fs::set_permissions(path, perms);
        }
    }
}

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct User {
    pub id: Uuid,
    pub uuid: Uuid,
    pub username: String,
    pub email: String,
    pub name_first: String,
    pub name_last: String,
    #[serde(skip_serializing)]
    pub password_hash: String,
    pub is_admin: bool,
    pub root_admin: bool,
    pub suspended: bool,
    pub server_limit: i32,
    pub memory_limit_mb: Option<i32>,
    pub disk_limit_mb: Option<i32>,
    pub cpu_limit: Option<i32>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl User {
    pub fn name(&self) -> String {
        let full = format!("{} {}", self.name_first, self.name_last)
            .trim()
            .to_string();
        if full.is_empty() {
            self.username.clone()
        } else {
            full
        }
    }
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Session {
    pub id: Uuid,
    pub user_id: Uuid,
    #[serde(skip_serializing)]
    pub token_hash: String,
    pub ip: String,
    pub user_agent: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct ApiKey {
    pub id: Uuid,
    pub user_id: Uuid,
    pub name: String,
    pub key_type: String,
    pub identifier: String,
    #[serde(skip_serializing)]
    pub token_hash: String,
    pub permissions: Value,
    #[serde(default)]
    pub allowed_ips: Vec<String>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Node {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub location: String,
    pub fqdn: String,
    pub scheme: String,
    pub port: i32,
    #[serde(skip_serializing)]
    pub daemon_token_enc: String,
    #[serde(skip_serializing)]
    pub daemon_token_hash: String,
    pub fingerprint: Option<String>,
    pub verify_tls: bool,
    pub memory_mb: i64,
    pub disk_mb: i64,
    pub cpu_cores: i32,
    pub maintenance: bool,
    pub daemon_version: Option<String>,
    pub last_seen_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Node {
    pub fn base_url(&self) -> String {
        format!("{}://{}:{}", self.scheme, self.fqdn, self.port)
    }

    pub fn api_url(&self, path: &str) -> String {
        format!("{}/api{}", self.base_url(), path)
    }

    pub fn ws_url(&self, path: &str) -> String {
        let scheme = if self.scheme == "https" { "wss" } else { "ws" };
        format!("{}://{}:{}/api{}", scheme, self.fqdn, self.port, path)
    }
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Allocation {
    pub id: Uuid,
    pub node_id: Uuid,
    pub ip: String,
    pub port: i32,
    pub alias: Option<String>,
    pub server_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Egg {
    pub id: Uuid,
    pub uuid: Uuid,
    pub name: String,
    pub description: String,
    pub author: String,
    pub category_id: Option<Uuid>,
    pub collection_id: Option<Uuid>,
    pub features: Value,
    pub docker_images: Value,
    pub file_denylist: Value,
    pub startup: String,
    pub config: Value,
    pub scripts: Value,
    pub variables: Value,
    pub meta: Value,
    pub raw: Value,
    #[serde(skip_serializing)]
    pub content_hash: String,
    pub source: String,
    pub source_url: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct EggCategory {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct EggCollection {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub source_url: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Server {
    pub id: Uuid,
    pub uuid: Uuid,
    pub uuid_short: String,
    pub name: String,
    pub description: String,
    pub owner_id: Uuid,
    pub node_id: Uuid,
    pub egg_id: Uuid,
    pub allocation_id: Uuid,
    pub memory_mb: i32,
    pub swap_mb: i32,
    pub disk_mb: i32,
    pub io_weight: i32,
    pub cpu_percent: i32,
    pub cpu_pinning: Option<String>,
    pub pids_limit: i32,
    pub oom_disabled: bool,
    pub image: String,
    pub startup: String,
    pub environment: Value,
    pub status: String,
    pub suspended: bool,
    pub install_status: String,
    pub install_log: String,
    pub container_id: Option<String>,
    pub backup_limit: i32,
    pub transfer_status: Option<String>,
    pub last_started_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct ServerVariable {
    pub id: Uuid,
    pub server_id: Uuid,
    pub env_variable: String,
    pub name: String,
    pub description: String,
    pub value: String,
    pub default_value: String,
    pub user_viewable: bool,
    pub user_editable: bool,
    pub rules: String,
    pub sort: i32,
}

/// Joined row used by dashboards and server lists. One query instead of N+1.
#[derive(Debug, Clone, Serialize, FromRow)]
pub struct ServerSummary {
    pub id: Uuid,
    pub uuid: Uuid,
    pub uuid_short: String,
    pub name: String,
    pub description: String,
    pub status: String,
    pub suspended: bool,
    pub install_status: String,
    pub owner_id: Uuid,
    pub owner_username: String,
    pub owner_email: String,
    pub node_id: Uuid,
    pub node_name: String,
    pub node_location: String,
    pub node_maintenance: bool,
    pub node_fqdn: String,
    pub egg_id: Uuid,
    pub egg_name: String,
    pub allocation_id: Uuid,
    pub allocation_ip: String,
    pub allocation_port: i32,
    pub allocation_alias: Option<String>,
    pub memory_mb: i32,
    pub swap_mb: i32,
    pub disk_mb: i32,
    pub cpu_percent: i32,
    pub io_weight: i32,
    pub pids_limit: i32,
    pub backup_limit: i32,
    pub created_at: DateTime<Utc>,
    pub last_started_at: Option<DateTime<Utc>>,
}

pub const SERVER_SUMMARY_COLUMNS: &str = "
    s.id, s.uuid, s.uuid_short, s.name, s.description, s.status, s.suspended,
    s.install_status, s.owner_id, u.username as owner_username, u.email as owner_email,
    s.node_id, n.name as node_name, n.location as node_location,
    n.maintenance as node_maintenance, n.fqdn as node_fqdn,
    s.egg_id, e.name as egg_name,
    s.allocation_id, a.ip as allocation_ip, a.port as allocation_port,
    a.alias as allocation_alias,
    s.memory_mb, s.swap_mb, s.disk_mb, s.cpu_percent, s.io_weight, s.pids_limit,
    s.backup_limit, s.created_at, s.last_started_at
";

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Backup {
    pub id: Uuid,
    pub uuid: Uuid,
    pub server_id: Uuid,
    pub name: String,
    pub bytes: i64,
    pub checksum: String,
    pub status: String,
    pub error: String,
    pub created_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Schedule {
    pub id: Uuid,
    pub server_id: Uuid,
    pub name: String,
    pub cron_minute: String,
    pub cron_hour: String,
    pub cron_day: String,
    pub cron_month: String,
    pub cron_weekday: String,
    pub active: bool,
    pub only_online: bool,
    pub next_run_at: Option<DateTime<Utc>>,
    pub last_run_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct ScheduleTask {
    pub id: Uuid,
    pub schedule_id: Uuid,
    pub action: String,
    pub payload: String,
    pub time_offset: i32,
    pub sequence: i32,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Activity {
    pub id: i64,
    pub server_id: Uuid,
    pub user_id: Option<Uuid>,
    pub event: String,
    pub metadata: Value,
    pub ip: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct AuditLog {
    pub id: i64,
    pub actor_id: Option<Uuid>,
    pub actor_name: String,
    pub event: String,
    pub target_type: String,
    pub target_id: String,
    pub metadata: Value,
    pub ip: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Setting {
    pub key: String,
    pub value: Value,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
pub struct Job {
    pub id: i64,
    pub kind: String,
    pub payload: Value,
    pub attempts: i32,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct NodeUsage {
    pub node_id: Uuid,
    pub servers: i64,
    pub used_memory_mb: i64,
    pub used_disk_mb: i64,
    pub allocations_total: i64,
    pub allocations_used: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ServerPermissions(pub Vec<String>);

impl ServerPermissions {
    pub fn all() -> Self {
        Self(
            [
                "control.console",
                "control.start",
                "control.stop",
                "control.restart",
                "control.kill",
                "file.create",
                "file.read",
                "file.update",
                "file.delete",
                "file.archive",
                "file.sftp",
                "backup.create",
                "backup.read",
                "backup.delete",
                "backup.restore",
                "backup.download",
                "allocation.read",
                "allocation.create",
                "allocation.delete",
                "startup.read",
                "startup.update",
                "schedule.create",
                "schedule.read",
                "schedule.update",
                "schedule.delete",
                "settings.rename",
                "database.read",
                "database.create",
                "database.delete",
                "alert.read",
                "alert.update",
                "webhook.read",
                "webhook.update",
                "snippet.read",
                "snippet.update",
                "preset.read",
                "preset.update",
                "backup.policy",
                "insight.read",
                "activity.read",
                "user.read",
                "user.create",
                "user.update",
                "user.delete",
            ]
            .iter()
            .map(|value| value.to_string())
            .collect(),
        )
    }
}

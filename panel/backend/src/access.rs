use serde_json::json;
use uuid::Uuid;

use crate::error::{ApiError, ApiResult};
use crate::models::{Server, ServerPermissions, User};
use crate::state::AppState;

/// Resolved access to one server, including the effective permission set.
#[derive(Debug, Clone)]
pub struct ServerAccess {
    pub server: Server,
    pub permissions: Vec<String>,
    pub is_owner: bool,
    pub is_admin: bool,
}

impl ServerAccess {
    pub fn allowed(&self, permission: &str) -> bool {
        self.is_owner || self.is_admin || self.permissions.iter().any(|value| value == permission)
    }

    pub fn require(&self, permission: &str) -> ApiResult<()> {
        if self.allowed(permission) {
            Ok(())
        } else {
            Err(ApiError::forbidden(format!(
                "missing permission {permission}"
            )))
        }
    }

    pub fn permissions_json(&self) -> serde_json::Value {
        if self.is_owner || self.is_admin {
            json!(ServerPermissions::all().0)
        } else {
            json!(self.permissions)
        }
    }
}

pub async fn load_server(state: &AppState, uuid: &str) -> ApiResult<Server> {
    let uuid = Uuid::parse_str(uuid).map_err(|_| ApiError::not_found("server not found"))?;
    sqlx::query_as::<_, Server>(
        "select id, uuid, uuid_short, name, description, owner_id, node_id, egg_id,
                allocation_id, memory_mb, swap_mb, disk_mb, io_weight, cpu_percent,
                cpu_pinning, pids_limit, oom_disabled, image, startup, environment,
                status, suspended, install_status, install_log, container_id,
                backup_limit, transfer_status, last_started_at, created_at, updated_at
         from servers where uuid = $1",
    )
    .bind(uuid)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("server not found"))
}

/// Loads a server and checks the caller may see it. A non-owner without a
/// subuser record receives 404 so server existence is not leaked.
pub async fn require_server(
    state: &AppState,
    user: &User,
    uuid: &str,
    permission: Option<&str>,
) -> ApiResult<ServerAccess> {
    let server = load_server(state, uuid).await?;

    let is_admin = user.is_admin || user.root_admin;
    let is_owner = server.owner_id == user.id;

    let permissions = if is_admin || is_owner {
        ServerPermissions::all().0
    } else {
        let row = sqlx::query_as::<_, (Vec<String>,)>(
            "select permissions from server_subusers where server_id = $1 and user_id = $2",
        )
        .bind(server.id)
        .bind(user.id)
        .fetch_optional(&state.db)
        .await?;
        match row {
            Some((permissions,)) => permissions,
            None => return Err(ApiError::not_found("server not found")),
        }
    };

    let access = ServerAccess {
        server,
        permissions,
        is_owner,
        is_admin,
    };

    if let Some(permission) = permission {
        access.require(permission)?;
    }
    Ok(access)
}

/// SQL fragment granting access to owned, subuser and (for admins) all servers.
pub const SERVER_ACCESS_FILTER: &str = "(s.owner_id = $1 or $2 or exists (select 1 from server_subusers su where su.server_id = s.id and su.user_id = $1))";

use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::auth::{authenticate_node, verify_password, NodeAuth};
use crate::daemon;
use crate::error::{ApiError, ApiResult};
use crate::helpers;
use crate::models::{Backup, Node, Server, User};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/remote/servers", get(servers))
        .route("/remote/servers/{uuid}/install", post(install_status))
        .route("/remote/servers/{uuid}/backup", post(backup_status))
        .route("/remote/servers/{uuid}/status", post(status))
        .route("/remote/servers/{uuid}/activity", post(activity))
        .route("/remote/sftp/auth", post(sftp_auth))
}

async fn touch_node(state: &AppState, node: &Node) {
    let _ = sqlx::query("update nodes set last_seen_at = now() where id = $1")
        .bind(node.id)
        .execute(&state.db)
        .await;
}

async fn server_for(state: &AppState, node: &Node, uuid: &str) -> ApiResult<Server> {
    let uuid = Uuid::parse_str(uuid).map_err(|_| ApiError::not_found("server not found"))?;
    sqlx::query_as::<_, Server>(
        "select id, uuid, uuid_short, name, description, owner_id, node_id, egg_id,
                allocation_id, memory_mb, swap_mb, disk_mb, io_weight, cpu_percent,
                cpu_pinning, pids_limit, oom_disabled, image, startup, environment,
                status, suspended, install_status, install_log, container_id, backup_limit,
                transfer_status, last_started_at, created_at, updated_at
         from servers where uuid = $1 and node_id = $2",
    )
    .bind(uuid)
    .bind(node.id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("server not found on this node"))
}

/// Full desired state for every server on the node. The daemon can use this to
/// recover after losing its local state.
async fn servers(
    NodeAuth(node): NodeAuth,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    let rows = sqlx::query_as::<_, Server>(
        "select id, uuid, uuid_short, name, description, owner_id, node_id, egg_id,
                allocation_id, memory_mb, swap_mb, disk_mb, io_weight, cpu_percent,
                cpu_pinning, pids_limit, oom_disabled, image, startup, environment,
                status, suspended, install_status, install_log, container_id, backup_limit,
                transfer_status, last_started_at, created_at, updated_at
         from servers where node_id = $1",
    )
    .bind(node.id)
    .fetch_all(&state.db)
    .await?;
    let mut configs = Vec::with_capacity(rows.len());
    for server in &rows {
        if let Ok(config) = daemon::server_config(&state, server).await {
            configs.push(config);
        }
    }
    Ok(Json(helpers::ok(configs)))
}

#[derive(Deserialize)]
pub struct InstallCallback {
    pub status: String,
    #[serde(default)]
    pub log: String,
    #[serde(default)]
    pub error: Option<String>,
}

async fn install_status(
    NodeAuth(node): NodeAuth,
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Json(payload): Json<InstallCallback>,
) -> ApiResult<StatusCode> {
    let server = server_for(&state, &node, &uuid).await?;
    let status = payload.status.to_lowercase();
    let log: String = payload.log.chars().take(131_072).collect();

    let (install_status, server_status, message) = match status.as_str() {
        "success" | "completed" => ("success", "offline", None),
        "failed" | "error" => (
            "failed",
            "offline",
            Some(
                payload
                    .error
                    .unwrap_or_else(|| "installation failed".into()),
            ),
        ),
        "installing" | "running" => ("installing", "installing", None),
        other => {
            return Err(ApiError::validation(format!(
                "unknown install status {other}"
            )))
        }
    };

    let combined = match message {
        Some(message) => format!("{log}\n[blooming] {message}"),
        None => log,
    };

    sqlx::query(
        "update servers set install_status = $1, status = $2,
                install_log = left($3, 131072), container_id = null, updated_at = now()
         where id = $4",
    )
    .bind(install_status)
    .bind(server_status)
    .bind(&combined)
    .bind(server.id)
    .execute(&state.db)
    .await?;

    touch_node(&state, &node).await;
    helpers::activity(
        &state.db,
        server.id,
        None,
        "server:install_status",
        json!({ "status": install_status }),
        "",
    )
    .await;
    tracing::info!(server = %server.uuid, install_status, "install callback");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct BackupCallback {
    pub backup_uuid: Uuid,
    pub status: String,
    #[serde(default)]
    pub bytes: i64,
    #[serde(default)]
    pub checksum: String,
    #[serde(default)]
    pub error: Option<String>,
}

async fn backup_status(
    NodeAuth(node): NodeAuth,
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Json(payload): Json<BackupCallback>,
) -> ApiResult<StatusCode> {
    let server = server_for(&state, &node, &uuid).await?;
    let backup = sqlx::query_as::<_, Backup>(
        "select id, uuid, server_id, name, bytes, checksum, status, error, created_at, completed_at
         from backups where uuid = $1 and server_id = $2",
    )
    .bind(payload.backup_uuid)
    .bind(server.id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("backup not found"))?;

    let status = match payload.status.to_lowercase().as_str() {
        "completed" | "success" => "completed",
        "running" | "started" => "running",
        "failed" | "error" => "failed",
        "restoring" => "restoring",
        other => {
            return Err(ApiError::validation(format!(
                "unknown backup status {other}"
            )))
        }
    };
    sqlx::query(
        "update backups set status = $1, bytes = $2, checksum = $3, error = $4,
                completed_at = case when $1 = 'completed' then now() else completed_at end
         where id = $5",
    )
    .bind(status)
    .bind(payload.bytes)
    .bind(&payload.checksum)
    .bind(payload.error.unwrap_or_default())
    .bind(backup.id)
    .execute(&state.db)
    .await?;

    touch_node(&state, &node).await;
    if status == "completed" {
        helpers::activity(
            &state.db,
            server.id,
            None,
            "backup:completed",
            json!({ "backup": backup.uuid, "bytes": payload.bytes }),
            "",
        )
        .await;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct StatusCallback {
    pub state: String,
    #[serde(default)]
    pub container_id: Option<String>,
}

async fn status(
    NodeAuth(node): NodeAuth,
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Json(payload): Json<StatusCallback>,
) -> ApiResult<StatusCode> {
    let server = server_for(&state, &node, &uuid).await?;
    if server.suspended || server.install_status != "success" {
        return Ok(StatusCode::NO_CONTENT);
    }
    let mapped = match payload.state.as_str() {
        "running" => "running",
        "starting" => "starting",
        "stopping" => "stopping",
        "offline" | "stopped" | "exited" => "offline",
        other => return Err(ApiError::validation(format!("unknown state {other}"))),
    };
    sqlx::query(
        "update servers set status = $1, container_id = coalesce($2, container_id), updated_at = now()
         where id = $3",
    )
    .bind(mapped)
    .bind(payload.container_id)
    .bind(server.id)
    .execute(&state.db)
    .await?;
    touch_node(&state, &node).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct ActivityCallback {
    pub event: String,
    #[serde(default)]
    pub metadata: Value,
}

async fn activity(
    NodeAuth(node): NodeAuth,
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Json(payload): Json<ActivityCallback>,
) -> ApiResult<StatusCode> {
    let server = server_for(&state, &node, &uuid).await?;
    let event = payload.event.chars().take(100).collect::<String>();
    helpers::activity(
        &state.db,
        server.id,
        None,
        &event,
        payload.metadata,
        &node.name,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

fn basic_credentials(headers: &HeaderMap) -> Option<(String, String)> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let encoded = value.strip_prefix("Basic ")?;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    let decoded = String::from_utf8(decoded).ok()?;
    let (username, password) = decoded.split_once(':')?;
    Some((username.to_string(), password.to_string()))
}

fn node_token(headers: &HeaderMap) -> Option<String> {
    if let Some(value) = headers.get("x-blooming-node").and_then(|v| v.to_str().ok()) {
        if !value.trim().is_empty() {
            return Some(value.trim().to_string());
        }
    }
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    value
        .strip_prefix("Bearer ")
        .map(|token| token.trim().to_string())
        .filter(|token| !token.is_empty())
}

async fn sftp_auth(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> ApiResult<Json<Value>> {
    let token = node_token(&headers).ok_or_else(|| ApiError::unauthorized("missing node token"))?;
    let node = authenticate_node(&state, &token).await?;

    let (username, password) = basic_credentials(&headers)
        .or_else(|| {
            let username = payload.get("username")?.as_str()?.to_string();
            let password = payload.get("password")?.as_str()?.to_string();
            Some((username, password))
        })
        .ok_or_else(|| ApiError::unauthorized("missing SFTP credentials"))?;

    let username = username.trim().to_lowercase();
    state
        .limiter
        .check(
            "sftp",
            &format!("{}:{}", node.id, username),
            20,
            std::time::Duration::from_secs(60),
        )
        .await?;

    if username.len() != 8
        || !username.chars().all(|c| c.is_ascii_hexdigit())
        || password.is_empty()
        || password.len() > 512
    {
        return Err(ApiError::unauthorized("invalid SFTP credentials"));
    }

    let server = sqlx::query_as::<_, Server>(
        "select id, uuid, uuid_short, name, description, owner_id, node_id, egg_id,
                allocation_id, memory_mb, swap_mb, disk_mb, io_weight, cpu_percent,
                cpu_pinning, pids_limit, oom_disabled, image, startup, environment,
                status, suspended, install_status, install_log, container_id, backup_limit,
                transfer_status, last_started_at, created_at, updated_at
         from servers where uuid_short = $1 and node_id = $2",
    )
    .bind(&username)
    .bind(node.id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::unauthorized("invalid SFTP credentials"))?;

    if server.suspended {
        return Err(ApiError::forbidden("this server is suspended"));
    }

    let owner = sqlx::query_as::<_, User>(
        "select id, uuid, username, email, name_first, name_last, password_hash, is_admin,
                root_admin, suspended, server_limit, memory_limit_mb, disk_limit_mb, cpu_limit,
                created_at, updated_at
         from users where id = $1",
    )
    .bind(server.owner_id)
    .fetch_one(&state.db)
    .await?;

    // The SFTP username is the panel username (or email) of the owner or a
    // subuser with file.sftp. Unknown names fail the same way as bad passwords.
    let authed = if username.eq_ignore_ascii_case(&owner.username)
        || username.eq_ignore_ascii_case(&owner.email)
    {
        owner
    } else {
        let subusers = sqlx::query_as::<_, (Uuid, Vec<String>)>(
            "select su.user_id, su.permissions
             from server_subusers su
             where su.server_id = $1",
        )
        .bind(server.id)
        .fetch_all(&state.db)
        .await?;
        let mut matched = None;
        for (candidate_id, permissions) in subusers {
            let candidate = sqlx::query_as::<_, User>(
                "select id, uuid, username, email, name_first, name_last, password_hash,
                        is_admin, root_admin, suspended, server_limit, memory_limit_mb,
                        disk_limit_mb, cpu_limit, created_at, updated_at
                 from users where id = $1",
            )
            .bind(candidate_id)
            .fetch_optional(&state.db)
            .await?;
            if let Some(candidate) = candidate {
                if candidate.username.eq_ignore_ascii_case(&username)
                    || candidate.email.eq_ignore_ascii_case(&username)
                {
                    matched = Some((candidate, permissions));
                    break;
                }
            }
        }
        let Some((candidate, permissions)) = matched else {
            return Err(ApiError::unauthorized("invalid SFTP credentials"));
        };
        if !permissions
            .iter()
            .any(|permission| permission == "file.sftp")
        {
            return Err(ApiError::forbidden("no SFTP permission for this server"));
        }
        candidate
    };

    if authed.suspended {
        return Err(ApiError::forbidden("this account is suspended"));
    }
    if !verify_password(authed.password_hash.clone(), password.clone()).await {
        return Err(ApiError::unauthorized("invalid SFTP credentials"));
    }

    touch_node(&state, &node).await;
    helpers::audit(
        &state.db,
        Some(&authed),
        "sftp.authenticated",
        "server",
        server.id,
        json!({ "node": node.name }),
        "",
    )
    .await;

    Ok(Json(json!({
        "data": {
            "server_uuid": server.uuid,
            "server_short": server.uuid_short,
            "username": authed.username,
            "permissions": ["file.read", "file.create", "file.update", "file.delete", "file.sftp"],
        }
    })))
}

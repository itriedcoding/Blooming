use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, Response, StatusCode};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::FromRow;
use uuid::Uuid;

use crate::access::require_server;
use crate::auth::AuthedUser;
use crate::daemon::NodeClient;
use crate::error::{ApiError, ApiResult};
use crate::helpers;
use crate::jobs;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/client/servers/{uuid}/backups", get(list).post(create))
        .route(
            "/client/servers/{uuid}/backups/{backup}",
            patch(toggle_lock).delete(remove),
        )
        .route(
            "/client/servers/{uuid}/backups/{backup}/restore",
            post(restore),
        )
        .route(
            "/client/servers/{uuid}/backups/{backup}/download",
            get(download),
        )
}

#[derive(Debug, Clone, Serialize, FromRow)]
struct BackupRow {
    id: Uuid,
    uuid: Uuid,
    server_id: Uuid,
    name: String,
    bytes: i64,
    checksum: String,
    status: String,
    error: String,
    created_at: DateTime<Utc>,
    completed_at: Option<DateTime<Utc>>,
    locked: bool,
}

async fn list(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("backup.read")).await?;
    let backups = sqlx::query_as::<_, BackupRow>(
        "select id, uuid, server_id, name, bytes, checksum, status, error, created_at, completed_at, locked
         from backups where server_id = $1 and status <> 'deleted'
         order by created_at desc",
    )
    .bind(access.server.id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(helpers::ok(backups)))
}

#[derive(Deserialize)]
pub struct CreateBackupRequest {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub ignored_files: Option<Vec<String>>,
}

async fn create(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<CreateBackupRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let access = require_server(&state, &auth.user, &uuid, Some("backup.create")).await?;
    let name = helpers::validate_name(
        request.name.as_deref().unwrap_or("Manual backup"),
        "name",
        1,
        120,
    )?;
    let count: i64 = sqlx::query_scalar(
        "select count(*) from backups where server_id = $1 and status in ('pending','running','restoring')",
    )
    .bind(access.server.id)
    .fetch_one(&state.db)
    .await?;
    if count >= access.server.backup_limit as i64 {
        return Err(ApiError::conflict(format!(
            "backup limit reached ({} concurrent backups allowed)",
            access.server.backup_limit
        )));
    }
    let total: i64 = sqlx::query_scalar(
        "select count(*) from backups where server_id = $1 and status <> 'deleted'",
    )
    .bind(access.server.id)
    .fetch_one(&state.db)
    .await?;

    let backup = sqlx::query_as::<_, BackupRow>(
        "insert into backups (server_id, name, status)
         values ($1, $2, 'pending')
         returning id, uuid, server_id, name, bytes, checksum, status, error, created_at, completed_at, locked",
    )
    .bind(access.server.id)
    .bind(&name)
    .fetch_one(&state.db)
    .await?;

    jobs::enqueue(
        &state,
        "server:backup",
        json!({
            "backup_id": backup.id,
            "ignored_files": request.ignored_files.unwrap_or_default(),
            "existing": total,
        }),
    )
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "backup:created",
        json!({ "backup": backup.uuid, "name": backup.name }),
        &ip,
    )
    .await;

    Ok((StatusCode::ACCEPTED, Json(helpers::ok(backup))))
}

async fn backup_for(state: &AppState, server_id: Uuid, backup: &str) -> ApiResult<BackupRow> {
    let backup = Uuid::parse_str(backup).map_err(|_| ApiError::not_found("backup not found"))?;
    sqlx::query_as::<_, BackupRow>(
        "select id, uuid, server_id, name, bytes, checksum, status, error, created_at, completed_at, locked
         from backups where uuid = $1 and server_id = $2 and status <> 'deleted'",
    )
    .bind(backup)
    .bind(server_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("backup not found"))
}

#[derive(Deserialize)]
pub struct LockRequest {
    pub locked: bool,
}

async fn toggle_lock(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, backup)): Path<(String, String)>,
    headers: HeaderMap,
    Json(request): Json<LockRequest>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("backup.delete")).await?;
    let existing = backup_for(&state, access.server.id, &backup).await?;
    let updated = sqlx::query_as::<_, BackupRow>(
        "update backups set locked = $1 where id = $2
         returning id, uuid, server_id, name, bytes, checksum, status, error, created_at, completed_at, locked",
    )
    .bind(request.locked)
    .bind(existing.id)
    .fetch_one(&state.db)
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        if updated.locked {
            "backup:locked"
        } else {
            "backup:unlocked"
        },
        json!({ "backup": updated.uuid, "name": updated.name }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(updated)))
}

async fn remove(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, backup)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("backup.delete")).await?;
    let backup = backup_for(&state, access.server.id, &backup).await?;
    if backup.locked {
        return Err(ApiError::conflict(
            "backup is locked; unlock it before deleting",
        ));
    }
    let node = super::client::load_node(&state, access.server.node_id).await?;
    let client = NodeClient::new(&state, node).await?;
    if let Err(err) = client.delete_backup(access.server.uuid, backup.uuid).await {
        tracing::warn!(backup = %backup.uuid, error = %err, "node backup delete failed; removing record");
    }
    sqlx::query("delete from backups where id = $1")
        .bind(backup.id)
        .execute(&state.db)
        .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "backup:deleted",
        json!({ "backup": backup.uuid, "name": backup.name }),
        &ip,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

async fn restore(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, backup)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let access = require_server(&state, &auth.user, &uuid, Some("backup.restore")).await?;
    let backup = backup_for(&state, access.server.id, &backup).await?;
    if backup.status != "completed" {
        return Err(ApiError::conflict("only completed backups can be restored"));
    }
    sqlx::query("update backups set status = 'restoring' where id = $1")
        .bind(backup.id)
        .execute(&state.db)
        .await?;
    jobs::enqueue(
        &state,
        "server:backup.restore",
        json!({ "backup_id": backup.id }),
    )
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "backup:restore_started",
        json!({ "backup": backup.uuid }),
        &ip,
    )
    .await;
    Ok((
        StatusCode::ACCEPTED,
        Json(helpers::ok(json!({ "status": "restoring" }))),
    ))
}

async fn download(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, backup)): Path<(String, String)>,
) -> ApiResult<Response<Body>> {
    let access = require_server(&state, &auth.user, &uuid, Some("backup.download")).await?;
    let backup = backup_for(&state, access.server.id, &backup).await?;
    if backup.status != "completed" {
        return Err(ApiError::conflict("backup is not complete"));
    }
    let node = super::client::load_node(&state, access.server.node_id).await?;
    let client = NodeClient::new(&state, node).await?;
    let response = client
        .send(
            Method::GET,
            &format!(
                "/servers/{}/backups/{}/download",
                access.server.uuid, backup.uuid
            ),
            None,
        )
        .await?;

    let filename = format!("{}-{}.tar.gz", access.server.uuid_short, backup.uuid);
    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/gzip")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}\""),
        );
    if let Some(length) = response.content_length() {
        builder = builder.header(header::CONTENT_LENGTH, length);
    }
    builder
        .body(Body::from_stream(response.bytes_stream()))
        .map_err(|err| ApiError::internal(format!("unable to build download: {err}")))
}

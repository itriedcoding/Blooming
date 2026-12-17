use std::collections::{HashMap, HashSet};

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::FromRow;
use uuid::Uuid;

use crate::auth::{hash_password, AuthedUser};
use crate::error::{ApiError, ApiResult};
use crate::helpers::{self, page_params};
use crate::models::{AuditLog, NodeUsage, User};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/stats", get(stats))
        .route("/admin/users", get(list_users).post(create_user))
        .route("/admin/users/bulk", post(bulk_users))
        .route("/admin/users/{id}", patch(update_user).delete(delete_user))
        .route("/admin/settings", get(get_settings).patch(update_settings))
        .route("/admin/audit", get(audit))
        .route("/admin/audit/export", get(audit_export))
}

#[derive(FromRow)]
struct StatsRow {
    users: i64,
    servers: i64,
    nodes: i64,
    eggs: i64,
    allocations_total: i64,
    allocations_used: i64,
    memory_mb: i64,
    disk_mb: i64,
    backup_bytes: i64,
}

async fn stats(State(state): State<AppState>, auth: AuthedUser) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let row = sqlx::query_as::<_, StatsRow>(
        "select
            (select count(*) from users) as users,
            (select count(*) from servers) as servers,
            (select count(*) from nodes) as nodes,
            (select count(*) from eggs) as eggs,
            (select count(*) from allocations) as allocations_total,
            (select count(*) from allocations where server_id is not null) as allocations_used,
            (select coalesce(sum(memory_mb), 0) from servers)::bigint as memory_mb,
            (select coalesce(sum(disk_mb), 0) from servers)::bigint as disk_mb,
            (select coalesce(sum(bytes), 0) from backups where status = 'completed')::bigint as backup_bytes",
    )
    .fetch_one(&state.db)
    .await?;

    let statuses =
        sqlx::query_as::<_, (String, i64)>("select status, count(*) from servers group by status")
            .fetch_all(&state.db)
            .await?;
    let mut status_map = HashMap::new();
    for (status, count) in statuses {
        status_map.insert(status, count);
    }

    let node_usage = sqlx::query_as::<_, NodeUsage>(
        "select n.id as node_id,
                count(s.id)::bigint as servers,
                coalesce(sum(s.memory_mb), 0)::bigint as used_memory_mb,
                coalesce(sum(s.disk_mb), 0)::bigint as used_disk_mb,
                (select count(*) from allocations a where a.node_id = n.id)::bigint as allocations_total,
                (select count(*) from allocations a where a.node_id = n.id and a.server_id is not null)::bigint as allocations_used
         from nodes n left join servers s on s.node_id = n.id
         group by n.id
         order by n.name",
    )
    .fetch_all(&state.db)
    .await?;

    let nodes = sqlx::query_as::<_, (Uuid, String, String, i64, i64, i32, bool)>(
        "select id, name, fqdn, memory_mb, disk_mb, cpu_cores, maintenance from nodes order by name",
    )
    .fetch_all(&state.db)
    .await?;

    let usage_by_node: HashMap<Uuid, NodeUsage> = node_usage
        .into_iter()
        .map(|usage| (usage.node_id, usage))
        .collect();

    let recent = sqlx::query_as::<_, (i64, String, String, Value, chrono::DateTime<Utc>)>(
        "select a.id, a.event, s.name, a.metadata, a.created_at
         from server_activities a join servers s on s.id = a.server_id
         order by a.created_at desc limit 12",
    )
    .fetch_all(&state.db)
    .await?;
    let recent: Vec<Value> = recent
        .into_iter()
        .map(|(id, event, server, metadata, created_at)| {
            json!({ "id": id, "event": event, "server": server, "metadata": metadata, "created_at": created_at })
        })
        .collect();

    let node_rows: Vec<Value> = nodes
        .into_iter()
        .map(
            |(id, name, fqdn, memory_mb, disk_mb, cpu_cores, maintenance)| {
                let usage = usage_by_node.get(&id);
                json!({
                    "id": id,
                    "name": name,
                    "fqdn": fqdn,
                    "memory_mb": memory_mb,
                    "disk_mb": disk_mb,
                    "cpu_cores": cpu_cores,
                    "maintenance": maintenance,
                    "servers": usage.map(|u| u.servers).unwrap_or(0),
                    "used_memory_mb": usage.map(|u| u.used_memory_mb).unwrap_or(0),
                    "used_disk_mb": usage.map(|u| u.used_disk_mb).unwrap_or(0),
                    "allocations_total": usage.map(|u| u.allocations_total).unwrap_or(0),
                    "allocations_used": usage.map(|u| u.allocations_used).unwrap_or(0),
                })
            },
        )
        .collect();

    Ok(Json(helpers::ok(json!({
        "counts": {
            "users": row.users,
            "servers": row.servers,
            "nodes": row.nodes,
            "eggs": row.eggs,
            "allocations_total": row.allocations_total,
            "allocations_used": row.allocations_used,
        },
        "allocated": {
            "memory_mb": row.memory_mb,
            "disk_mb": row.disk_mb,
            "backup_bytes": row.backup_bytes,
        },
        "status": status_map,
        "nodes": node_rows,
        "recent_activity": recent,
        "system": {
            "version": env!("CARGO_PKG_VERSION"),
            "uptime_seconds": state.started_at.elapsed().as_secs(),
            "redis": state.cache.redis_connected(),
            "panel_url": state.cfg.app_url,
        }
    }))))
}

#[derive(Deserialize)]
pub struct UserQuery {
    pub page: Option<i64>,
    pub per_page: Option<i64>,
    pub search: Option<String>,
}

async fn list_users(
    State(state): State<AppState>,
    auth: AuthedUser,
    Query(query): Query<UserQuery>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let (page, per_page, offset) = page_params(query.page, query.per_page);
    let search = format!("%{}%", query.search.unwrap_or_default().trim());

    let total: i64 =
        sqlx::query_scalar("select count(*) from users where username ilike $1 or email ilike $1")
            .bind(&search)
            .fetch_one(&state.db)
            .await?;

    let users = sqlx::query_as::<_, User>(
        "select id, uuid, username, email, name_first, name_last, password_hash,
                is_admin, root_admin, suspended, server_limit, memory_limit_mb,
                disk_limit_mb, cpu_limit, created_at, updated_at
         from users
         where username ilike $1 or email ilike $1
         order by created_at desc
         limit $2 offset $3",
    )
    .bind(&search)
    .bind(per_page)
    .bind(offset)
    .fetch_all(&state.db)
    .await?;

    let counts = sqlx::query_as::<_, (Uuid, i64)>(
        "select owner_id, count(*) from servers group by owner_id",
    )
    .fetch_all(&state.db)
    .await?;
    let counts: HashMap<Uuid, i64> = counts.into_iter().collect();

    let data: Vec<Value> = users
        .into_iter()
        .map(|user| {
            let mut value = serde_json::to_value(&user).unwrap_or_else(|_| json!({}));
            if let Some(map) = value.as_object_mut() {
                map.insert(
                    "server_count".into(),
                    json!(counts.get(&user.id).copied().unwrap_or(0)),
                );
                map.insert("name".into(), json!(user.name()));
            }
            value
        })
        .collect();

    Ok(Json(helpers::collection(data, total, page, per_page)))
}

#[derive(Deserialize)]
pub struct CreateUser {
    pub username: String,
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub name_first: String,
    #[serde(default)]
    pub name_last: String,
    #[serde(default)]
    pub is_admin: bool,
    #[serde(default)]
    pub root_admin: bool,
    #[serde(default)]
    pub server_limit: Option<i32>,
    #[serde(default)]
    pub memory_limit_mb: Option<i32>,
    #[serde(default)]
    pub disk_limit_mb: Option<i32>,
    #[serde(default)]
    pub cpu_limit: Option<i32>,
}

async fn create_user(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<CreateUser>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    auth.require_admin()?;
    if (request.is_admin || request.root_admin) && !auth.user.root_admin {
        return Err(ApiError::forbidden(
            "only a root administrator can create administrators",
        ));
    }
    let username = helpers::validate_username(&request.username)?;
    let email = helpers::validate_email(&request.email)?;
    let password_hash = hash_password(&request.password).await?;
    let default_limit: i32 = super::auth::setting_string(&state, "default_server_limit")
        .await
        .and_then(|value| value.parse().ok())
        .unwrap_or(5);

    let user = sqlx::query_as::<_, User>(
        "insert into users (username, email, password_hash, name_first, name_last, is_admin,
                            root_admin, server_limit, memory_limit_mb, disk_limit_mb, cpu_limit)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
         returning id, uuid, username, email, name_first, name_last, password_hash, is_admin,
                   root_admin, suspended, server_limit, memory_limit_mb, disk_limit_mb,
                   cpu_limit, created_at, updated_at",
    )
    .bind(&username)
    .bind(&email)
    .bind(password_hash)
    .bind(request.name_first.trim())
    .bind(request.name_last.trim())
    .bind(request.is_admin)
    .bind(request.root_admin)
    .bind(request.server_limit.unwrap_or(default_limit).max(0))
    .bind(request.memory_limit_mb.filter(|value| *value > 0))
    .bind(request.disk_limit_mb.filter(|value| *value > 0))
    .bind(request.cpu_limit.filter(|value| *value > 0))
    .fetch_one(&state.db)
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "user.created",
        "user",
        user.id,
        json!({ "username": user.username }),
        &ip,
    )
    .await;

    Ok((StatusCode::CREATED, Json(helpers::ok(user))))
}

#[derive(Deserialize)]
pub struct UpdateUser {
    pub username: Option<String>,
    pub email: Option<String>,
    pub name_first: Option<String>,
    pub name_last: Option<String>,
    pub password: Option<String>,
    pub is_admin: Option<bool>,
    pub root_admin: Option<bool>,
    pub suspended: Option<bool>,
    pub server_limit: Option<i32>,
    pub memory_limit_mb: Option<i32>,
    pub disk_limit_mb: Option<i32>,
    pub cpu_limit: Option<i32>,
}

async fn update_user(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(request): Json<UpdateUser>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let target: Uuid = Uuid::parse_str(&id).map_err(|_| ApiError::not_found("user not found"))?;
    let existing = sqlx::query_as::<_, User>(
        "select id, uuid, username, email, name_first, name_last, password_hash, is_admin,
                root_admin, suspended, server_limit, memory_limit_mb, disk_limit_mb, cpu_limit,
                created_at, updated_at
         from users where id = $1",
    )
    .bind(target)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("user not found"))?;

    let changes_admin =
        request.is_admin.is_some() || request.root_admin.is_some() || request.password.is_some();
    if changes_admin && !auth.user.root_admin {
        return Err(ApiError::forbidden(
            "only a root administrator can change administrators",
        ));
    }
    if existing.root_admin && request.root_admin == Some(false) {
        let roots: i64 =
            sqlx::query_scalar("select count(*) from users where root_admin and id <> $1")
                .bind(target)
                .fetch_one(&state.db)
                .await?;
        if roots == 0 {
            return Err(ApiError::conflict(
                "at least one root administrator is required",
            ));
        }
    }
    if existing.id == auth.user.id && request.suspended == Some(true) {
        return Err(ApiError::validation("you cannot suspend your own account"));
    }

    let username = match request.username {
        Some(username) => helpers::validate_username(&username)?,
        None => existing.username.clone(),
    };
    let email = match request.email {
        Some(email) => helpers::validate_email(&email)?,
        None => existing.email.clone(),
    };
    let password_hash = match request.password {
        Some(password) => Some(hash_password(&password).await?),
        None => None,
    };

    let user = sqlx::query_as::<_, User>(
        "update users set username = $1, email = $2, name_first = $3, name_last = $4,
                password_hash = coalesce($5, password_hash),
                is_admin = coalesce($6, is_admin), root_admin = coalesce($7, root_admin),
                suspended = coalesce($8, suspended), server_limit = coalesce($9, server_limit),
                memory_limit_mb = $10, disk_limit_mb = $11, cpu_limit = $12, updated_at = now()
         where id = $13
         returning id, uuid, username, email, name_first, name_last, password_hash, is_admin,
                   root_admin, suspended, server_limit, memory_limit_mb, disk_limit_mb,
                   cpu_limit, created_at, updated_at",
    )
    .bind(&username)
    .bind(&email)
    .bind(request.name_first.unwrap_or(existing.name_first))
    .bind(request.name_last.unwrap_or(existing.name_last))
    .bind(password_hash)
    .bind(request.is_admin)
    .bind(request.root_admin)
    .bind(request.suspended)
    .bind(request.server_limit.map(|value| value.max(0)))
    .bind(
        request
            .memory_limit_mb
            .map(|value| if value > 0 { Some(value) } else { None })
            .unwrap_or(existing.memory_limit_mb),
    )
    .bind(
        request
            .disk_limit_mb
            .map(|value| if value > 0 { Some(value) } else { None })
            .unwrap_or(existing.disk_limit_mb),
    )
    .bind(
        request
            .cpu_limit
            .map(|value| if value > 0 { Some(value) } else { None })
            .unwrap_or(existing.cpu_limit),
    )
    .bind(target)
    .fetch_one(&state.db)
    .await?;

    if user.suspended {
        sqlx::query("delete from sessions where user_id = $1")
            .bind(user.id)
            .execute(&state.db)
            .await?;
    }

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "user.updated",
        "user",
        user.id,
        json!({ "username": user.username }),
        &ip,
    )
    .await;

    Ok(Json(helpers::ok(user)))
}

async fn delete_user(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    auth.require_admin()?;
    let target: Uuid = Uuid::parse_str(&id).map_err(|_| ApiError::not_found("user not found"))?;
    if target == auth.user.id {
        return Err(ApiError::conflict("you cannot delete your own account"));
    }
    let target_user = sqlx::query_as::<_, User>(
        "select id, uuid, username, email, name_first, name_last, password_hash, is_admin,
                root_admin, suspended, server_limit, memory_limit_mb, disk_limit_mb, cpu_limit,
                created_at, updated_at
         from users where id = $1",
    )
    .bind(target)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("user not found"))?;

    if (target_user.is_admin || target_user.root_admin) && !auth.user.root_admin {
        return Err(ApiError::forbidden(
            "only a root administrator can delete administrators",
        ));
    }
    if target_user.root_admin {
        let roots: i64 =
            sqlx::query_scalar("select count(*) from users where root_admin and id <> $1")
                .bind(target)
                .fetch_one(&state.db)
                .await?;
        if roots == 0 {
            return Err(ApiError::conflict(
                "at least one root administrator is required",
            ));
        }
    }
    let servers: i64 = sqlx::query_scalar("select count(*) from servers where owner_id = $1")
        .bind(target)
        .fetch_one(&state.db)
        .await?;
    if servers > 0 {
        return Err(ApiError::conflict(format!(
            "user still owns {servers} server(s); transfer or delete them first"
        )));
    }

    sqlx::query("delete from users where id = $1")
        .bind(target)
        .execute(&state.db)
        .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "user.deleted",
        "user",
        target,
        json!({ "username": target_user.username }),
        &ip,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct BulkUserRequest {
    pub action: String,
    pub ids: Vec<Uuid>,
}

/// Suspends, unsuspends, revokes sessions for or deletes several users. Rules
/// mirror the single-user handlers: no self changes, no non-root changes to
/// root administrators, the last root administrator stays, and owned servers
/// block deletion. Partial failures are reported per user.
async fn bulk_users(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<BulkUserRequest>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let action = request.action.trim().to_lowercase();
    if !matches!(
        action.as_str(),
        "suspend" | "unsuspend" | "revoke_sessions" | "delete"
    ) {
        return Err(ApiError::validation(
            "action must be suspend, unsuspend, revoke_sessions or delete",
        ));
    }
    let mut seen = HashSet::new();
    let ids: Vec<Uuid> = request
        .ids
        .into_iter()
        .filter(|id| seen.insert(*id))
        .collect();
    if ids.is_empty() {
        return Err(ApiError::validation("select at least one user"));
    }
    if ids.len() > 100 {
        return Err(ApiError::validation(
            "bulk actions are limited to 100 users per request",
        ));
    }

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    let mut results = Vec::new();
    let mut succeeded = 0i64;
    let mut failed = 0i64;
    for target in ids {
        let outcome: ApiResult<String> = async {
            if target == auth.user.id {
                return Err(ApiError::validation("cannot modify your own account"));
            }
            let existing = sqlx::query_as::<_, User>(
                "select id, uuid, username, email, name_first, name_last, password_hash, is_admin,
                        root_admin, suspended, server_limit, memory_limit_mb, disk_limit_mb, cpu_limit,
                        created_at, updated_at
                 from users where id = $1",
            )
            .bind(target)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| ApiError::not_found("user not found"))?;
            let username = existing.username.clone();
            if existing.root_admin && !auth.user.root_admin {
                return Err(ApiError::forbidden(
                    "only a root administrator can modify root administrators",
                ));
            }
            match action.as_str() {
                "suspend" => {
                    sqlx::query(
                        "update users set suspended = true, updated_at = now() where id = $1",
                    )
                    .bind(target)
                    .execute(&state.db)
                    .await?;
                    sqlx::query("delete from sessions where user_id = $1")
                        .bind(target)
                        .execute(&state.db)
                        .await?;
                    helpers::audit(
                        &state.db,
                        Some(&auth.user),
                        "user.updated",
                        "user",
                        target,
                        json!({ "username": &username, "suspended": true, "source": "bulk" }),
                        &ip,
                    )
                    .await;
                }
                "unsuspend" => {
                    sqlx::query(
                        "update users set suspended = false, updated_at = now() where id = $1",
                    )
                    .bind(target)
                    .execute(&state.db)
                    .await?;
                    helpers::audit(
                        &state.db,
                        Some(&auth.user),
                        "user.updated",
                        "user",
                        target,
                        json!({ "username": &username, "suspended": false, "source": "bulk" }),
                        &ip,
                    )
                    .await;
                }
                "revoke_sessions" => {
                    let revoked = sqlx::query("delete from sessions where user_id = $1")
                        .bind(target)
                        .execute(&state.db)
                        .await?
                        .rows_affected();
                    helpers::audit(
                        &state.db,
                        Some(&auth.user),
                        "user.sessions_revoked",
                        "user",
                        target,
                        json!({ "username": &username, "revoked": revoked, "source": "bulk" }),
                        &ip,
                    )
                    .await;
                }
                "delete" => {
                    if (existing.is_admin || existing.root_admin) && !auth.user.root_admin {
                        return Err(ApiError::forbidden(
                            "only a root administrator can delete administrators",
                        ));
                    }
                    if existing.root_admin {
                        let roots: i64 = sqlx::query_scalar(
                            "select count(*) from users where root_admin and id <> $1",
                        )
                        .bind(target)
                        .fetch_one(&state.db)
                        .await?;
                        if roots == 0 {
                            return Err(ApiError::conflict(
                                "at least one root administrator is required",
                            ));
                        }
                    }
                    let servers: i64 =
                        sqlx::query_scalar("select count(*) from servers where owner_id = $1")
                            .bind(target)
                            .fetch_one(&state.db)
                            .await?;
                    if servers > 0 {
                        return Err(ApiError::conflict(format!(
                            "user still owns {servers} server(s); transfer or delete them first"
                        )));
                    }
                    sqlx::query("delete from users where id = $1")
                        .bind(target)
                        .execute(&state.db)
                        .await?;
                    helpers::audit(
                        &state.db,
                        Some(&auth.user),
                        "user.deleted",
                        "user",
                        target,
                        json!({ "username": &username, "source": "bulk" }),
                        &ip,
                    )
                    .await;
                }
                _ => unreachable!(),
            }
            Ok(username)
        }
        .await;
        match outcome {
            Ok(username) => {
                succeeded += 1;
                results.push(json!({
                    "id": target,
                    "username": username,
                    "ok": true,
                    "error": ""
                }));
            }
            Err(err) => {
                failed += 1;
                results.push(json!({ "id": target, "ok": false, "error": err.detail }));
            }
        }
    }

    helpers::audit(
        &state.db,
        Some(&auth.user),
        "user.bulk_action",
        "users",
        "bulk",
        json!({
            "action": action,
            "succeeded": succeeded,
            "failed": failed
        }),
        &ip,
    )
    .await;

    Ok(Json(helpers::ok(json!({
        "action": action,
        "results": results,
        "succeeded": succeeded,
        "failed": failed
    }))))
}

async fn get_settings(State(state): State<AppState>, auth: AuthedUser) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    Ok(Json(helpers::ok(super::auth::settings_map(&state).await)))
}

#[derive(Deserialize)]
pub struct SettingsUpdate {
    pub settings: serde_json::Map<String, Value>,
}

const ALLOWED_SETTINGS: [&str; 6] = [
    "panel_name",
    "maintenance_mode",
    "maintenance_message",
    "allow_registration",
    "default_server_limit",
    "sftp_port",
];

async fn update_settings(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<SettingsUpdate>,
) -> ApiResult<Json<Value>> {
    auth.require_root()?;
    for (key, value) in &request.settings {
        if !ALLOWED_SETTINGS.contains(&key.as_str()) {
            return Err(ApiError::validation(format!("unknown setting {key}")));
        }
        match key.as_str() {
            "panel_name" => {
                let name = value
                    .as_str()
                    .ok_or_else(|| ApiError::validation("panel_name must be a string"))?;
                helpers::validate_name(name, "panel_name", 1, 60)?;
            }
            "maintenance_mode" | "allow_registration" => {
                if !value.is_boolean() {
                    return Err(ApiError::validation(format!("{key} must be a boolean")));
                }
            }
            "maintenance_message" => {
                if value.as_str().map(|text| text.len() > 500).unwrap_or(true) {
                    return Err(ApiError::validation(
                        "maintenance_message must be a string of at most 500 characters",
                    ));
                }
            }
            "default_server_limit"
                if value
                    .as_i64()
                    .map(|n| !(0..=10000).contains(&n))
                    .unwrap_or(true) =>
            {
                return Err(ApiError::validation(
                    "default_server_limit must be a number between 0 and 10000",
                ));
            }
            "sftp_port"
                if value
                    .as_i64()
                    .map(|n| !(1..=65535).contains(&n))
                    .unwrap_or(true) =>
            {
                return Err(ApiError::validation("sftp_port must be a valid TCP port"));
            }
            _ => {}
        }
    }

    let mut tx = state.db.begin().await?;
    for (key, value) in &request.settings {
        sqlx::query(
            "insert into settings (key, value, updated_at) values ($1, $2, now())
             on conflict (key) do update set value = excluded.value, updated_at = now()",
        )
        .bind(key)
        .bind(value)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "settings.updated",
        "settings",
        "panel",
        json!(request.settings),
        &ip,
    )
    .await;

    Ok(Json(helpers::ok(super::auth::settings_map(&state).await)))
}

#[derive(Deserialize)]
pub struct AuditQuery {
    pub page: Option<i64>,
    pub per_page: Option<i64>,
    pub event: Option<String>,
    pub actor: Option<String>,
}

async fn audit_export(
    State(state): State<AppState>,
    auth: AuthedUser,
    Query(query): Query<AuditQuery>,
) -> ApiResult<Response> {
    auth.require_admin()?;
    let event = format!("%{}%", query.event.unwrap_or_default().trim());
    let actor = format!("%{}%", query.actor.unwrap_or_default().trim());
    let logs = sqlx::query_as::<_, AuditLog>(
        "select id, actor_id, actor_name, event, target_type, target_id, metadata, ip, created_at
         from audit_logs where event ilike $1 and actor_name ilike $2
         order by created_at desc limit 10000",
    )
    .bind(&event)
    .bind(&actor)
    .fetch_all(&state.db)
    .await?;

    let mut csv = String::from("id,created_at,actor,event,target_type,target_id,ip,metadata\n");
    for log in logs {
        let metadata = serde_json::to_string(&log.metadata).unwrap_or_else(|_| "{}".into());
        let fields = [
            log.id.to_string(),
            log.created_at.to_rfc3339(),
            log.actor_name,
            log.event,
            log.target_type,
            log.target_id,
            log.ip,
            metadata,
        ];
        csv.push_str(
            &fields
                .iter()
                .map(|field| csv_field(field))
                .collect::<Vec<_>>()
                .join(","),
        );
        csv.push('\n');
    }

    let mut response = csv.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        header::HeaderValue::from_static("attachment; filename=\"blooming-audit.csv\""),
    );
    Ok(response)
}

fn csv_field(value: &str) -> String {
    let value = if matches!(
        value.trim_start().chars().next(),
        Some('=' | '+' | '-' | '@')
    ) {
        format!("'{value}")
    } else {
        value.to_string()
    };
    format!("\"{}\"", value.replace('"', "\"\""))
}

async fn audit(
    State(state): State<AppState>,
    auth: AuthedUser,
    Query(query): Query<AuditQuery>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let (page, per_page, offset) = page_params(query.page, query.per_page);
    let event = format!("%{}%", query.event.unwrap_or_default().trim());
    let actor = format!("%{}%", query.actor.unwrap_or_default().trim());

    let total: i64 = sqlx::query_scalar(
        "select count(*) from audit_logs where event ilike $1 and actor_name ilike $2",
    )
    .bind(&event)
    .bind(&actor)
    .fetch_one(&state.db)
    .await?;

    let logs = sqlx::query_as::<_, AuditLog>(
        "select id, actor_id, actor_name, event, target_type, target_id, metadata, ip, created_at
         from audit_logs where event ilike $1 and actor_name ilike $2
         order by created_at desc limit $3 offset $4",
    )
    .bind(&event)
    .bind(&actor)
    .bind(per_page)
    .bind(offset)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(helpers::collection(logs, total, page, per_page)))
}

#[cfg(test)]
mod tests {
    use super::csv_field;

    #[test]
    fn csv_fields_are_quoted_and_escaped() {
        assert_eq!(csv_field("plain"), "\"plain\"");
        assert_eq!(csv_field("a\"b"), "\"a\"\"b\"");
    }

    #[test]
    fn csv_fields_cannot_start_a_spreadsheet_formula() {
        assert_eq!(csv_field("=1+1"), "\"'=1+1\"");
        assert_eq!(csv_field(" =1+1"), "\"' =1+1\"");
        assert_eq!(csv_field("@import"), "\"'@import\"");
    }
}

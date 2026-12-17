//! Automation features: command history and snippets, startup presets,
//! backup retention policies and outgoing webhooks.

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::FromRow;
use uuid::Uuid;

use crate::access::require_server;
use crate::auth::AuthedUser;
use crate::crypto::{random_hex, sha256_hex};
use crate::daemon::{self, NodeClient};
use crate::eggs::{self, RenderContext};
use crate::error::{ApiError, ApiResult};
use crate::helpers;
use crate::models::ServerVariable;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/client/servers/{uuid}/command-history",
            get(list_history).delete(clear_history),
        )
        .route(
            "/client/servers/{uuid}/snippets",
            get(list_snippets).post(create_snippet),
        )
        .route(
            "/client/servers/{uuid}/snippets/{snippet}",
            patch(update_snippet).delete(delete_snippet),
        )
        .route(
            "/client/servers/{uuid}/startup-presets",
            get(list_presets).post(create_preset),
        )
        .route(
            "/client/servers/{uuid}/startup-presets/{preset}",
            axum::routing::delete(delete_preset),
        )
        .route(
            "/client/servers/{uuid}/startup-presets/{preset}/apply",
            post(apply_preset),
        )
        .route(
            "/client/servers/{uuid}/policy",
            get(get_policy).put(update_policy),
        )
        .route("/client/servers/{uuid}/policy/prune", post(prune_backups))
        .route(
            "/client/servers/{uuid}/webhooks",
            get(list_webhooks).post(create_webhook),
        )
        .route(
            "/client/servers/{uuid}/webhooks/{webhook}",
            patch(update_webhook).delete(delete_webhook),
        )
        .route(
            "/client/servers/{uuid}/webhooks/{webhook}/test",
            post(test_webhook),
        )
        .route(
            "/client/servers/{uuid}/webhooks/{webhook}/deliveries",
            get(list_deliveries),
        )
        .route(
            "/client/servers/{uuid}/webhooks/{webhook}/deliveries/{delivery}/redeliver",
            post(redeliver),
        )
}

// ---------------------------------------------------------------------------
// Command history and snippets
// ---------------------------------------------------------------------------

const HISTORY_LIMIT: i64 = 100;
const WEBHOOK_EVENTS: [&str; 4] = ["power", "backup", "install", "alert"];

#[derive(Debug, FromRow, serde::Serialize)]
struct HistoryRow {
    id: i64,
    command: String,
    username: Option<String>,
    created_at: DateTime<Utc>,
}

async fn list_history(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("snippet.read")).await?;
    let rows = sqlx::query_as::<_, HistoryRow>(
        "select h.id, h.command, u.username, h.created_at
         from server_command_history h
         left join users u on u.id = h.user_id
         where h.server_id = $1
         order by h.created_at desc
         limit $2",
    )
    .bind(access.server.id)
    .bind(HISTORY_LIMIT)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(helpers::ok(rows)))
}

async fn clear_history(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("snippet.update")).await?;
    let result = sqlx::query("delete from server_command_history where server_id = $1")
        .bind(access.server.id)
        .execute(&state.db)
        .await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "command_history:cleared",
        json!({ "removed": result.rows_affected() }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(
        json!({ "removed": result.rows_affected() }),
    )))
}

#[derive(Debug, FromRow, serde::Serialize)]
struct Snippet {
    id: Uuid,
    name: String,
    command: String,
    created_by_name: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

async fn list_snippets(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("snippet.read")).await?;
    let rows = sqlx::query_as::<_, Snippet>(
        "select s.id, s.name, s.command, u.username as created_by_name, s.created_at, s.updated_at
         from server_command_snippets s
         left join users u on u.id = s.created_by
         where s.server_id = $1
         order by s.name",
    )
    .bind(access.server.id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(helpers::ok(rows)))
}

#[derive(Deserialize)]
struct SnippetRequest {
    name: String,
    command: String,
}

fn validate_command(command: &str) -> ApiResult<String> {
    let command = command.trim();
    if command.is_empty() || command.len() > 4000 {
        return Err(ApiError::validation("command must be 1-4000 characters"));
    }
    Ok(command.to_string())
}

async fn create_snippet(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<SnippetRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let access = require_server(&state, &auth.user, &uuid, Some("snippet.update")).await?;
    let name = helpers::validate_name(&request.name, "name", 1, 60)?;
    let command = validate_command(&request.command)?;
    let exists: bool = sqlx::query_scalar(
        "select exists (select 1 from server_command_snippets where server_id = $1 and lower(name) = lower($2))",
    )
    .bind(access.server.id)
    .bind(&name)
    .fetch_one(&state.db)
    .await?;
    if exists {
        return Err(ApiError::conflict(
            "a snippet with that name already exists",
        ));
    }
    let snippet = sqlx::query_as::<_, Snippet>(
        "insert into server_command_snippets (server_id, name, command, created_by)
         values ($1, $2, $3, $4)
         returning id, name, command, null::text as created_by_name, created_at, updated_at",
    )
    .bind(access.server.id)
    .bind(&name)
    .bind(&command)
    .bind(auth.user.id)
    .fetch_one(&state.db)
    .await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "snippet:created",
        json!({ "name": snippet.name }),
        &ip,
    )
    .await;
    Ok((StatusCode::CREATED, Json(helpers::ok(snippet))))
}

async fn snippet_for(state: &AppState, server_id: Uuid, id: &str) -> ApiResult<Snippet> {
    let id = helpers::parse_uuid(id, "snippet")?;
    sqlx::query_as::<_, Snippet>(
        "select s.id, s.name, s.command, u.username as created_by_name, s.created_at, s.updated_at
         from server_command_snippets s
         left join users u on u.id = s.created_by
         where s.id = $1 and s.server_id = $2",
    )
    .bind(id)
    .bind(server_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("snippet not found"))
}

async fn update_snippet(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, snippet)): Path<(String, String)>,
    headers: HeaderMap,
    Json(request): Json<SnippetRequest>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("snippet.update")).await?;
    let existing = snippet_for(&state, access.server.id, &snippet).await?;
    let name = helpers::validate_name(&request.name, "name", 1, 60)?;
    let command = validate_command(&request.command)?;
    let clash: bool = sqlx::query_scalar(
        "select exists (
            select 1 from server_command_snippets
            where server_id = $1 and lower(name) = lower($2) and id <> $3
         )",
    )
    .bind(access.server.id)
    .bind(&name)
    .bind(existing.id)
    .fetch_one(&state.db)
    .await?;
    if clash {
        return Err(ApiError::conflict(
            "a snippet with that name already exists",
        ));
    }
    let updated = sqlx::query_as::<_, Snippet>(
        "update server_command_snippets
         set name = $1, command = $2, updated_at = now()
         where id = $3
         returning id, name, command, null::text as created_by_name, created_at, updated_at",
    )
    .bind(&name)
    .bind(&command)
    .bind(existing.id)
    .fetch_one(&state.db)
    .await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "snippet:updated",
        json!({ "name": updated.name }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(updated)))
}

async fn delete_snippet(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, snippet)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("snippet.update")).await?;
    let existing = snippet_for(&state, access.server.id, &snippet).await?;
    sqlx::query("delete from server_command_snippets where id = $1")
        .bind(existing.id)
        .execute(&state.db)
        .await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "snippet:deleted",
        json!({ "name": existing.name }),
        &ip,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Startup presets
// ---------------------------------------------------------------------------

#[derive(Debug, FromRow, serde::Serialize)]
struct Preset {
    id: Uuid,
    name: String,
    environment: Value,
    image: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

async fn list_presets(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("preset.read")).await?;
    let rows = sqlx::query_as::<_, Preset>(
        "select id, name, environment, image, created_at, updated_at
         from server_startup_presets where server_id = $1 order by name",
    )
    .bind(access.server.id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(helpers::ok(rows)))
}

#[derive(Deserialize)]
struct PresetRequest {
    name: String,
    #[serde(default)]
    environment: BTreeMap<String, String>,
    #[serde(default)]
    image: String,
}

async fn create_preset(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<PresetRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let access = require_server(&state, &auth.user, &uuid, Some("preset.update")).await?;
    let name = helpers::validate_name(&request.name, "name", 1, 60)?;
    let variables = load_variables(&state, access.server.id).await?;
    let allowed: HashSet<String> = variables
        .iter()
        .filter(|variable| variable.user_editable)
        .map(|variable| variable.env_variable.clone())
        .collect();
    let mut environment = BTreeMap::new();
    for (key, value) in request.environment {
        if !allowed.contains(&key) {
            return Err(ApiError::validation(format!(
                "{key} is not a user editable variable"
            )));
        }
        if value.len() > 4096 {
            return Err(ApiError::validation(format!("{key} is too long")));
        }
        environment.insert(key, value);
    }
    let image = request.image.trim().to_string();
    if image.len() > 200 {
        return Err(ApiError::validation("image is too long"));
    }
    if !image.is_empty() {
        let egg = daemon::fetch_egg(&state, access.server.egg_id).await?;
        if !eggs::docker_images(&egg)
            .values()
            .any(|candidate| candidate == &image)
        {
            return Err(ApiError::validation(
                "image must be one of the egg's docker images",
            ));
        }
    }
    let exists: bool = sqlx::query_scalar(
        "select exists (select 1 from server_startup_presets where server_id = $1 and lower(name) = lower($2))",
    )
    .bind(access.server.id)
    .bind(&name)
    .fetch_one(&state.db)
    .await?;
    if exists {
        return Err(ApiError::conflict("a preset with that name already exists"));
    }
    let preset = sqlx::query_as::<_, Preset>(
        "insert into server_startup_presets (server_id, name, environment, image, created_by)
         values ($1, $2, $3, $4, $5)
         returning id, name, environment, image, created_at, updated_at",
    )
    .bind(access.server.id)
    .bind(&name)
    .bind(json!(environment))
    .bind(&image)
    .bind(auth.user.id)
    .fetch_one(&state.db)
    .await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "preset:created",
        json!({ "name": preset.name }),
        &ip,
    )
    .await;
    Ok((StatusCode::CREATED, Json(helpers::ok(preset))))
}

async fn preset_for(state: &AppState, server_id: Uuid, id: &str) -> ApiResult<Preset> {
    let id = helpers::parse_uuid(id, "preset")?;
    sqlx::query_as::<_, Preset>(
        "select id, name, environment, image, created_at, updated_at
         from server_startup_presets where id = $1 and server_id = $2",
    )
    .bind(id)
    .bind(server_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("preset not found"))
}

async fn delete_preset(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, preset)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("preset.update")).await?;
    let existing = preset_for(&state, access.server.id, &preset).await?;
    sqlx::query("delete from server_startup_presets where id = $1")
        .bind(existing.id)
        .execute(&state.db)
        .await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "preset:deleted",
        json!({ "name": existing.name }),
        &ip,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

async fn load_variables(state: &AppState, server_id: Uuid) -> ApiResult<Vec<ServerVariable>> {
    Ok(sqlx::query_as::<_, ServerVariable>(
        "select id, server_id, env_variable, name, description, value, default_value,
                user_viewable, user_editable, rules, sort
         from server_variables where server_id = $1 order by sort",
    )
    .bind(server_id)
    .fetch_all(&state.db)
    .await?)
}

async fn apply_preset(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, preset)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("preset.update")).await?;
    if access.server.status == "installing" || access.server.install_status != "success" {
        return Err(ApiError::conflict("server is still installing"));
    }
    let preset = preset_for(&state, access.server.id, &preset).await?;
    let egg = daemon::fetch_egg(&state, access.server.egg_id).await?;
    let variables = load_variables(&state, access.server.id).await?;

    let mut values: BTreeMap<String, String> = variables
        .iter()
        .map(|variable| (variable.env_variable.clone(), variable.value.clone()))
        .collect();
    let editable: HashSet<String> = variables
        .iter()
        .filter(|variable| variable.user_editable)
        .map(|variable| variable.env_variable.clone())
        .collect();

    if let Some(environment) = preset.environment.as_object() {
        for (key, value) in environment {
            if !values.contains_key(key) {
                return Err(ApiError::validation(format!(
                    "preset references unknown variable {key}"
                )));
            }
            if !editable.contains(key) {
                return Err(ApiError::validation(format!(
                    "preset changes {key} which is not user editable"
                )));
            }
            values.insert(key.clone(), value.as_str().unwrap_or_default().to_string());
        }
    }

    let (port, ip): (i32, String) =
        sqlx::query_as("select port, ip from allocations where id = $1")
            .bind(access.server.allocation_id)
            .fetch_one(&state.db)
            .await?;

    let ctx = RenderContext {
        environment: &values,
        port,
        ip: &ip,
        memory_mb: access.server.memory_mb,
        disk_mb: access.server.disk_mb,
        cpu_percent: access.server.cpu_percent,
    };
    let (startup, missing) = eggs::render(&egg.startup, &ctx);
    if !missing.is_empty() {
        return Err(ApiError::validation(format!(
            "startup command still references undefined variables: {}",
            missing.join(", ")
        )));
    }
    let required_empty: Vec<String> = variables
        .iter()
        .filter(|variable| {
            variable.rules.contains("required")
                && values
                    .get(&variable.env_variable)
                    .is_none_or(|value| value.trim().is_empty())
        })
        .map(|variable| variable.env_variable.clone())
        .collect();
    if !required_empty.is_empty() {
        return Err(ApiError::validation(format!(
            "required variables cannot be empty: {}",
            required_empty.join(", ")
        )));
    }

    let images = eggs::docker_images(&egg);
    let image = if preset.image.trim().is_empty() {
        access.server.image.clone()
    } else if images.values().any(|candidate| candidate == &preset.image) {
        preset.image.clone()
    } else {
        return Err(ApiError::validation(
            "preset image is no longer offered by the egg",
        ));
    };

    let mut tx = state.db.begin().await?;
    for variable in &variables {
        if let Some(value) = values.get(&variable.env_variable) {
            if value != &variable.value {
                sqlx::query("update server_variables set value = $1 where id = $2")
                    .bind(value)
                    .bind(variable.id)
                    .execute(&mut *tx)
                    .await?;
            }
        }
    }
    let environment = json!(values);
    sqlx::query(
        "update servers set startup = $1, image = $2, environment = $3, updated_at = now() where id = $4",
    )
    .bind(&startup)
    .bind(&image)
    .bind(&environment)
    .bind(access.server.id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    let mut updated = access.server.clone();
    updated.startup = startup.clone();
    updated.image = image.clone();
    updated.environment = environment;
    let mut meta = json!({ "node_sync": "ok" });
    if let Err(err) = daemon::push_server(&state, &updated).await {
        tracing::warn!(server = %updated.uuid, error = %err, "preset applied but node sync failed");
        meta = json!({ "node_sync": err.detail });
    }

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "preset:applied",
        json!({ "name": preset.name, "image": image }),
        &ip,
    )
    .await;

    Ok(Json(json!({
        "data": { "startup": startup, "image": image },
        "meta": meta,
    })))
}

// ---------------------------------------------------------------------------
// Backup retention policy
// ---------------------------------------------------------------------------

#[derive(Debug, FromRow, serde::Serialize)]
struct Policy {
    backup_keep_count: i32,
    backup_keep_days: i32,
    updated_at: DateTime<Utc>,
}

async fn load_policy(state: &AppState, server_id: Uuid) -> ApiResult<Policy> {
    let policy = sqlx::query_as::<_, Policy>(
        "insert into server_policies (server_id) values ($1)
         on conflict (server_id) do update set server_id = excluded.server_id
         returning backup_keep_count, backup_keep_days, updated_at",
    )
    .bind(server_id)
    .fetch_one(&state.db)
    .await?;
    Ok(policy)
}

async fn get_policy(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("backup.policy")).await?;
    let policy = load_policy(&state, access.server.id).await?;
    Ok(Json(helpers::ok(policy)))
}

#[derive(Deserialize)]
struct PolicyRequest {
    backup_keep_count: i32,
    backup_keep_days: i32,
}

async fn update_policy(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<PolicyRequest>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("backup.policy")).await?;
    if !(0..=200).contains(&request.backup_keep_count) {
        return Err(ApiError::validation(
            "keep count must be between 0 and 200 (0 disables the count rule)",
        ));
    }
    if !(0..=3650).contains(&request.backup_keep_days) {
        return Err(ApiError::validation(
            "keep days must be between 0 and 3650 (0 disables the age rule)",
        ));
    }
    let policy = sqlx::query_as::<_, Policy>(
        "insert into server_policies (server_id, backup_keep_count, backup_keep_days)
         values ($1, $2, $3)
         on conflict (server_id) do update
         set backup_keep_count = excluded.backup_keep_count,
             backup_keep_days = excluded.backup_keep_days,
             updated_at = now()
         returning backup_keep_count, backup_keep_days, updated_at",
    )
    .bind(access.server.id)
    .bind(request.backup_keep_count)
    .bind(request.backup_keep_days)
    .fetch_one(&state.db)
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "backup_policy:updated",
        json!({
            "keep_count": policy.backup_keep_count,
            "keep_days": policy.backup_keep_days
        }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(policy)))
}

#[derive(Debug, FromRow)]
struct PruneCandidate {
    id: Uuid,
    uuid: Uuid,
    name: String,
    created_at: DateTime<Utc>,
}

async fn prune_backups(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("backup.policy")).await?;
    let policy = load_policy(&state, access.server.id).await?;

    let completed = sqlx::query_as::<_, PruneCandidate>(
        "select id, uuid, name, created_at from backups
         where server_id = $1 and status = 'completed' and locked = false
         order by created_at desc",
    )
    .bind(access.server.id)
    .fetch_all(&state.db)
    .await?;

    let mut doomed: Vec<PruneCandidate> = Vec::new();
    let mut seen: HashSet<Uuid> = HashSet::new();
    if policy.backup_keep_count > 0 {
        for backup in completed.iter().skip(policy.backup_keep_count as usize) {
            if seen.insert(backup.id) {
                doomed.push(PruneCandidate {
                    id: backup.id,
                    uuid: backup.uuid,
                    name: backup.name.clone(),
                    created_at: backup.created_at,
                });
            }
        }
    }
    if policy.backup_keep_days > 0 {
        let cutoff = Utc::now() - chrono::Duration::days(policy.backup_keep_days as i64);
        for backup in &completed {
            if backup.created_at < cutoff && seen.insert(backup.id) {
                doomed.push(PruneCandidate {
                    id: backup.id,
                    uuid: backup.uuid,
                    name: backup.name.clone(),
                    created_at: backup.created_at,
                });
            }
        }
    }

    let node = super::client::load_node(&state, access.server.node_id).await?;
    let client = NodeClient::new(&state, node).await.ok();
    let mut removed = 0;
    for backup in &doomed {
        if let Some(client) = &client {
            if let Err(err) = client.delete_backup(access.server.uuid, backup.uuid).await {
                tracing::warn!(backup = %backup.uuid, error = %err, "node backup delete failed; removing record");
            }
        }
        if sqlx::query("delete from backups where id = $1")
            .bind(backup.id)
            .execute(&state.db)
            .await
            .is_ok()
        {
            removed += 1;
        }
    }

    let kept = completed.len() as i64 - removed as i64;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "backup_policy:pruned",
        json!({ "removed": removed, "kept": kept }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(
        json!({ "removed": removed, "kept": kept }),
    )))
}

// ---------------------------------------------------------------------------
// Webhooks
// ---------------------------------------------------------------------------

#[derive(Debug, FromRow)]
struct Webhook {
    id: Uuid,
    #[allow(dead_code)]
    server_id: Uuid,
    url: String,
    secret: String,
    events: Vec<String>,
    enabled: bool,
    last_status: Option<i32>,
    last_error: String,
    last_delivered_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

fn webhook_json(webhook: &Webhook) -> Value {
    json!({
        "id": webhook.id,
        "url": webhook.url,
        "events": webhook.events,
        "enabled": webhook.enabled,
        "has_secret": !webhook.secret.is_empty(),
        "last_status": webhook.last_status,
        "last_error": webhook.last_error,
        "last_delivered_at": webhook.last_delivered_at,
        "created_at": webhook.created_at,
    })
}

async fn load_webhook(state: &AppState, server_id: Uuid, id: &str) -> ApiResult<Webhook> {
    let id = helpers::parse_uuid(id, "webhook")?;
    sqlx::query_as::<_, Webhook>(
        "select id, server_id, url, secret, events, enabled, last_status, last_error,
                last_delivered_at, created_at
         from server_webhooks where id = $1 and server_id = $2",
    )
    .bind(id)
    .bind(server_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("webhook not found"))
}

async fn list_webhooks(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("webhook.read")).await?;
    let webhooks = sqlx::query_as::<_, Webhook>(
        "select id, server_id, url, secret, events, enabled, last_status, last_error,
                last_delivered_at, created_at
         from server_webhooks where server_id = $1 order by created_at",
    )
    .bind(access.server.id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(helpers::ok(
        webhooks.iter().map(webhook_json).collect::<Vec<_>>(),
    )))
}

fn validate_webhook_url(url: &str) -> ApiResult<String> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.len() > 4000 {
        return Err(ApiError::validation("url must be 1-4000 characters"));
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| ApiError::validation("url must be a valid http(s) URL"))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(ApiError::validation("url must be a valid http(s) URL"));
    }
    Ok(trimmed.to_string())
}

fn validate_events(events: &[String]) -> ApiResult<Vec<String>> {
    let mut cleaned: Vec<String> = Vec::new();
    for event in events {
        let event = event.trim().to_lowercase();
        if !WEBHOOK_EVENTS.contains(&event.as_str()) {
            return Err(ApiError::validation(format!(
                "unknown webhook event {event}; use {}",
                WEBHOOK_EVENTS.join(", ")
            )));
        }
        if !cleaned.contains(&event) {
            cleaned.push(event);
        }
    }
    if cleaned.is_empty() {
        cleaned.push("power".into());
    }
    Ok(cleaned)
}

#[derive(Deserialize)]
struct WebhookRequest {
    url: String,
    #[serde(default)]
    events: Vec<String>,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    secret: Option<String>,
}

async fn create_webhook(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<WebhookRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let access = require_server(&state, &auth.user, &uuid, Some("webhook.update")).await?;
    let url = validate_webhook_url(&request.url)?;
    let events = validate_events(&request.events)?;
    let secret = match request.secret.map(|value| value.trim().to_string()) {
        Some(value) if !value.is_empty() => {
            if value.len() < 8 || value.len() > 200 {
                return Err(ApiError::validation(
                    "secret must be between 8 and 200 characters",
                ));
            }
            value
        }
        _ => random_hex(16),
    };
    let encrypted = state.encryptor.encrypt(&secret)?;
    let webhook = sqlx::query_as::<_, Webhook>(
        "insert into server_webhooks (server_id, url, secret, events, enabled)
         values ($1, $2, $3, $4, $5)
         returning id, server_id, url, secret, events, enabled, last_status, last_error,
                   last_delivered_at, created_at",
    )
    .bind(access.server.id)
    .bind(&url)
    .bind(&encrypted)
    .bind(&events)
    .bind(request.enabled.unwrap_or(true))
    .fetch_one(&state.db)
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "webhook:created",
        json!({ "url": webhook.url, "events": webhook.events }),
        &ip,
    )
    .await;

    let mut data = webhook_json(&webhook);
    if let Some(object) = data.as_object_mut() {
        object.insert("secret".into(), json!(secret));
    }
    Ok((StatusCode::CREATED, Json(helpers::ok(data))))
}

async fn update_webhook(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, webhook)): Path<(String, String)>,
    headers: HeaderMap,
    Json(request): Json<WebhookRequest>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("webhook.update")).await?;
    let existing = load_webhook(&state, access.server.id, &webhook).await?;
    let url = validate_webhook_url(&request.url)?;
    let events = validate_events(&request.events)?;
    let encrypted = match request.secret.map(|value| value.trim().to_string()) {
        Some(value) if !value.is_empty() => {
            if value.len() < 8 || value.len() > 200 {
                return Err(ApiError::validation(
                    "secret must be between 8 and 200 characters",
                ));
            }
            Some(state.encryptor.encrypt(&value)?)
        }
        _ => None,
    };
    let updated = sqlx::query_as::<_, Webhook>(
        "update server_webhooks
         set url = $1, events = $2, enabled = $3, secret = coalesce($4, secret), updated_at = now()
         where id = $5
         returning id, server_id, url, secret, events, enabled, last_status, last_error,
                   last_delivered_at, created_at",
    )
    .bind(&url)
    .bind(&events)
    .bind(request.enabled.unwrap_or(existing.enabled))
    .bind(encrypted)
    .bind(existing.id)
    .fetch_one(&state.db)
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "webhook:updated",
        json!({ "url": updated.url, "enabled": updated.enabled }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(webhook_json(&updated))))
}

async fn delete_webhook(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, webhook)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("webhook.update")).await?;
    let existing = load_webhook(&state, access.server.id, &webhook).await?;
    sqlx::query("delete from server_webhooks where id = $1")
        .bind(existing.id)
        .execute(&state.db)
        .await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "webhook:deleted",
        json!({ "url": existing.url }),
        &ip,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

struct DeliveryOutcome {
    status: Option<i32>,
    error: String,
}

async fn deliver(
    state: &AppState,
    webhook_id: Uuid,
    server_id: Uuid,
    url: &str,
    secret: &str,
    event: &str,
    payload: &Value,
) -> DeliveryOutcome {
    let body_value = json!({
        "event": event,
        "server": payload.get("server").cloned().unwrap_or(Value::Null),
        "data": payload.get("data").cloned().unwrap_or(Value::Null),
        "timestamp": Utc::now().to_rfc3339(),
    });
    let body = body_value.to_string();
    let signature = sha256_hex(format!("{secret}{body}").as_bytes());
    let started = std::time::Instant::now();

    let response = state
        .http
        .post(url)
        .timeout(Duration::from_secs(10))
        .header("content-type", "application/json")
        .header("x-blooming-event", event)
        .header("x-blooming-signature", signature)
        .body(body)
        .send()
        .await;
    let duration_ms = started.elapsed().as_millis().min(i32::MAX as u128) as i32;

    let outcome = match response {
        Ok(response) => {
            let status = response.status();
            if status.is_success() {
                DeliveryOutcome {
                    status: Some(status.as_u16() as i32),
                    error: String::new(),
                }
            } else {
                DeliveryOutcome {
                    status: Some(status.as_u16() as i32),
                    error: format!("endpoint answered {}", status.as_u16()),
                }
            }
        }
        Err(err) => DeliveryOutcome {
            status: None,
            error: err.to_string().chars().take(300).collect(),
        },
    };

    let _ = sqlx::query(
        "update server_webhooks
         set last_status = $1, last_error = $2, last_delivered_at = now()
         where id = $3",
    )
    .bind(outcome.status)
    .bind(&outcome.error)
    .bind(webhook_id)
    .execute(&state.db)
    .await;

    let _ = sqlx::query(
        "insert into server_webhook_deliveries
            (webhook_id, server_id, event, payload, status, error, duration_ms)
         values ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(webhook_id)
    .bind(server_id)
    .bind(event)
    .bind(&body_value)
    .bind(outcome.status)
    .bind(&outcome.error)
    .bind(duration_ms)
    .execute(&state.db)
    .await;

    outcome
}

async fn test_webhook(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, webhook)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("webhook.update")).await?;
    let hook = load_webhook(&state, access.server.id, &webhook).await?;
    let secret = if hook.secret.is_empty() {
        String::new()
    } else {
        state.encryptor.decrypt(&hook.secret).unwrap_or_default()
    };
    let payload = json!({
        "server": { "uuid": access.server.uuid, "name": access.server.name },
        "data": { "message": "This is a Blooming webhook test delivery." },
    });
    let outcome = deliver(
        &state,
        hook.id,
        access.server.id,
        &hook.url,
        &secret,
        "test",
        &payload,
    )
    .await;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "webhook:tested",
        json!({ "url": hook.url, "status": outcome.status, "error": outcome.error }),
        &ip,
    )
    .await;

    Ok(Json(helpers::ok(json!({
        "ok": outcome.status.map(|status| (200..300).contains(&status)).unwrap_or(false),
        "status": outcome.status,
        "error": outcome.error,
    }))))
}

#[derive(Debug, FromRow, serde::Serialize)]
struct DeliveryRow {
    id: i64,
    event: String,
    status: Option<i32>,
    error: String,
    duration_ms: i32,
    delivered_at: DateTime<Utc>,
}

async fn list_deliveries(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, webhook)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("webhook.read")).await?;
    let hook = load_webhook(&state, access.server.id, &webhook).await?;
    let rows = sqlx::query_as::<_, DeliveryRow>(
        "select id, event, status, error, duration_ms, delivered_at
         from server_webhook_deliveries
         where webhook_id = $1 and server_id = $2
         order by delivered_at desc, id desc
         limit 50",
    )
    .bind(hook.id)
    .bind(access.server.id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(helpers::ok(rows)))
}

async fn redeliver(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, webhook, delivery)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("webhook.update")).await?;
    let hook = load_webhook(&state, access.server.id, &webhook).await?;
    let delivery_id: i64 = delivery
        .parse()
        .map_err(|_| ApiError::validation("delivery is not a valid id"))?;
    let stored = sqlx::query_as::<_, (String, Value)>(
        "select event, payload from server_webhook_deliveries
         where id = $1 and webhook_id = $2 and server_id = $3",
    )
    .bind(delivery_id)
    .bind(hook.id)
    .bind(access.server.id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("delivery not found"))?;
    let (event, payload) = stored;
    let secret = if hook.secret.is_empty() {
        String::new()
    } else {
        state.encryptor.decrypt(&hook.secret).unwrap_or_default()
    };
    let outcome = deliver(
        &state,
        hook.id,
        access.server.id,
        &hook.url,
        &secret,
        &event,
        &payload,
    )
    .await;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "webhook:redelivered",
        json!({ "url": hook.url, "event": event, "status": outcome.status, "error": outcome.error }),
        &ip,
    )
    .await;

    Ok(Json(helpers::ok(json!({
        "ok": outcome.status.map(|status| (200..300).contains(&status)).unwrap_or(false),
        "status": outcome.status,
        "error": outcome.error,
    }))))
}

/// Sends an event to every enabled webhook subscribed to it. Delivery happens
/// in detached tasks so a slow endpoint never delays a panel request.
pub async fn dispatch(state: &AppState, server_id: Uuid, event: &str, payload: Value) {
    let hooks = sqlx::query_as::<_, Webhook>(
        "select id, server_id, url, secret, events, enabled, last_status, last_error,
                last_delivered_at, created_at
         from server_webhooks
         where server_id = $1 and enabled = true and $2 = any(events)",
    )
    .bind(server_id)
    .bind(event)
    .fetch_all(&state.db)
    .await;

    let hooks = match hooks {
        Ok(hooks) => hooks,
        Err(err) => {
            tracing::warn!(error = %err, event, "unable to load webhooks");
            return;
        }
    };

    for hook in hooks {
        let state = state.clone();
        let secret = state.encryptor.decrypt(&hook.secret).unwrap_or_default();
        let payload = payload.clone();
        let event = event.to_string();
        tokio::spawn(async move {
            let outcome = deliver(
                &state, hook.id, server_id, &hook.url, &secret, &event, &payload,
            )
            .await;
            if !outcome.error.is_empty() {
                tracing::warn!(webhook = %hook.id, url = %hook.url, error = %outcome.error, "webhook delivery failed");
            }
        });
    }
}

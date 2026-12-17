//! Server startup configuration snapshot export and import.

use std::collections::{BTreeMap, HashSet};

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::access::require_server;
use crate::auth::AuthedUser;
use crate::daemon;
use crate::eggs::{self, RenderContext};
use crate::error::{ApiError, ApiResult};
use crate::helpers;
use crate::models::ServerVariable;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/client/servers/{uuid}/startup/snapshot",
        get(export_snapshot).put(import_snapshot),
    )
}

async fn load_variables(state: &AppState, server_id: uuid::Uuid) -> ApiResult<Vec<ServerVariable>> {
    Ok(sqlx::query_as::<_, ServerVariable>(
        "select id, server_id, env_variable, name, description, value, default_value,
                user_viewable, user_editable, rules, sort
         from server_variables where server_id = $1 order by sort, env_variable",
    )
    .bind(server_id)
    .fetch_all(&state.db)
    .await?)
}

async fn export_snapshot(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("startup.read")).await?;
    let egg = daemon::fetch_egg(&state, access.server.egg_id).await?;
    let variables = load_variables(&state, access.server.id).await?;

    let mut environment = BTreeMap::new();
    for variable in &variables {
        if variable.user_viewable {
            environment.insert(variable.env_variable.clone(), variable.value.clone());
        }
    }

    Ok(Json(helpers::ok(json!({
        "version": 1,
        "exported_at": Utc::now().to_rfc3339(),
        "server": {
            "name": access.server.name,
            "uuid_short": access.server.uuid_short,
        },
        "egg": { "name": egg.name },
        "startup": access.server.startup,
        "image": access.server.image,
        "environment": environment,
    }))))
}

#[derive(Deserialize)]
struct SnapshotRequest {
    #[serde(default)]
    version: Option<i64>,
    #[serde(default)]
    environment: Value,
    #[serde(default)]
    image: Option<String>,
}

async fn import_snapshot(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<SnapshotRequest>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("startup.update")).await?;
    if access.server.suspended {
        return Err(ApiError::conflict("server is suspended"));
    }
    if access.server.status == "installing" || access.server.install_status != "success" {
        return Err(ApiError::conflict("server is still installing"));
    }
    if let Some(version) = request.version {
        if version != 1 {
            return Err(ApiError::validation(format!(
                "unsupported snapshot version {version}; only version 1 is supported"
            )));
        }
    }
    let Some(incoming) = request.environment.as_object() else {
        return Err(ApiError::validation("environment must be an object"));
    };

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

    let mut unknown: Vec<String> = Vec::new();
    let mut locked: Vec<String> = Vec::new();
    let mut invalid: Vec<String> = Vec::new();
    let mut snapshot_values: BTreeMap<String, String> = BTreeMap::new();
    for (key, raw) in incoming {
        let Some(value) = raw.as_str() else {
            invalid.push(key.clone());
            continue;
        };
        if !values.contains_key(key) {
            unknown.push(key.clone());
            continue;
        }
        if !editable.contains(key) {
            // A snapshot exported from this server contains viewable but
            // read-only variables too. Accept them when they are unchanged.
            if values.get(key).map(String::as_str) != Some(value) {
                locked.push(key.clone());
            }
            continue;
        }
        if value.len() > 4096 {
            return Err(ApiError::validation(format!("{key} is too long")));
        }
        snapshot_values.insert(key.clone(), value.to_string());
    }
    if !unknown.is_empty() {
        unknown.sort();
        return Err(ApiError::validation(format!(
            "snapshot contains unknown variables: {}",
            unknown.join(", ")
        )));
    }
    if !locked.is_empty() {
        locked.sort();
        return Err(ApiError::validation(format!(
            "snapshot changes variables that are not user editable: {}",
            locked.join(", ")
        )));
    }
    if !invalid.is_empty() {
        invalid.sort();
        return Err(ApiError::validation(format!(
            "snapshot values must be strings for variables: {}",
            invalid.join(", ")
        )));
    }

    let mut changed: Vec<String> = Vec::new();
    for (key, value) in snapshot_values {
        if values.get(&key) != Some(&value) {
            changed.push(key.clone());
        }
        values.insert(key, value);
    }
    changed.sort();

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
    let image = match request.image.as_deref().map(str::trim) {
        Some(image) if !image.is_empty() => {
            if !images.values().any(|candidate| candidate == image) {
                return Err(ApiError::validation(
                    "image must be one of the egg's docker images",
                ));
            }
            image.to_string()
        }
        _ => access.server.image.clone(),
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

    let mut meta = json!({ "node_sync": "ok" });
    let mut updated = access.server.clone();
    updated.startup = startup.clone();
    updated.image = image.clone();
    updated.environment = environment;
    if let Err(err) = daemon::push_server(&state, &updated).await {
        tracing::warn!(server = %updated.uuid, error = %err, "snapshot imported but node sync failed");
        meta = json!({ "node_sync": err.detail });
    }

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "startup:snapshot_imported",
        json!({ "changed": changed, "image": image }),
        &ip,
    )
    .await;

    Ok(Json(json!({
        "data": { "startup": startup, "image": image, "changed": changed },
        "meta": meta,
    })))
}

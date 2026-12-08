use std::collections::{BTreeMap, HashSet};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use rand::Rng;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::access::{load_server, require_server};
use crate::auth::AuthedUser;
use crate::daemon::{self, NodeClient};
use crate::eggs::{self, EggVariable, RenderContext};
use crate::error::{ApiError, ApiResult};
use crate::helpers::{self, page_params};
use crate::jobs;
use crate::models::{
    Allocation, Egg, Node, Server, ServerSummary, ServerVariable, User, SERVER_SUMMARY_COLUMNS,
};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/servers", get(list).post(create))
        .route("/admin/servers/bulk/power", post(bulk_power))
        .route("/admin/servers/bulk/suspend", post(bulk_suspend))
        .route("/admin/servers/bulk/unsuspend", post(bulk_unsuspend))
        .route("/admin/servers/bulk/delete", post(bulk_delete))
        .route(
            "/admin/servers/{uuid}",
            get(detail).patch(update).delete(remove),
        )
        .route("/admin/servers/{uuid}/suspend", post(suspend))
        .route("/admin/servers/{uuid}/unsuspend", post(unsuspend))
        .route("/admin/servers/{uuid}/reinstall", post(reinstall))
        .route("/admin/servers/{uuid}/clone", post(clone_server))
        .route("/admin/servers/{uuid}/transfer", post(transfer))
        .route("/admin/servers/{uuid}/sync", post(sync))
        .route("/admin/servers/{uuid}/install-log", get(install_log))
}

#[derive(Deserialize)]
pub struct ServerQuery {
    pub page: Option<i64>,
    pub per_page: Option<i64>,
    pub search: Option<String>,
    pub node_id: Option<Uuid>,
    pub owner_id: Option<Uuid>,
    pub status: Option<String>,
}

async fn list(
    State(state): State<AppState>,
    auth: AuthedUser,
    Query(query): Query<ServerQuery>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let (page, per_page, offset) = page_params(query.page, query.per_page);
    let search = format!("%{}%", query.search.unwrap_or_default().trim());
    let status = query.status.unwrap_or_default();

    let total: i64 = sqlx::query_scalar(
        "select count(*) from servers s join users u on u.id = s.owner_id
         where (s.name ilike $1 or s.uuid::text ilike $1 or u.email ilike $1 or u.username ilike $1)
           and ($2::uuid is null or s.node_id = $2)
           and ($3::uuid is null or s.owner_id = $3)
           and ($4 = '' or s.status = $4)",
    )
    .bind(&search)
    .bind(query.node_id)
    .bind(query.owner_id)
    .bind(&status)
    .fetch_one(&state.db)
    .await?;

    let rows = sqlx::query_as::<_, ServerSummary>(&format!(
        "select {SERVER_SUMMARY_COLUMNS}
         from servers s
         join users u on u.id = s.owner_id
         join nodes n on n.id = s.node_id
         join eggs e on e.id = s.egg_id
         join allocations a on a.id = s.allocation_id
         where (s.name ilike $1 or s.uuid::text ilike $1 or u.email ilike $1 or u.username ilike $1)
           and ($2::uuid is null or s.node_id = $2)
           and ($3::uuid is null or s.owner_id = $3)
           and ($4 = '' or s.status = $4)
         order by s.created_at desc limit $5 offset $6"
    ))
    .bind(&search)
    .bind(query.node_id)
    .bind(query.owner_id)
    .bind(&status)
    .bind(per_page)
    .bind(offset)
    .fetch_all(&state.db)
    .await?;

    let data: Vec<Value> = rows.iter().map(super::client::summary_json).collect();
    Ok(Json(helpers::collection(data, total, page, per_page)))
}

#[derive(Deserialize)]
pub struct BulkPowerRequest {
    pub action: String,
    pub uuids: Vec<Uuid>,
}

/// Starts, stops, restarts or kills several servers in one audited action.
/// Partial failures are returned per server instead of failing the whole batch.
async fn bulk_power(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<BulkPowerRequest>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let action = request.action.trim().to_lowercase();
    if !matches!(action.as_str(), "start" | "stop" | "restart" | "kill") {
        return Err(ApiError::validation(
            "action must be start, stop, restart or kill",
        ));
    }

    let mut seen = HashSet::new();
    let uuids: Vec<Uuid> = request
        .uuids
        .into_iter()
        .filter(|uuid| seen.insert(*uuid))
        .collect();
    if uuids.is_empty() {
        return Err(ApiError::validation("select at least one server"));
    }
    if uuids.len() > 50 {
        return Err(ApiError::validation(
            "bulk power is limited to 50 servers per request",
        ));
    }

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    let optimistic = match action.as_str() {
        "start" | "restart" => "starting",
        "stop" => "stopping",
        "kill" => "offline",
        _ => "offline",
    };
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();

    for uuid in uuids {
        let server_id =
            match sqlx::query_scalar::<_, Uuid>("select id from servers where uuid = $1")
                .bind(uuid)
                .fetch_optional(&state.db)
                .await
            {
                Ok(Some(server_id)) => server_id,
                Ok(None) => {
                    failed.push(json!({ "uuid": uuid, "error": "server not found" }));
                    continue;
                }
                Err(err) => {
                    failed.push(json!({ "uuid": uuid, "error": err.to_string() }));
                    continue;
                }
            };
        let server = match super::client::load_server_full(&state, server_id).await {
            Ok(server) => server,
            Err(err) => {
                failed.push(json!({ "uuid": uuid, "error": err.detail }));
                continue;
            }
        };
        if server.suspended || server.install_status != "success" {
            failed.push(json!({
                "uuid": server.uuid,
                "name": server.name,
                "error": if server.suspended {
                    "server is suspended"
                } else {
                    "server installation has not completed"
                }
            }));
            continue;
        }

        let node = match super::client::load_node(&state, server.node_id).await {
            Ok(node) => node,
            Err(err) => {
                failed
                    .push(json!({ "uuid": server.uuid, "name": server.name, "error": err.detail }));
                continue;
            }
        };
        if node.maintenance {
            failed.push(json!({
                "uuid": server.uuid,
                "name": server.name,
                "error": "node is in maintenance mode"
            }));
            continue;
        }

        let client = match NodeClient::new(&state, node).await {
            Ok(client) => client,
            Err(err) => {
                failed
                    .push(json!({ "uuid": server.uuid, "name": server.name, "error": err.detail }));
                continue;
            }
        };
        if let Err(err) = client.power(server.uuid, &action).await {
            failed.push(json!({ "uuid": server.uuid, "name": server.name, "error": err.detail }));
            continue;
        }

        sqlx::query("update servers set status = $1, updated_at = now() where id = $2")
            .bind(optimistic)
            .bind(server.id)
            .execute(&state.db)
            .await?;
        if action == "start" || action == "restart" {
            sqlx::query("update servers set last_started_at = now() where id = $1")
                .bind(server.id)
                .execute(&state.db)
                .await?;
        }
        helpers::activity(
            &state.db,
            server.id,
            Some(auth.user.id),
            "server:power",
            json!({ "action": action, "source": "bulk" }),
            &ip,
        )
        .await;
        succeeded.push(json!({
            "uuid": server.uuid,
            "name": server.name,
            "status": optimistic
        }));
    }

    helpers::audit(
        &state.db,
        Some(&auth.user),
        "server.bulk_power",
        "fleet",
        "bulk",
        json!({
            "action": action,
            "succeeded": succeeded.len(),
            "failed": failed.len()
        }),
        &ip,
    )
    .await;

    Ok(Json(helpers::ok(json!({
        "action": action,
        "succeeded": succeeded,
        "failed": failed,
        "requested": succeeded.len() + failed.len()
    }))))
}

async fn detail(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let server = load_server(&state, &uuid).await?;
    let summary = super::client::load_summary(&state, server.id).await?;
    let egg = daemon::fetch_egg(&state, server.egg_id).await?;
    let variables = sqlx::query_as::<_, ServerVariable>(
        "select id, server_id, env_variable, name, description, value, default_value,
                user_viewable, user_editable, rules, sort
         from server_variables where server_id = $1 order by sort, env_variable",
    )
    .bind(server.id)
    .fetch_all(&state.db)
    .await?;
    let allocations = sqlx::query_as::<_, Allocation>(
        "select id, node_id, ip, port, alias, server_id, created_at
         from allocations where server_id = $1 order by port",
    )
    .bind(server.id)
    .fetch_all(&state.db)
    .await?;

    let mut value = super::client::summary_json(&summary);
    if let Some(map) = value.as_object_mut() {
        map.insert(
            "permissions".into(),
            json!(crate::models::ServerPermissions::all().0),
        );
        map.insert("install_log".into(), json!(server.install_log));
        map.insert("container_id".into(), json!(server.container_id));
        map.insert("transfer_status".into(), json!(server.transfer_status));
        map.insert("environment".into(), server.environment.clone());
        map.insert(
            "variables".into(),
            json!(variables
                .iter()
                .map(|variable| json!({
                    "id": variable.id,
                    "env_variable": variable.env_variable,
                    "name": variable.name,
                    "description": variable.description,
                    "value": variable.value,
                    "default_value": variable.default_value,
                    "user_viewable": variable.user_viewable,
                    "user_editable": variable.user_editable,
                    "rules": variable.rules,
                }))
                .collect::<Vec<_>>()),
        );
        map.insert(
            "allocations".into(),
            json!(allocations
                .iter()
                .map(|allocation| json!({
                    "id": allocation.id,
                    "ip": allocation.ip,
                    "port": allocation.port,
                    "alias": allocation.alias,
                    "primary": allocation.id == server.allocation_id,
                }))
                .collect::<Vec<_>>()),
        );
        map.insert(
            "egg".into(),
            json!({
                "id": egg.id,
                "name": egg.name,
                "description": egg.description,
                "author": egg.author,
                "docker_images": eggs::docker_images(&egg),
            }),
        );
        map.insert("startup".into(), json!(server.startup));
        map.insert("image".into(), json!(server.image));
    }
    Ok(Json(helpers::ok(value)))
}

#[derive(Deserialize)]
pub struct CreateServer {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub owner_id: Uuid,
    pub node_id: Uuid,
    pub egg_id: Uuid,
    #[serde(default)]
    pub allocation_id: Option<Uuid>,
    pub memory_mb: i32,
    #[serde(default)]
    pub swap_mb: i32,
    pub disk_mb: i32,
    #[serde(default = "default_cpu")]
    pub cpu_percent: i32,
    #[serde(default = "default_io")]
    pub io_weight: i32,
    #[serde(default = "default_pids")]
    pub pids_limit: i32,
    #[serde(default)]
    pub oom_disabled: bool,
    #[serde(default = "default_backups")]
    pub backup_limit: i32,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
}

fn default_cpu() -> i32 {
    100
}
fn default_io() -> i32 {
    500
}
fn default_pids() -> i32 {
    256
}
fn default_backups() -> i32 {
    3
}

async fn create(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<CreateServer>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    auth.require_admin()?;
    let summary = create_config(&state, &auth, &headers, request).await?;
    Ok((StatusCode::ACCEPTED, Json(helpers::ok(summary))))
}

async fn create_config(
    state: &AppState,
    auth: &AuthedUser,
    headers: &HeaderMap,
    request: CreateServer,
) -> ApiResult<Value> {
    let name = helpers::validate_name(&request.name, "name", 1, 100)?;
    if request.description.len() > 1000 {
        return Err(ApiError::validation(
            "description must be 1000 characters or fewer",
        ));
    }
    helpers::validate_limits(
        request.memory_mb,
        request.disk_mb,
        request.cpu_percent,
        request.swap_mb,
    )?;
    if !(1..=1000).contains(&request.io_weight) {
        return Err(ApiError::validation("io_weight must be between 1 and 1000"));
    }
    if !(10..=10000).contains(&request.pids_limit) {
        return Err(ApiError::validation(
            "pids_limit must be between 10 and 10000",
        ));
    }
    if !(0..=100).contains(&request.backup_limit) {
        return Err(ApiError::validation(
            "backup_limit must be between 0 and 100",
        ));
    }

    let owner = sqlx::query_as::<_, User>(
        "select id, uuid, username, email, name_first, name_last, password_hash, is_admin,
                root_admin, suspended, server_limit, memory_limit_mb, disk_limit_mb, cpu_limit,
                created_at, updated_at
         from users where id = $1",
    )
    .bind(request.owner_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::validation("owner does not exist"))?;
    if owner.suspended {
        return Err(ApiError::validation("owner account is suspended"));
    }

    let node = super::client::load_node(state, request.node_id).await?;
    if node.maintenance {
        return Err(ApiError::conflict("node is in maintenance mode"));
    }
    let egg = daemon::fetch_egg(state, request.egg_id).await?;
    let images = eggs::docker_images(&egg);
    let image = match request.image.clone() {
        Some(image) if !image.trim().is_empty() => {
            if !images.values().any(|candidate| candidate == &image) {
                return Err(ApiError::validation(
                    "image must be one of the egg's docker images",
                ));
            }
            image
        }
        _ => images
            .values()
            .next()
            .cloned()
            .ok_or_else(|| ApiError::validation("egg defines no docker images"))?,
    };

    // User quotas.
    let (owned, owned_memory, owned_disk, owned_cpu) = sqlx::query_as::<_, (i64, i64, i64, i64)>(
        "select count(*), coalesce(sum(memory_mb), 0)::bigint, coalesce(sum(disk_mb), 0)::bigint,
                coalesce(sum(cpu_percent), 0)::bigint
         from servers where owner_id = $1",
    )
    .bind(owner.id)
    .fetch_one(&state.db)
    .await?;
    if owned >= owner.server_limit as i64 {
        return Err(ApiError::conflict(format!(
            "{} has reached the server limit of {}",
            owner.username, owner.server_limit
        )));
    }
    if owner
        .memory_limit_mb
        .map(|limit| owned_memory + request.memory_mb as i64 > limit as i64)
        .unwrap_or(false)
    {
        return Err(ApiError::conflict("owner memory limit would be exceeded"));
    }
    if owner
        .disk_limit_mb
        .map(|limit| owned_disk + request.disk_mb as i64 > limit as i64)
        .unwrap_or(false)
    {
        return Err(ApiError::conflict("owner disk limit would be exceeded"));
    }
    if owner
        .cpu_limit
        .map(|limit| owned_cpu + request.cpu_percent as i64 > limit as i64)
        .unwrap_or(false)
    {
        return Err(ApiError::conflict("owner CPU limit would be exceeded"));
    }

    // Node capacity.
    let (node_memory, node_disk, node_cpu) = sqlx::query_as::<_, (i64, i64, i64)>(
        "select coalesce(sum(memory_mb), 0)::bigint, coalesce(sum(disk_mb), 0)::bigint,
                coalesce(sum(cpu_percent), 0)::bigint
         from servers where node_id = $1",
    )
    .bind(node.id)
    .fetch_one(&state.db)
    .await?;
    if node_memory + request.memory_mb as i64 > node.memory_mb {
        return Err(ApiError::conflict(
            "node does not have enough memory capacity",
        ));
    }
    if node_disk + request.disk_mb as i64 > node.disk_mb {
        return Err(ApiError::conflict(
            "node does not have enough disk capacity",
        ));
    }
    let node_cpu_limit = (node.cpu_cores as i64) * 100;
    if node_cpu + request.cpu_percent as i64 > node_cpu_limit {
        return Err(ApiError::conflict("node does not have enough CPU capacity"));
    }

    let allocation = match request.allocation_id {
        Some(id) => sqlx::query_as::<_, Allocation>(
            "select id, node_id, ip, port, alias, server_id, created_at
             from allocations where id = $1 and node_id = $2 and server_id is null",
        )
        .bind(id)
        .bind(node.id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::validation("allocation is not free on this node"))?,
        None => sqlx::query_as::<_, Allocation>(
            "select id, node_id, ip, port, alias, server_id, created_at
             from allocations where node_id = $1 and server_id is null
             order by port limit 1",
        )
        .bind(node.id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::conflict("node has no free allocations"))?,
    };

    let variables = egg_variables(&egg);
    let mut values: BTreeMap<String, String> = variables
        .iter()
        .map(|variable| {
            (
                variable.env_variable.clone(),
                variable.default_value.clone(),
            )
        })
        .collect();
    for (key, value) in &request.environment {
        if !values.contains_key(key) {
            return Err(ApiError::validation(format!(
                "unknown environment variable {key}"
            )));
        }
        if value.len() > 4096 {
            return Err(ApiError::validation(format!("{key} is too long")));
        }
        values.insert(key.clone(), value.clone());
    }
    values.insert("SERVER_PORT".into(), allocation.port.to_string());
    values.insert("SERVER_IP".into(), allocation.ip.clone());
    values.insert("SERVER_MEMORY".into(), request.memory_mb.to_string());
    values.insert("SERVER_DISK".into(), request.disk_mb.to_string());

    let empty_required: Vec<String> = variables
        .iter()
        .filter(|variable| {
            variable.rules.contains("required")
                && values
                    .get(&variable.env_variable)
                    .map(|value| value.trim().is_empty())
                    .unwrap_or(true)
        })
        .map(|variable| variable.env_variable.clone())
        .collect();
    if !empty_required.is_empty() {
        return Err(ApiError::validation(format!(
            "required variables cannot be empty: {}",
            empty_required.join(", ")
        )));
    }

    let ctx = RenderContext {
        environment: &values,
        port: allocation.port,
        ip: &allocation.ip,
        memory_mb: request.memory_mb,
        disk_mb: request.disk_mb,
        cpu_percent: request.cpu_percent,
    };
    let (startup, missing) = eggs::render(&egg.startup, &ctx);
    if !missing.is_empty() {
        return Err(ApiError::validation(format!(
            "startup command references undefined variables: {}",
            missing.join(", ")
        )));
    }

    let uuid_short = unique_short(state).await?;
    let environment = json!(values);

    let mut tx = state.db.begin().await?;
    let server = sqlx::query_as::<_, Server>(
        "insert into servers (uuid_short, name, description, owner_id, node_id, egg_id, allocation_id,
                              memory_mb, swap_mb, disk_mb, io_weight, cpu_percent, pids_limit,
                              oom_disabled, image, startup, environment, status, install_status,
                              backup_limit)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17,
                 'installing', 'pending', $18)
         returning id, uuid, uuid_short, name, description, owner_id, node_id, egg_id,
                   allocation_id, memory_mb, swap_mb, disk_mb, io_weight, cpu_percent,
                   cpu_pinning, pids_limit, oom_disabled, image, startup, environment,
                   status, suspended, install_status, install_log, container_id, backup_limit,
                   transfer_status, last_started_at, created_at, updated_at",
    )
    .bind(&uuid_short)
    .bind(&name)
    .bind(request.description.trim())
    .bind(owner.id)
    .bind(node.id)
    .bind(egg.id)
    .bind(allocation.id)
    .bind(request.memory_mb)
    .bind(request.swap_mb)
    .bind(request.disk_mb)
    .bind(request.io_weight)
    .bind(request.cpu_percent)
    .bind(request.pids_limit)
    .bind(request.oom_disabled)
    .bind(&image)
    .bind(&startup)
    .bind(&environment)
    .bind(request.backup_limit)
    .fetch_one(&mut *tx)
    .await?;

    for (sort, variable) in variables.iter().enumerate() {
        sqlx::query(
            "insert into server_variables (server_id, env_variable, name, description, value,
                                           default_value, user_viewable, user_editable, rules, sort)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(server.id)
        .bind(&variable.env_variable)
        .bind(&variable.name)
        .bind(&variable.description)
        .bind(
            values
                .get(&variable.env_variable)
                .cloned()
                .unwrap_or_default(),
        )
        .bind(&variable.default_value)
        .bind(variable.user_viewable)
        .bind(variable.user_editable)
        .bind(&variable.rules)
        .bind(sort as i32)
        .execute(&mut *tx)
        .await?;
    }

    sqlx::query("update allocations set server_id = $1 where id = $2")
        .bind(server.id)
        .bind(allocation.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    jobs::enqueue(state, "server:install", json!({ "server_id": server.id })).await?;

    let ip = helpers::client_ip(headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "server.created",
        "server",
        server.id,
        json!({ "name": server.name, "owner": owner.username, "node": node.name, "egg": egg.name }),
        &ip,
    )
    .await;
    helpers::activity(
        &state.db,
        server.id,
        Some(auth.user.id),
        "server:created",
        json!({ "node": node.name }),
        &ip,
    )
    .await;

    let summary = super::client::load_summary(state, server.id).await?;
    Ok(super::client::summary_json(&summary))
}

#[derive(Deserialize)]
pub struct CloneServer {
    #[serde(default)]
    pub name: Option<String>,
}

async fn clone_server(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<CloneServer>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    auth.require_admin()?;
    let source = load_server(&state, &uuid).await?;
    let allocation = sqlx::query_as::<_, Allocation>(
        "select id, node_id, ip, port, alias, server_id, created_at
         from allocations where node_id = $1 and server_id is null
         order by port limit 1",
    )
    .bind(source.node_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::conflict("the source server's node has no free allocations"))?;

    let environment: BTreeMap<String, String> = source
        .environment
        .as_object()
        .map(|values| {
            values
                .iter()
                .filter(|(key, _)| {
                    !matches!(
                        key.as_str(),
                        "SERVER_PORT" | "SERVER_IP" | "SERVER_MEMORY" | "SERVER_DISK"
                    )
                })
                .filter_map(|(key, value)| {
                    value.as_str().map(|value| (key.clone(), value.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();

    let cloned = CreateServer {
        name: request
            .name
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| format!("{} copy", source.name)),
        description: source.description.clone(),
        owner_id: source.owner_id,
        node_id: source.node_id,
        egg_id: source.egg_id,
        allocation_id: Some(allocation.id),
        memory_mb: source.memory_mb,
        swap_mb: source.swap_mb,
        disk_mb: source.disk_mb,
        cpu_percent: source.cpu_percent,
        io_weight: source.io_weight,
        pids_limit: source.pids_limit,
        oom_disabled: source.oom_disabled,
        backup_limit: source.backup_limit,
        image: Some(source.image.clone()),
        environment,
    };

    let summary = create_config(&state, &auth, &headers, cloned).await?;
    let cloned_id = summary
        .get("uuid")
        .and_then(Value::as_str)
        .and_then(|value| Uuid::parse_str(value).ok());
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    if let Some(cloned_id) = cloned_id {
        helpers::audit(
            &state.db,
            Some(&auth.user),
            "server.cloned",
            "server",
            cloned_id,
            json!({ "source": source.uuid, "name": summary.get("name") }),
            &ip,
        )
        .await;
    }
    Ok((StatusCode::ACCEPTED, Json(helpers::ok(summary))))
}

fn egg_variables(egg: &Egg) -> Vec<EggVariable> {
    serde_json::from_value(egg.variables.clone()).unwrap_or_default()
}

async fn unique_short(state: &AppState) -> ApiResult<String> {
    for _ in 0..8 {
        let value = format!("{:08x}", rand::thread_rng().gen::<u32>());
        let exists: bool =
            sqlx::query_scalar("select exists(select 1 from servers where uuid_short = $1)")
                .bind(&value)
                .fetch_one(&state.db)
                .await?;
        if !exists {
            return Ok(value);
        }
    }
    Err(ApiError::internal(
        "unable to allocate a unique server identifier",
    ))
}

#[derive(Deserialize)]
pub struct UpdateServer {
    pub name: Option<String>,
    pub description: Option<String>,
    pub owner_id: Option<Uuid>,
    pub memory_mb: Option<i32>,
    pub swap_mb: Option<i32>,
    pub disk_mb: Option<i32>,
    pub cpu_percent: Option<i32>,
    pub io_weight: Option<i32>,
    pub pids_limit: Option<i32>,
    pub oom_disabled: Option<bool>,
    pub backup_limit: Option<i32>,
    pub image: Option<String>,
}

async fn update(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<UpdateServer>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let server = load_server(&state, &uuid).await?;
    let name = match request.name {
        Some(name) => helpers::validate_name(&name, "name", 1, 100)?,
        None => server.name.clone(),
    };
    let memory_mb = request.memory_mb.unwrap_or(server.memory_mb);
    let swap_mb = request.swap_mb.unwrap_or(server.swap_mb);
    let disk_mb = request.disk_mb.unwrap_or(server.disk_mb);
    let cpu_percent = request.cpu_percent.unwrap_or(server.cpu_percent);
    helpers::validate_limits(memory_mb, disk_mb, cpu_percent, swap_mb)?;

    let owner_id = request.owner_id.unwrap_or(server.owner_id);
    if owner_id != server.owner_id {
        let exists: bool = sqlx::query_scalar("select exists(select 1 from users where id = $1)")
            .bind(owner_id)
            .fetch_one(&state.db)
            .await?;
        if !exists {
            return Err(ApiError::validation("owner does not exist"));
        }
    }
    let image = match request.image {
        Some(image) => {
            let egg = daemon::fetch_egg(&state, server.egg_id).await?;
            if !eggs::docker_images(&egg)
                .values()
                .any(|candidate| candidate == &image)
            {
                return Err(ApiError::validation(
                    "image must be one of the egg's docker images",
                ));
            }
            image
        }
        None => server.image.clone(),
    };
    if let Some(limit) = request.backup_limit {
        if !(0..=100).contains(&limit) {
            return Err(ApiError::validation(
                "backup_limit must be between 0 and 100",
            ));
        }
    }
    if let Some(io) = request.io_weight {
        if !(1..=1000).contains(&io) {
            return Err(ApiError::validation("io_weight must be between 1 and 1000"));
        }
    }
    if let Some(pids) = request.pids_limit {
        if !(10..=10000).contains(&pids) {
            return Err(ApiError::validation(
                "pids_limit must be between 10 and 10000",
            ));
        }
    }

    let updated = sqlx::query_as::<_, Server>(
        "update servers set name = $1, description = $2, owner_id = $3, memory_mb = $4,
                swap_mb = $5, disk_mb = $6, cpu_percent = $7, io_weight = $8, pids_limit = $9,
                oom_disabled = $10, backup_limit = $11, image = $12, updated_at = now()
         where id = $13
         returning id, uuid, uuid_short, name, description, owner_id, node_id, egg_id,
                   allocation_id, memory_mb, swap_mb, disk_mb, io_weight, cpu_percent,
                   cpu_pinning, pids_limit, oom_disabled, image, startup, environment,
                   status, suspended, install_status, install_log, container_id, backup_limit,
                   transfer_status, last_started_at, created_at, updated_at",
    )
    .bind(&name)
    .bind(request.description.unwrap_or(server.description.clone()))
    .bind(owner_id)
    .bind(memory_mb)
    .bind(swap_mb)
    .bind(disk_mb)
    .bind(cpu_percent)
    .bind(request.io_weight.unwrap_or(server.io_weight))
    .bind(request.pids_limit.unwrap_or(server.pids_limit))
    .bind(request.oom_disabled.unwrap_or(server.oom_disabled))
    .bind(request.backup_limit.unwrap_or(server.backup_limit))
    .bind(&image)
    .bind(server.id)
    .fetch_one(&state.db)
    .await?;

    let mut meta = json!({ "node_sync": "ok" });
    if let Err(err) = daemon::push_server(&state, &updated).await {
        tracing::warn!(server = %updated.uuid, error = %err, "limits saved but node sync failed");
        meta = json!({ "node_sync": err.detail });
    }

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "server.updated",
        "server",
        updated.id,
        json!({ "name": updated.name }),
        &ip,
    )
    .await;
    helpers::activity(
        &state.db,
        updated.id,
        Some(auth.user.id),
        "server:build_updated",
        json!({
            "memory_mb": memory_mb, "disk_mb": disk_mb, "cpu_percent": cpu_percent
        }),
        &ip,
    )
    .await;

    let summary = super::client::load_summary(&state, updated.id).await?;
    Ok(Json(json!({
        "data": super::client::summary_json(&summary),
        "meta": meta,
    })))
}

async fn remove(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    auth.require_admin()?;
    let server = load_server(&state, &uuid).await?;
    if let Ok(node) = super::client::load_node(&state, server.node_id).await {
        if let Ok(client) = NodeClient::new(&state, node).await {
            if let Err(err) = client.delete_server(server.uuid, true).await {
                tracing::warn!(server = %server.uuid, error = %err, "node delete failed; removing database record");
            }
        }
    }
    sqlx::query("delete from servers where id = $1")
        .bind(server.id)
        .execute(&state.db)
        .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "server.deleted",
        "server",
        server.id,
        json!({ "name": server.name }),
        &ip,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct SuspendRequest {
    #[serde(default)]
    pub reason: Option<String>,
}

async fn suspend(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    request: Option<Json<SuspendRequest>>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let server = load_server(&state, &uuid).await?;
    if let Ok(node) = super::client::load_node(&state, server.node_id).await {
        if let Ok(client) = NodeClient::new(&state, node).await {
            let _ = client.power(server.uuid, "kill").await;
        }
    }
    let reason = request
        .and_then(|Json(body)| body.reason)
        .map(|reason| reason.trim().to_string())
        .filter(|reason| !reason.is_empty());
    if let Some(reason) = &reason {
        if reason.len() > 500 {
            return Err(ApiError::validation(
                "suspension reason must be 500 characters or fewer",
            ));
        }
    }
    sqlx::query("update servers set suspended = true, status = 'suspended', suspension_reason = $2, updated_at = now() where id = $1")
        .bind(server.id)
        .bind(&reason)
        .execute(&state.db)
        .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "server.suspended",
        "server",
        server.id,
        json!({ "name": server.name }),
        &ip,
    )
    .await;
    helpers::activity(
        &state.db,
        server.id,
        Some(auth.user.id),
        "server:suspended",
        json!({}),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(json!({ "suspended": true, "reason": reason }))))
}

async fn unsuspend(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let server = load_server(&state, &uuid).await?;
    sqlx::query("update servers set suspended = false, status = 'offline', suspension_reason = null, updated_at = now() where id = $1")
        .bind(server.id)
        .execute(&state.db)
        .await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "server.unsuspended",
        "server",
        server.id,
        json!({ "name": server.name }),
        &ip,
    )
    .await;
    helpers::activity(
        &state.db,
        server.id,
        Some(auth.user.id),
        "server:unsuspended",
        json!({}),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(json!({ "suspended": false }))))
}

async fn reinstall(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
) -> ApiResult<(StatusCode, Json<Value>)> {
    auth.require_admin()?;
    let server = load_server(&state, &uuid).await?;
    if server.install_status == "installing" || server.status == "installing" {
        return Err(ApiError::conflict("server is already installing"));
    }
    sqlx::query(
        "update servers set install_status = 'pending', status = 'installing', install_log = '',
                suspended = false, updated_at = now()
         where id = $1",
    )
    .bind(server.id)
    .execute(&state.db)
    .await?;
    jobs::enqueue(
        &state,
        "server:reinstall",
        json!({ "server_id": server.id }),
    )
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "server.reinstalled",
        "server",
        server.id,
        json!({ "name": server.name }),
        &ip,
    )
    .await;
    helpers::activity(
        &state.db,
        server.id,
        Some(auth.user.id),
        "server:reinstall_started",
        json!({}),
        &ip,
    )
    .await;
    Ok((
        StatusCode::ACCEPTED,
        Json(helpers::ok(json!({ "install_status": "pending" }))),
    ))
}

#[derive(Deserialize)]
pub struct TransferServer {
    pub node_id: Uuid,
    pub allocation_id: Uuid,
}

async fn transfer(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<TransferServer>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    auth.require_admin()?;
    let server = load_server(&state, &uuid).await?;
    if server.node_id == request.node_id {
        return Err(ApiError::validation("server is already on that node"));
    }
    if server.transfer_status.as_deref() == Some("running") {
        return Err(ApiError::conflict("a transfer is already running"));
    }
    let target = super::client::load_node(&state, request.node_id).await?;
    if target.maintenance {
        return Err(ApiError::conflict("target node is in maintenance mode"));
    }
    sqlx::query("select id from allocations where id = $1 and node_id = $2 and server_id is null")
        .bind(request.allocation_id)
        .bind(target.id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::validation("target allocation is not free on that node"))?;

    let (memory, disk) = sqlx::query_as::<_, (i64, i64)>(
        "select coalesce(sum(memory_mb), 0)::bigint, coalesce(sum(disk_mb), 0)::bigint
         from servers where node_id = $1",
    )
    .bind(target.id)
    .fetch_one(&state.db)
    .await?;
    if memory + server.memory_mb as i64 > target.memory_mb
        || disk + server.disk_mb as i64 > target.disk_mb
    {
        return Err(ApiError::conflict(
            "target node does not have enough capacity",
        ));
    }

    sqlx::query("update servers set transfer_status = 'queued', updated_at = now() where id = $1")
        .bind(server.id)
        .execute(&state.db)
        .await?;
    jobs::enqueue(
        &state,
        "server:transfer",
        json!({
            "server_id": server.id,
            "node_id": request.node_id,
            "allocation_id": request.allocation_id,
        }),
    )
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "server.transfer_started",
        "server",
        server.id,
        json!({ "name": server.name, "target_node": target.name }),
        &ip,
    )
    .await;
    helpers::activity(
        &state.db,
        server.id,
        Some(auth.user.id),
        "server:transfer_started",
        json!({ "target_node": target.name }),
        &ip,
    )
    .await;
    Ok((
        StatusCode::ACCEPTED,
        Json(helpers::ok(json!({ "transfer_status": "queued" }))),
    ))
}

async fn sync(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let server = load_server(&state, &uuid).await?;
    daemon::push_server(&state, &server).await?;
    Ok(Json(helpers::ok(json!({ "synced": true }))))
}

async fn install_log(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, None).await?;
    Ok(Json(helpers::ok(json!({
        "install_status": access.server.install_status,
        "log": access.server.install_log,
    }))))
}

#[allow(dead_code)]
async fn node_of(state: &AppState, server: &Server) -> ApiResult<Node> {
    super::client::load_node(state, server.node_id).await
}

// ---------------------------------------------------------------------------
// Bulk lifecycle actions (1.1.0): suspend / unsuspend / delete many servers
// with one call. Mirrors the single-server handlers, including best-effort
// daemon calls, suspension reasons, activity records and a summary audit.
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct BulkLifecycleRequest {
    pub uuids: Vec<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

fn bulk_reason(request: &BulkLifecycleRequest) -> ApiResult<Option<String>> {
    let reason = request
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|reason| !reason.is_empty())
        .map(str::to_string);
    if let Some(reason) = &reason {
        if reason.len() > 500 {
            return Err(ApiError::validation(
                "suspension reason must be 500 characters or fewer",
            ));
        }
    }
    Ok(reason)
}

fn check_bulk_size(request: &BulkLifecycleRequest) -> ApiResult<()> {
    if request.uuids.is_empty() {
        return Err(ApiError::validation("select at least one server"));
    }
    if request.uuids.len() > 50 {
        return Err(ApiError::validation(
            "a bulk action can target at most 50 servers",
        ));
    }
    Ok(())
}

async fn bulk_client(state: &AppState, server: &crate::models::Server) -> Option<NodeClient> {
    let node = super::client::load_node(state, server.node_id).await.ok()?;
    NodeClient::new(state, node).await.ok()
}

async fn bulk_suspend(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<BulkLifecycleRequest>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    check_bulk_size(&request)?;
    let reason = bulk_reason(&request)?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    let mut results = Vec::new();
    let mut succeeded = 0usize;
    for uuid in &request.uuids {
        match load_server(&state, uuid).await {
            Ok(server) => {
                if let Some(node) = bulk_client(&state, &server).await {
                    let _ = node.power(server.uuid, "kill").await;
                }
                let outcome = sqlx::query(
                    "update servers set suspended = true, status = 'suspended',
                            suspension_reason = $2, updated_at = now() where id = $1",
                )
                .bind(server.id)
                .bind(&reason)
                .execute(&state.db)
                .await;
                match outcome {
                    Ok(_) => {
                        helpers::activity(
                            &state.db,
                            server.id,
                            Some(auth.user.id),
                            "server:suspended",
                            json!({ "reason": reason, "bulk": true }),
                            &ip,
                        )
                        .await;
                        succeeded += 1;
                        results.push(json!({ "uuid": uuid, "ok": true }));
                    }
                    Err(err) => {
                        results.push(
                            json!({ "uuid": uuid, "ok": false, "error": err.to_string() }),
                        )
                    }
                }
            }
            Err(err) => {
                results.push(json!({ "uuid": uuid, "ok": false, "error": err.detail }))
            }
        }
    }
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "server.bulk_suspend",
        "server",
        auth.user.id,
        json!({ "succeeded": succeeded, "failed": results.len() - succeeded, "reason": reason }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(json!({
        "results": results,
        "succeeded": succeeded,
        "failed": results.len() - succeeded,
    }))))
}

async fn bulk_unsuspend(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<BulkLifecycleRequest>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    check_bulk_size(&request)?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    let mut results = Vec::new();
    let mut succeeded = 0usize;
    for uuid in &request.uuids {
        match load_server(&state, uuid).await {
            Ok(server) => {
                let outcome = sqlx::query(
                    "update servers set suspended = false, status = 'offline',
                            suspension_reason = null, updated_at = now() where id = $1",
                )
                .bind(server.id)
                .execute(&state.db)
                .await;
                match outcome {
                    Ok(_) => {
                        helpers::activity(
                            &state.db,
                            server.id,
                            Some(auth.user.id),
                            "server:unsuspended",
                            json!({ "bulk": true }),
                            &ip,
                        )
                        .await;
                        succeeded += 1;
                        results.push(json!({ "uuid": uuid, "ok": true }));
                    }
                    Err(err) => {
                        results.push(
                            json!({ "uuid": uuid, "ok": false, "error": err.to_string() }),
                        )
                    }
                }
            }
            Err(err) => {
                results.push(json!({ "uuid": uuid, "ok": false, "error": err.detail }))
            }
        }
    }
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "server.bulk_unsuspend",
        "server",
        auth.user.id,
        json!({ "succeeded": succeeded, "failed": results.len() - succeeded }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(json!({
        "results": results,
        "succeeded": succeeded,
        "failed": results.len() - succeeded,
    }))))
}

async fn bulk_delete(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<BulkLifecycleRequest>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    check_bulk_size(&request)?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    let mut results = Vec::new();
    let mut succeeded = 0usize;
    for uuid in &request.uuids {
        match load_server(&state, uuid).await {
            Ok(server) => {
                if let Some(node) = bulk_client(&state, &server).await {
                    if let Err(err) = node.delete_server(server.uuid, true).await {
                        tracing::warn!(server = %server.uuid, error = %err, "node delete failed; removing database record");
                    }
                }
                let outcome = sqlx::query("delete from servers where id = $1")
                    .bind(server.id)
                    .execute(&state.db)
                    .await;
                match outcome {
                    Ok(_) => {
                        succeeded += 1;
                        results.push(json!({ "uuid": uuid, "ok": true }));
                    }
                    Err(err) => {
                        results.push(
                            json!({ "uuid": uuid, "ok": false, "error": err.to_string() }),
                        )
                    }
                }
            }
            Err(err) => {
                results.push(json!({ "uuid": uuid, "ok": false, "error": err.detail }))
            }
        }
    }
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "server.bulk_deleted",
        "server",
        auth.user.id,
        json!({ "succeeded": succeeded, "failed": results.len() - succeeded }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(json!({
        "results": results,
        "succeeded": succeeded,
        "failed": results.len() - succeeded,
    }))))
}

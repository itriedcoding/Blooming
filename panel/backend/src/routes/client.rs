use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::FromRow;
use uuid::Uuid;

use crate::access::{require_server, ServerAccess};
use crate::auth::AuthedUser;
use crate::crypto::new_api_key;
use crate::daemon::{self, NodeClient};
use crate::eggs::{self, RenderContext};
use crate::error::{ApiError, ApiResult};
use crate::helpers::{self, page_params};
use crate::models::{
    Allocation, ApiKey, Egg, Node, Server, ServerPermissions, ServerSummary, ServerVariable, User,
    SERVER_SUMMARY_COLUMNS,
};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/client/servers", get(list_servers))
        .route("/client/servers/utilization", get(all_utilization))
        .route("/client/servers/{uuid}", get(server_detail))
        .route(
            "/client/servers/{uuid}/utilization",
            get(server_utilization),
        )
        .route("/client/servers/{uuid}/power", post(power))
        .route("/client/servers/{uuid}/command", post(command))
        .route("/client/servers/{uuid}/activity", get(activity))
        .route(
            "/client/servers/{uuid}/activity/export",
            get(activity_export),
        )
        .route("/client/servers/{uuid}/settings", patch(rename))
        .route(
            "/client/servers/{uuid}/subusers",
            get(list_subusers).post(add_subuser),
        )
        .route(
            "/client/servers/{uuid}/subusers/{subuser}",
            patch(update_subuser).delete(remove_subuser),
        )
        .route(
            "/client/servers/{uuid}/startup",
            get(startup).put(update_startup),
        )
        .route(
            "/client/servers/{uuid}/allocations",
            get(list_allocations).post(assign_allocation),
        )
        .route(
            "/client/servers/{uuid}/allocations/{allocation}",
            delete(release_allocation),
        )
        .route("/client/servers/{uuid}/sftp", get(sftp_details))
        .route("/client/account", get(account).patch(update_account))
        .route(
            "/client/account/password",
            post(super::auth::change_password),
        )
        .route("/client/api-keys", get(list_api_keys).post(create_api_key))
        .route("/client/api-keys/{id}", delete(delete_api_key))
}

pub fn summary_json(summary: &ServerSummary) -> Value {
    json!({
        "id": summary.id,
        "uuid": summary.uuid,
        "uuid_short": summary.uuid_short,
        "name": summary.name,
        "description": summary.description,
        "status": if summary.suspended { "suspended" } else { summary.status.as_str() },
        "suspended": summary.suspended,
        "install_status": summary.install_status,
        "node": {
            "id": summary.node_id,
            "name": summary.node_name,
            "location": summary.node_location,
            "maintenance": summary.node_maintenance,
            "fqdn": summary.node_fqdn,
        },
        "egg": { "id": summary.egg_id, "name": summary.egg_name },
        "owner": {
            "id": summary.owner_id,
            "username": summary.owner_username,
            "email": summary.owner_email,
        },
        "limits": {
            "memory_mb": summary.memory_mb,
            "swap_mb": summary.swap_mb,
            "disk_mb": summary.disk_mb,
            "cpu_percent": summary.cpu_percent,
            "io_weight": summary.io_weight,
            "pids_limit": summary.pids_limit,
        },
        "feature_limits": { "backups": summary.backup_limit },
        "allocation": {
            "id": summary.allocation_id,
            "ip": summary.allocation_ip,
            "port": summary.allocation_port,
            "alias": summary.allocation_alias,
        },
        "created_at": summary.created_at,
        "last_started_at": summary.last_started_at,
    })
}

pub async fn load_summary(state: &AppState, server_id: Uuid) -> ApiResult<ServerSummary> {
    let query = format!(
        "select {SERVER_SUMMARY_COLUMNS}
         from servers s
         join users u on u.id = s.owner_id
         join nodes n on n.id = s.node_id
         join eggs e on e.id = s.egg_id
         join allocations a on a.id = s.allocation_id
         where s.id = $1"
    );
    sqlx::query_as::<_, ServerSummary>(&query)
        .bind(server_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::not_found("server not found"))
}

async fn list_servers(State(state): State<AppState>, auth: AuthedUser) -> ApiResult<Json<Value>> {
    let query = format!(
        "select {SERVER_SUMMARY_COLUMNS}
         from servers s
         join users u on u.id = s.owner_id
         join nodes n on n.id = s.node_id
         join eggs e on e.id = s.egg_id
         join allocations a on a.id = s.allocation_id
         where s.owner_id = $1 or $2
            or exists (select 1 from server_subusers su where su.server_id = s.id and su.user_id = $1)
         order by s.name asc"
    );
    let servers = sqlx::query_as::<_, ServerSummary>(&query)
        .bind(auth.user.id)
        .bind(auth.user.is_admin || auth.user.root_admin)
        .fetch_all(&state.db)
        .await?;
    let data: Vec<Value> = servers.iter().map(summary_json).collect();
    let total = data.len() as i64;
    Ok(Json(helpers::collection(data, total, 1, total.max(1))))
}

async fn all_utilization(
    State(state): State<AppState>,
    auth: AuthedUser,
) -> ApiResult<Json<Value>> {
    let rows = sqlx::query_as::<_, (Uuid, String)>(
        "select s.uuid, s.node_id::text from servers s
         where (s.owner_id = $1 or $2
            or exists (select 1 from server_subusers su where su.server_id = s.id and su.user_id = $1))
           and not s.suspended",
    )
    .bind(auth.user.id)
    .bind(auth.user.is_admin || auth.user.root_admin)
    .fetch_all(&state.db)
    .await?;

    let mut nodes: HashSet<Uuid> = HashSet::new();
    let mut by_node: BTreeMap<Uuid, Vec<Uuid>> = BTreeMap::new();
    for (uuid, node_id) in &rows {
        if let Ok(node_id) = Uuid::parse_str(node_id) {
            nodes.insert(node_id);
            by_node.entry(node_id).or_default().push(*uuid);
        }
    }

    let mut result = serde_json::Map::new();
    for node_id in nodes {
        let node = sqlx::query_as::<_, Node>(
            "select id, name, description, location, fqdn, scheme, port, daemon_token_enc,
                    daemon_token_hash, fingerprint, verify_tls, memory_mb, disk_mb, cpu_cores,
                    maintenance, daemon_version, last_seen_at, created_at, updated_at
             from nodes where id = $1",
        )
        .bind(node_id)
        .fetch_optional(&state.db)
        .await?;
        let Some(node) = node else { continue };
        let stats = match tokio::time::timeout(
            Duration::from_secs(6),
            daemon::node_stats(&state, &node),
        )
        .await
        {
            Ok(Ok(stats)) => stats,
            Ok(Err(err)) => {
                tracing::debug!(node = %node.name, error = %err, "unable to collect node stats");
                continue;
            }
            Err(_) => continue,
        };
        if let Some(map) = stats.as_object() {
            for (uuid, value) in map {
                result.insert(uuid.clone(), value.clone());
            }
        }
        // Keep stored status aligned with the daemon while the dashboard is open.
        if let Some(map) = stats.as_object() {
            for (uuid, value) in map {
                if let (Ok(uuid), Some(state_name)) = (
                    Uuid::parse_str(uuid),
                    value.get("state").and_then(Value::as_str),
                ) {
                    let mapped = match state_name {
                        "running" => "running",
                        "starting" => "starting",
                        "stopping" => "stopping",
                        "offline" | "stopped" => "offline",
                        _ => continue,
                    };
                    let _ = sqlx::query(
                        "update servers set status = $1 where uuid = $2
                         and status not in ('installing', 'suspended') and status <> $1",
                    )
                    .bind(mapped)
                    .bind(uuid)
                    .execute(&state.db)
                    .await;
                }
            }
        }
    }

    Ok(Json(helpers::ok(Value::Object(result))))
}

async fn server_detail(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, None).await?;
    let summary = load_summary(&state, access.server.id).await?;
    let egg = daemon::fetch_egg(&state, access.server.egg_id).await?;
    let allocations = sqlx::query_as::<_, Allocation>(
        "select id, node_id, ip, port, alias, server_id, created_at
         from allocations where server_id = $1 order by port",
    )
    .bind(access.server.id)
    .fetch_all(&state.db)
    .await?;
    let variables = sqlx::query_as::<_, ServerVariable>(
        "select id, server_id, env_variable, name, description, value, default_value,
                user_viewable, user_editable, rules, sort
         from server_variables where server_id = $1 order by sort, env_variable",
    )
    .bind(access.server.id)
    .fetch_all(&state.db)
    .await?;

    let sftp = sftp_connection(&state, &access.server).await;
    let mut payload = summary_json(&summary);
    if let Value::Object(map) = &mut payload {
        map.insert("permissions".into(), access.permissions_json());
        map.insert("startup".into(), json!(access.server.startup));
        map.insert("image".into(), json!(access.server.image));
        map.insert("install_log".into(), json!(access.server.install_log));
        map.insert(
            "variables".into(),
            json!(variables
                .iter()
                .filter(|variable| variable.user_viewable)
                .map(variable_json)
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
                    "primary": allocation.id == access.server.allocation_id,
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
                "features": egg.features,
            }),
        );
        map.insert("sftp".into(), sftp);
        map.insert(
            "owner".into(),
            json!({ "id": access.server.owner_id, "username": summary.owner_username }),
        );
    }
    Ok(Json(helpers::ok(payload)))
}

async fn sftp_connection(state: &AppState, server: &Server) -> Value {
    let node = sqlx::query_as::<_, (String,)>("select fqdn from nodes where id = $1")
        .bind(server.node_id)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten()
        .map(|row| row.0)
        .unwrap_or_default();
    let port: i32 =
        sqlx::query_scalar::<_, Value>("select value from settings where key = 'sftp_port'")
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten()
            .and_then(|value| value.as_i64())
            .unwrap_or(2022) as i32;
    json!({
        "host": node,
        "port": port,
        "username": server.uuid_short,
        "note": "Use your panel account password. SFTP access requires the file.sftp permission."
    })
}

fn variable_json(variable: &ServerVariable) -> Value {
    json!({
        "id": variable.id,
        "env_variable": variable.env_variable,
        "name": variable.name,
        "description": variable.description,
        "value": variable.value,
        "default_value": variable.default_value,
        "user_viewable": variable.user_viewable,
        "user_editable": variable.user_editable,
        "rules": variable.rules,
    })
}

async fn server_utilization(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, None).await?;
    let node = sqlx::query_as::<_, Node>(
        "select id, name, description, location, fqdn, scheme, port, daemon_token_enc,
                daemon_token_hash, fingerprint, verify_tls, memory_mb, disk_mb, cpu_cores,
                maintenance, daemon_version, last_seen_at, created_at, updated_at
         from nodes where id = $1",
    )
    .bind(access.server.node_id)
    .fetch_one(&state.db)
    .await?;
    let client = NodeClient::new(&state, node).await?;
    match client
        .get(&format!("/servers/{}/stats", access.server.uuid))
        .await
    {
        Ok(stats) => Ok(Json(helpers::ok(stats))),
        Err(err) => Err(err),
    }
}

#[derive(Deserialize)]
pub struct PowerRequest {
    pub action: String,
}

async fn power(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<PowerRequest>,
) -> ApiResult<Json<Value>> {
    let action = request.action.to_lowercase();
    let permission = match action.as_str() {
        "start" => "control.start",
        "stop" => "control.stop",
        "restart" => "control.restart",
        "kill" => "control.kill",
        _ => {
            return Err(ApiError::validation(
                "action must be start, stop, restart or kill",
            ))
        }
    };
    let access = require_server(&state, &auth.user, &uuid, Some(permission)).await?;
    super::auth::ensure_server_usable(&state, &auth.user, &access.server).await?;

    let node = load_node(&state, access.server.node_id).await?;
    let client = NodeClient::new(&state, node).await?;
    let previous = access.server.status.clone();
    let optimistic = match action.as_str() {
        "start" | "restart" => "starting",
        "stop" => "stopping",
        "kill" => "offline",
        _ => previous.as_str(),
    };

    if let Err(err) = client.power(access.server.uuid, &action).await {
        let _ = sqlx::query("update servers set status = $1 where id = $2")
            .bind(&previous)
            .bind(access.server.id)
            .execute(&state.db)
            .await;
        return Err(err);
    }

    sqlx::query("update servers set status = $1, updated_at = now() where id = $2")
        .bind(optimistic)
        .bind(access.server.id)
        .execute(&state.db)
        .await?;
    if action == "start" || action == "restart" {
        sqlx::query("update servers set last_started_at = now() where id = $1")
            .bind(access.server.id)
            .execute(&state.db)
            .await?;
    }

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "server:power",
        json!({ "action": action }),
        &ip,
    )
    .await;

    super::automation::dispatch(
        &state,
        access.server.id,
        "power",
        json!({
            "server": { "uuid": access.server.uuid, "name": access.server.name },
            "data": { "action": action, "status": optimistic }
        }),
    )
    .await;

    Ok(Json(helpers::ok(json!({ "status": optimistic }))))
}

#[derive(Deserialize)]
pub struct CommandRequest {
    pub command: String,
}

async fn command(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<CommandRequest>,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("control.console")).await?;
    if access.server.status != "running" {
        return Err(ApiError::conflict("server is not running"));
    }
    let command = request.command.trim();
    if command.is_empty() || command.len() > 2000 {
        return Err(ApiError::validation("command must be 1-2000 characters"));
    }
    let node = load_node(&state, access.server.node_id).await?;
    NodeClient::new(&state, node)
        .await?
        .command(access.server.uuid, command)
        .await?;

    let _ = sqlx::query(
        "insert into server_command_history (server_id, user_id, command) values ($1, $2, $3)",
    )
    .bind(access.server.id)
    .bind(auth.user.id)
    .bind(command)
    .execute(&state.db)
    .await;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "server:command",
        json!({ "command": command }),
        &ip,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct PageQuery {
    pub page: Option<i64>,
    pub per_page: Option<i64>,
    pub search: Option<String>,
}

#[derive(Debug, FromRow, serde::Serialize)]
struct ActivityRow {
    id: i64,
    event: String,
    metadata: Value,
    ip: String,
    created_at: chrono::DateTime<Utc>,
    username: Option<String>,
}

async fn activity(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    Query(query): Query<PageQuery>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, None).await?;
    let (page, per_page, offset) = page_params(query.page, query.per_page);
    let total: i64 =
        sqlx::query_scalar("select count(*) from server_activities where server_id = $1")
            .bind(access.server.id)
            .fetch_one(&state.db)
            .await?;
    let rows = sqlx::query_as::<_, ActivityRow>(
        "select a.id, a.event, a.metadata, a.ip, a.created_at, u.username
         from server_activities a left join users u on u.id = a.user_id
         where a.server_id = $1
         order by a.created_at desc
         limit $2 offset $3",
    )
    .bind(access.server.id)
    .bind(per_page)
    .bind(offset)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(helpers::collection(rows, total, page, per_page)))
}

async fn activity_export(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Response> {
    let access = require_server(&state, &auth.user, &uuid, Some("activity.read")).await?;
    let rows = sqlx::query_as::<_, ActivityRow>(
        "select * from (
            select a.id, a.event, a.metadata, a.ip, a.created_at, u.username
            from server_activities a left join users u on u.id = a.user_id
            where a.server_id = $1
            order by a.created_at desc
            limit 10000
         ) recent order by recent.created_at asc",
    )
    .bind(access.server.id)
    .fetch_all(&state.db)
    .await?;

    let mut csv = String::from("id,created_at,event,user,ip,metadata\n");
    for row in rows {
        let metadata = serde_json::to_string(&row.metadata).unwrap_or_else(|_| "{}".into());
        let fields = [
            row.id.to_string(),
            row.created_at.to_rfc3339(),
            row.event,
            row.username.unwrap_or_default(),
            row.ip,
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

    let filename = format!("server-{}-activity.csv", access.server.uuid_short);
    let mut response = csv.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    if let Ok(value) =
        header::HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
    {
        response
            .headers_mut()
            .insert(header::CONTENT_DISPOSITION, value);
    }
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

#[derive(Deserialize)]
pub struct RenameRequest {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

async fn rename(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<RenameRequest>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("settings.rename")).await?;
    let name = helpers::validate_name(&request.name, "name", 1, 100)?;
    let description = request.description.unwrap_or_default();
    if description.len() > 1000 {
        return Err(ApiError::validation(
            "description must be 1000 characters or fewer",
        ));
    }
    sqlx::query("update servers set name = $1, description = $2, updated_at = now() where id = $3")
        .bind(&name)
        .bind(&description)
        .bind(access.server.id)
        .execute(&state.db)
        .await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "server:rename",
        json!({ "name": name }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(
        json!({ "name": name, "description": description }),
    )))
}

#[derive(Debug, FromRow, serde::Serialize)]
struct SubuserRow {
    id: Uuid,
    user_id: Uuid,
    username: String,
    email: String,
    name_first: String,
    name_last: String,
    permissions: Vec<String>,
    created_at: chrono::DateTime<Utc>,
}

async fn list_subusers(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("user.read")).await?;
    let rows = sqlx::query_as::<_, SubuserRow>(
        "select su.id, su.user_id, u.username, u.email, u.name_first, u.name_last,
                su.permissions, su.created_at
         from server_subusers su
         join users u on u.id = su.user_id
         where su.server_id = $1
         order by lower(u.username)",
    )
    .bind(access.server.id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(helpers::ok(rows)))
}

#[derive(Deserialize)]
pub struct AddSubuserRequest {
    pub email: String,
    #[serde(default)]
    pub permissions: Vec<String>,
}

async fn add_subuser(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<AddSubuserRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let access = require_server(&state, &auth.user, &uuid, Some("user.create")).await?;
    let email = helpers::validate_email(&request.email)?;
    let permissions =
        normalize_subuser_permissions(request.permissions, &grantable_permissions(&access))?;
    let target = sqlx::query_as::<_, User>(
        "select id, uuid, username, email, name_first, name_last, password_hash, is_admin,
                root_admin, suspended, server_limit, memory_limit_mb, disk_limit_mb, cpu_limit,
                created_at, updated_at
         from users where lower(email) = lower($1)",
    )
    .bind(&email)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("user not found"))?;

    if target.suspended {
        return Err(ApiError::validation("user account is suspended"));
    }
    if target.id == access.server.owner_id {
        return Err(ApiError::conflict(
            "the server owner already has full access",
        ));
    }
    if target.id == auth.user.id {
        return Err(ApiError::conflict("you cannot add yourself as a subuser"));
    }
    let existing: bool = sqlx::query_scalar(
        "select exists(select 1 from server_subusers where server_id = $1 and user_id = $2)",
    )
    .bind(access.server.id)
    .bind(target.id)
    .fetch_one(&state.db)
    .await?;
    if existing {
        return Err(ApiError::conflict("user is already a subuser"));
    }

    let id = Uuid::new_v4();
    sqlx::query(
        "insert into server_subusers (id, server_id, user_id, permissions)
         values ($1, $2, $3, $4)",
    )
    .bind(id)
    .bind(access.server.id)
    .bind(target.id)
    .bind(&permissions)
    .execute(&state.db)
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "server:subuser.added",
        json!({ "username": target.username, "permissions": permissions }),
        &ip,
    )
    .await;

    let row = load_subuser(&state, access.server.id, id).await?;
    Ok((StatusCode::CREATED, Json(helpers::ok(row))))
}

#[derive(Deserialize)]
pub struct UpdateSubuserRequest {
    #[serde(default)]
    pub permissions: Vec<String>,
}

async fn update_subuser(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, subuser)): Path<(String, String)>,
    headers: HeaderMap,
    Json(request): Json<UpdateSubuserRequest>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("user.update")).await?;
    let id = Uuid::parse_str(&subuser).map_err(|_| ApiError::not_found("subuser not found"))?;
    let permissions =
        normalize_subuser_permissions(request.permissions, &grantable_permissions(&access))?;
    let result =
        sqlx::query("update server_subusers set permissions = $1 where id = $2 and server_id = $3")
            .bind(&permissions)
            .bind(id)
            .bind(access.server.id)
            .execute(&state.db)
            .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found("subuser not found"));
    }

    let row = load_subuser(&state, access.server.id, id).await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "server:subuser.updated",
        json!({ "username": row.username, "permissions": permissions }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(row)))
}

async fn remove_subuser(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, subuser)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("user.delete")).await?;
    let id = Uuid::parse_str(&subuser).map_err(|_| ApiError::not_found("subuser not found"))?;
    let row = load_subuser(&state, access.server.id, id).await?;
    sqlx::query("delete from server_subusers where id = $1 and server_id = $2")
        .bind(id)
        .bind(access.server.id)
        .execute(&state.db)
        .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "server:subuser.removed",
        json!({ "username": row.username }),
        &ip,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

async fn load_subuser(state: &AppState, server_id: Uuid, id: Uuid) -> ApiResult<SubuserRow> {
    sqlx::query_as::<_, SubuserRow>(
        "select su.id, su.user_id, u.username, u.email, u.name_first, u.name_last,
                su.permissions, su.created_at
         from server_subusers su
         join users u on u.id = su.user_id
         where su.id = $1 and su.server_id = $2",
    )
    .bind(id)
    .bind(server_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("subuser not found"))
}

fn grantable_permissions(access: &ServerAccess) -> Vec<String> {
    if access.is_owner || access.is_admin {
        ServerPermissions::all().0
    } else {
        access.permissions.clone()
    }
}

fn normalize_subuser_permissions(input: Vec<String>, allowed: &[String]) -> ApiResult<Vec<String>> {
    let mut permissions = Vec::new();
    for permission in input {
        let permission = permission.trim().to_string();
        if permission.is_empty() {
            continue;
        }
        if !allowed.contains(&permission) {
            return Err(ApiError::validation(format!(
                "unknown or unavailable server permission {permission}"
            )));
        }
        if !permissions.contains(&permission) {
            permissions.push(permission);
        }
    }
    permissions.sort();
    Ok(permissions)
}

async fn startup(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("startup.read")).await?;
    let egg = daemon::fetch_egg(&state, access.server.egg_id).await?;
    let variables = sqlx::query_as::<_, ServerVariable>(
        "select id, server_id, env_variable, name, description, value, default_value,
                user_viewable, user_editable, rules, sort
         from server_variables where server_id = $1 order by sort, env_variable",
    )
    .bind(access.server.id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(helpers::ok(json!({
        "startup": access.server.startup,
        "image": access.server.image,
        "egg": { "id": egg.id, "name": egg.name },
        "docker_images": eggs::docker_images(&egg),
        "variables": variables.iter().filter(|v| v.user_viewable).map(variable_json).collect::<Vec<_>>(),
    }))))
}

#[derive(Deserialize)]
pub struct StartupRequest {
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
    #[serde(default)]
    pub image: Option<String>,
}

async fn update_startup(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<StartupRequest>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("startup.update")).await?;
    if access.server.status == "installing" {
        return Err(ApiError::conflict("server is still installing"));
    }
    let egg = daemon::fetch_egg(&state, access.server.egg_id).await?;
    let variables = sqlx::query_as::<_, ServerVariable>(
        "select id, server_id, env_variable, name, description, value, default_value,
                user_viewable, user_editable, rules, sort
         from server_variables where server_id = $1 order by sort",
    )
    .bind(access.server.id)
    .fetch_all(&state.db)
    .await?;

    let mut values: BTreeMap<String, String> = variables
        .iter()
        .map(|v| (v.env_variable.clone(), v.value.clone()))
        .collect();
    let mut editable: HashSet<String> = variables
        .iter()
        .filter(|v| v.user_editable)
        .map(|v| v.env_variable.clone())
        .collect();
    editable.insert("SERVER_JARFILE".into()); // harmless if absent

    for (key, value) in &request.environment {
        if value.len() > 4096 {
            return Err(ApiError::validation(format!("{key} is too long")));
        }
        if !values.contains_key(key) {
            return Err(ApiError::validation(format!("unknown variable {key}")));
        }
        if !editable.contains(key) {
            return Err(ApiError::validation(format!("{key} is not user editable")));
        }
        values.insert(key.clone(), value.clone());
    }

    let port: i32 = sqlx::query_scalar("select port from allocations where id = $1")
        .bind(access.server.allocation_id)
        .fetch_one(&state.db)
        .await?;
    let ip: String = sqlx::query_scalar("select ip from allocations where id = $1")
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
    let egg_startup = egg.startup.clone();
    let (startup, missing) = eggs::render(&egg_startup, &ctx);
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
                    .is_none_or(|v| v.trim().is_empty())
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
    let image = match request.image {
        Some(image) if !image.trim().is_empty() => {
            if !images.values().any(|candidate| candidate == &image) {
                return Err(ApiError::validation(
                    "image must be one of the egg's docker images",
                ));
            }
            image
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
    updated.environment = environment.clone();
    if let Err(err) = daemon::push_server(&state, &updated).await {
        tracing::warn!(server = %updated.uuid, error = %err, "startup saved but node sync failed");
        meta = json!({ "node_sync": err.detail });
    }

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "server:startup_updated",
        json!({ "image": image }),
        &ip,
    )
    .await;

    Ok(Json(json!({
        "data": { "startup": startup, "image": image },
        "meta": meta,
    })))
}

async fn list_allocations(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("allocation.read")).await?;
    let assigned = sqlx::query_as::<_, Allocation>(
        "select id, node_id, ip, port, alias, server_id, created_at
         from allocations where server_id = $1 order by port",
    )
    .bind(access.server.id)
    .fetch_all(&state.db)
    .await?;
    let available = sqlx::query_as::<_, Allocation>(
        "select id, node_id, ip, port, alias, server_id, created_at
         from allocations where node_id = $1 and server_id is null
         order by port limit 200",
    )
    .bind(access.server.node_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(helpers::ok(json!({
        "assigned": assigned.iter().map(|a| json!({
            "id": a.id, "ip": a.ip, "port": a.port, "alias": a.alias,
            "primary": a.id == access.server.allocation_id,
        })).collect::<Vec<_>>(),
        "available": available.iter().map(|a| json!({
            "id": a.id, "ip": a.ip, "port": a.port, "alias": a.alias,
        })).collect::<Vec<_>>(),
    }))))
}

#[derive(Deserialize)]
pub struct AllocationRequest {
    pub allocation_id: Uuid,
}

async fn assign_allocation(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<AllocationRequest>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("allocation.create")).await?;
    let allocation = sqlx::query_as::<_, Allocation>(
        "select id, node_id, ip, port, alias, server_id, created_at
         from allocations where id = $1 and node_id = $2 and server_id is null",
    )
    .bind(request.allocation_id)
    .bind(access.server.node_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::validation("allocation is not available on this server's node"))?;

    sqlx::query("update allocations set server_id = $1 where id = $2")
        .bind(access.server.id)
        .bind(allocation.id)
        .execute(&state.db)
        .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "allocation:assigned",
        json!({ "port": allocation.port, "ip": allocation.ip }),
        &ip,
    )
    .await;

    if let Err(err) = daemon::push_server(&state, &access.server).await {
        tracing::warn!(error = %err, "allocation assigned but node sync failed");
    }
    Ok(Json(helpers::ok(
        json!({ "id": allocation.id, "ip": allocation.ip, "port": allocation.port }),
    )))
}

async fn release_allocation(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, allocation_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("allocation.delete")).await?;
    let allocation_id =
        Uuid::parse_str(&allocation_id).map_err(|_| ApiError::not_found("allocation not found"))?;
    if allocation_id == access.server.allocation_id {
        return Err(ApiError::conflict(
            "the primary allocation cannot be removed",
        ));
    }
    let result =
        sqlx::query("update allocations set server_id = null where id = $1 and server_id = $2")
            .bind(allocation_id)
            .bind(access.server.id)
            .execute(&state.db)
            .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found("allocation not found"));
    }
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "allocation:removed",
        json!({ "allocation_id": allocation_id }),
        &ip,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

async fn sftp_details(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("file.sftp")).await?;
    Ok(Json(helpers::ok(
        sftp_connection(&state, &access.server).await,
    )))
}

async fn account(State(state): State<AppState>, auth: AuthedUser) -> ApiResult<Json<Value>> {
    let (servers, memory_mb, disk_mb) = sqlx::query_as::<_, (i64, i64, i64)>(
        "select count(*), coalesce(sum(memory_mb), 0)::bigint, coalesce(sum(disk_mb), 0)::bigint
         from servers where owner_id = $1",
    )
    .bind(auth.user.id)
    .fetch_one(&state.db)
    .await?;
    let api_keys: i64 = sqlx::query_scalar("select count(*) from api_keys where user_id = $1")
        .bind(auth.user.id)
        .fetch_one(&state.db)
        .await?;
    Ok(Json(helpers::ok(json!({
        "user": auth.user,
        "usage": {
            "servers": servers,
            "memory_mb": memory_mb,
            "disk_mb": disk_mb,
            "api_keys": api_keys,
        },
        "limits": {
            "servers": auth.user.server_limit,
            "memory_mb": auth.user.memory_limit_mb,
            "disk_mb": auth.user.disk_limit_mb,
            "cpu": auth.user.cpu_limit,
        }
    }))))
}

#[derive(Deserialize)]
pub struct AccountUpdate {
    #[serde(default)]
    pub name_first: Option<String>,
    #[serde(default)]
    pub name_last: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
}

async fn update_account(
    State(state): State<AppState>,
    auth: AuthedUser,
    Json(request): Json<AccountUpdate>,
) -> ApiResult<Json<Value>> {
    let name_first = request.name_first.unwrap_or(auth.user.name_first.clone());
    let name_last = request.name_last.unwrap_or(auth.user.name_last.clone());
    let email = match request.email {
        Some(email) => helpers::validate_email(&email)?,
        None => auth.user.email.clone(),
    };
    if name_first.len() > 64 || name_last.len() > 64 {
        return Err(ApiError::validation("names must be 64 characters or fewer"));
    }
    sqlx::query("update users set name_first = $1, name_last = $2, email = $3, updated_at = now() where id = $4")
        .bind(&name_first)
        .bind(&name_last)
        .bind(&email)
        .bind(auth.user.id)
        .execute(&state.db)
        .await?;
    Ok(Json(helpers::ok(json!({
        "name_first": name_first, "name_last": name_last, "email": email
    }))))
}

async fn list_api_keys(State(state): State<AppState>, auth: AuthedUser) -> ApiResult<Json<Value>> {
    let keys = sqlx::query_as::<_, ApiKey>(
        "select id, user_id, name, key_type, identifier, token_hash, permissions,
                last_used_at, expires_at, created_at
         from api_keys where user_id = $1 order by created_at desc",
    )
    .bind(auth.user.id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(helpers::ok(keys)))
}

#[derive(Deserialize)]
pub struct CreateApiKey {
    pub name: String,
    #[serde(default)]
    pub expires_in_days: Option<i64>,
}

async fn create_api_key(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<CreateApiKey>,
) -> ApiResult<Json<Value>> {
    let name = helpers::validate_name(&request.name, "name", 1, 80)?;
    let expires_at = request
        .expires_in_days
        .filter(|days| *days > 0)
        .map(|days| Utc::now() + chrono::Duration::days(days.min(3650)));
    let (identifier, token, hash) = new_api_key();
    let key = sqlx::query_as::<_, ApiKey>(
        "insert into api_keys (user_id, name, identifier, token_hash, expires_at)
         values ($1, $2, $3, $4, $5)
         returning id, user_id, name, key_type, identifier, token_hash, permissions,
                   last_used_at, expires_at, created_at",
    )
    .bind(auth.user.id)
    .bind(&name)
    .bind(&identifier)
    .bind(&hash)
    .bind(expires_at)
    .fetch_one(&state.db)
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "api_key.created",
        "api_key",
        key.id,
        json!({ "name": name }),
        &ip,
    )
    .await;

    Ok(Json(json!({
        "data": { "key": key, "token": token },
        "meta": { "notice": "Store this token now; it is not shown again." }
    })))
}

async fn delete_api_key(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    let key_id = Uuid::parse_str(&id).map_err(|_| ApiError::not_found("API key not found"))?;
    let result = sqlx::query("delete from api_keys where id = $1 and user_id = $2")
        .bind(key_id)
        .bind(auth.user.id)
        .execute(&state.db)
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found("API key not found"));
    }
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "api_key.deleted",
        "api_key",
        key_id,
        json!({}),
        &ip,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn load_node(state: &AppState, node_id: Uuid) -> ApiResult<Node> {
    sqlx::query_as::<_, Node>(
        "select id, name, description, location, fqdn, scheme, port, daemon_token_enc,
                daemon_token_hash, fingerprint, verify_tls, memory_mb, disk_mb, cpu_cores,
                maintenance, daemon_version, last_seen_at, created_at, updated_at
         from nodes where id = $1",
    )
    .bind(node_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("node not found"))
}

pub async fn load_server_full(state: &AppState, server_id: Uuid) -> ApiResult<Server> {
    sqlx::query_as::<_, Server>(
        "select id, uuid, uuid_short, name, description, owner_id, node_id, egg_id,
                allocation_id, memory_mb, swap_mb, disk_mb, io_weight, cpu_percent,
                cpu_pinning, pids_limit, oom_disabled, image, startup, environment,
                status, suspended, install_status, install_log, container_id,
                backup_limit, transfer_status, last_started_at, created_at, updated_at
         from servers where id = $1",
    )
    .bind(server_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("server not found"))
}

pub async fn load_egg(state: &AppState, egg_id: Uuid) -> ApiResult<Egg> {
    daemon::fetch_egg(state, egg_id).await
}

pub fn unused(_: &ServerAccess) {}

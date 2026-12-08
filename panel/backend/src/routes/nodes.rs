use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::auth::AuthedUser;
use crate::crypto::{new_node_token, sha256_hex};
use crate::daemon::NodeClient;
use crate::error::{ApiError, ApiResult};
use crate::helpers::{self, page_params};
use crate::models::{Allocation, Node, NodeUsage};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/nodes", get(list).post(create))
        .route(
            "/admin/nodes/{id}",
            get(detail).patch(update).delete(remove),
        )
        .route(
            "/admin/nodes/{id}/allocations",
            get(list_allocations).post(create_allocation),
        )
        .route(
            "/admin/nodes/{id}/allocations/bulk",
            post(create_allocations_bulk),
        )
        .route(
            "/admin/nodes/{id}/allocations/{allocation}",
            delete(delete_allocation),
        )
        .route("/admin/nodes/{id}/system", get(system))
        .route("/admin/nodes/{id}/install", get(install_details))
        .route("/admin/nodes/{id}/token", post(rotate_token))
}

async fn usage_map(state: &AppState) -> ApiResult<HashMap<Uuid, NodeUsage>> {
    let usage = sqlx::query_as::<_, NodeUsage>(
        "select n.id as node_id,
                count(s.id)::bigint as servers,
                coalesce(sum(s.memory_mb), 0)::bigint as used_memory_mb,
                coalesce(sum(s.disk_mb), 0)::bigint as used_disk_mb,
                (select count(*) from allocations a where a.node_id = n.id)::bigint as allocations_total,
                (select count(*) from allocations a where a.node_id = n.id and a.server_id is not null)::bigint as allocations_used
         from nodes n left join servers s on s.node_id = n.id
         group by n.id",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(usage.into_iter().map(|row| (row.node_id, row)).collect())
}

fn node_json(node: &Node, usage: Option<&NodeUsage>) -> Value {
    let online = node
        .last_seen_at
        .map(|seen| Utc::now().signed_duration_since(seen).num_seconds() < 120)
        .unwrap_or(false);
    json!({
        "id": node.id,
        "name": node.name,
        "description": node.description,
        "location": node.location,
        "fqdn": node.fqdn,
        "scheme": node.scheme,
        "port": node.port,
        "daemon_url": node.base_url(),
        "verify_tls": node.verify_tls,
        "fingerprint": node.fingerprint,
        "memory_mb": node.memory_mb,
        "disk_mb": node.disk_mb,
        "cpu_cores": node.cpu_cores,
        "maintenance": node.maintenance,
        "daemon_version": node.daemon_version,
        "last_seen_at": node.last_seen_at,
        "online": online,
        "status": if node.maintenance { "maintenance" } else if online { "online" } else { "offline" },
        "created_at": node.created_at,
        "usage": usage.map(|usage| json!({
            "servers": usage.servers,
            "used_memory_mb": usage.used_memory_mb,
            "used_disk_mb": usage.used_disk_mb,
            "allocations_total": usage.allocations_total,
            "allocations_used": usage.allocations_used,
        })),
    })
}

async fn list(State(state): State<AppState>, auth: AuthedUser) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let nodes = sqlx::query_as::<_, Node>(
        "select id, name, description, location, fqdn, scheme, port, daemon_token_enc,
                daemon_token_hash, fingerprint, verify_tls, memory_mb, disk_mb, cpu_cores,
                maintenance, daemon_version, last_seen_at, created_at, updated_at
         from nodes order by name",
    )
    .fetch_all(&state.db)
    .await?;
    let usage = usage_map(&state).await?;
    let data: Vec<Value> = nodes
        .iter()
        .map(|node| node_json(node, usage.get(&node.id)))
        .collect();
    let total = data.len() as i64;
    Ok(Json(helpers::collection(data, total, 1, total.max(1))))
}

async fn load_node(state: &AppState, id: &str) -> ApiResult<Node> {
    let id = Uuid::parse_str(id).map_err(|_| ApiError::not_found("node not found"))?;
    sqlx::query_as::<_, Node>(
        "select id, name, description, location, fqdn, scheme, port, daemon_token_enc,
                daemon_token_hash, fingerprint, verify_tls, memory_mb, disk_mb, cpu_cores,
                maintenance, daemon_version, last_seen_at, created_at, updated_at
         from nodes where id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("node not found"))
}

async fn detail(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let node = load_node(&state, &id).await?;
    let usage = usage_map(&state).await?;
    let mut value = node_json(&node, usage.get(&node.id));
    if let Some(map) = value.as_object_mut() {
        map.insert(
            "server_count".into(),
            json!(
                sqlx::query_scalar::<_, i64>("select count(*) from servers where node_id = $1")
                    .bind(node.id)
                    .fetch_one(&state.db)
                    .await?
            ),
        );
    }
    Ok(Json(helpers::ok(value)))
}

#[derive(Deserialize)]
pub struct CreateNode {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub location: String,
    pub fqdn: String,
    #[serde(default)]
    pub scheme: Option<String>,
    #[serde(default)]
    pub port: Option<i32>,
    #[serde(default)]
    pub verify_tls: Option<bool>,
    pub memory_mb: i64,
    pub disk_mb: i64,
    pub cpu_cores: i32,
}

fn validate_node_fields(node: &CreateNode) -> ApiResult<(String, String, i32)> {
    let fqdn = node.fqdn.trim().to_string();
    if fqdn.is_empty()
        || fqdn.len() > 253
        || fqdn.contains('/')
        || fqdn.contains(' ')
        || fqdn.starts_with('-')
    {
        return Err(ApiError::validation(
            "fqdn must be a hostname or IP address without a scheme",
        ));
    }
    let scheme = node.scheme.clone().unwrap_or_else(|| "https".into());
    if !matches!(scheme.as_str(), "https" | "http") {
        return Err(ApiError::validation("scheme must be https or http"));
    }
    let port = node.port.unwrap_or(8443);
    if !(1..=65535).contains(&port) {
        return Err(ApiError::validation("port must be between 1 and 65535"));
    }
    if node.memory_mb < 512 {
        return Err(ApiError::validation(
            "memory capacity must be at least 512 MB",
        ));
    }
    if node.disk_mb < 1024 {
        return Err(ApiError::validation(
            "disk capacity must be at least 1024 MB",
        ));
    }
    if node.cpu_cores < 1 || node.cpu_cores > 1024 {
        return Err(ApiError::validation("cpu cores must be between 1 and 1024"));
    }
    Ok((fqdn, scheme, port))
}

fn install_payload(node: &Node, token: &str, cfg: &crate::config::Config) -> Value {
    let config = format!(
        "uuid = \"{}\"\ntoken = \"{}\"\npanel_url = \"{}\"\nbind = \"0.0.0.0:{}\"\ndata_dir = \"/var/lib/blooming\"\ndocker_socket = \"/var/run/docker.sock\"\ntls_cert = \"/etc/blooming/tls/cert.pem\"\ntls_key = \"/etc/blooming/tls/key.pem\"\nsftp_enabled = true\nsftp_bind = \"0.0.0.0:2022\"\nbackup_dir = \"/var/lib/blooming/backups\"\nverify_panel_tls = true\n",
        node.id, token, cfg.app_url.trim_end_matches('/'), node.port
    );
    let command = format!(
        "curl -fsSL https://raw.githubusercontent.com/itriedcoding/Blooming/main/scripts/install-daemon.sh | sudo bash -s -- --panel-url {} --node-id {} --token {} --fqdn {} --port {}",
        shell_quote(&cfg.app_url),
        node.id,
        token,
        shell_quote(&node.fqdn),
        node.port
    );
    json!({
        "node_id": node.id,
        "daemon_url": node.base_url(),
        "config_toml": config,
        "config_path": "/etc/blooming/config.toml",
        "install_command": command,
        "sftp_port": 2022,
        "note": "Run the installation command on the node as root. The daemon generates a self-signed TLS certificate on first boot; set verify_tls=false on this node, or install a trusted certificate, before it can be reached."
    })
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

async fn create(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<CreateNode>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    auth.require_admin()?;
    let name = helpers::validate_name(&request.name, "name", 1, 100)?;
    let (fqdn, scheme, port) = validate_node_fields(&request)?;
    let token = new_node_token();
    let encrypted = state.encryptor.encrypt(&token)?;
    let hash = sha256_hex(token.as_bytes());

    let node = sqlx::query_as::<_, Node>(
        "insert into nodes (name, description, location, fqdn, scheme, port, daemon_token_enc,
                            daemon_token_hash, verify_tls, memory_mb, disk_mb, cpu_cores)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
         returning id, name, description, location, fqdn, scheme, port, daemon_token_enc,
                   daemon_token_hash, fingerprint, verify_tls, memory_mb, disk_mb, cpu_cores,
                   maintenance, daemon_version, last_seen_at, created_at, updated_at",
    )
    .bind(&name)
    .bind(request.description.trim())
    .bind(request.location.trim())
    .bind(&fqdn)
    .bind(&scheme)
    .bind(port)
    .bind(&encrypted)
    .bind(&hash)
    .bind(request.verify_tls.unwrap_or(true))
    .bind(request.memory_mb)
    .bind(request.disk_mb)
    .bind(request.cpu_cores)
    .fetch_one(&state.db)
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "node.created",
        "node",
        node.id,
        json!({ "name": node.name, "fqdn": node.fqdn }),
        &ip,
    )
    .await;

    let mut payload = node_json(&node, None);
    if let Some(map) = payload.as_object_mut() {
        map.insert("token".into(), json!(token));
        map.insert("install".into(), install_payload(&node, &token, &state.cfg));
    }
    Ok((StatusCode::CREATED, Json(helpers::ok(payload))))
}

#[derive(Deserialize)]
pub struct UpdateNode {
    pub name: Option<String>,
    pub description: Option<String>,
    pub location: Option<String>,
    pub fqdn: Option<String>,
    pub scheme: Option<String>,
    pub port: Option<i32>,
    pub verify_tls: Option<bool>,
    pub memory_mb: Option<i64>,
    pub disk_mb: Option<i64>,
    pub cpu_cores: Option<i32>,
    pub maintenance: Option<bool>,
}

async fn update(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(request): Json<UpdateNode>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let existing = load_node(&state, &id).await?;
    let name = match request.name {
        Some(name) => helpers::validate_name(&name, "name", 1, 100)?,
        None => existing.name.clone(),
    };
    let candidate = CreateNode {
        name: name.clone(),
        description: existing.description.clone(),
        location: existing.location.clone(),
        fqdn: request.fqdn.clone().unwrap_or(existing.fqdn.clone()),
        scheme: Some(request.scheme.clone().unwrap_or(existing.scheme.clone())),
        port: Some(request.port.unwrap_or(existing.port)),
        verify_tls: request.verify_tls,
        memory_mb: request.memory_mb.unwrap_or(existing.memory_mb),
        disk_mb: request.disk_mb.unwrap_or(existing.disk_mb),
        cpu_cores: request.cpu_cores.unwrap_or(existing.cpu_cores),
    };
    let (fqdn, scheme, port) = validate_node_fields(&candidate)?;

    let node = sqlx::query_as::<_, Node>(
        "update nodes set name = $1, description = $2, location = $3, fqdn = $4, scheme = $5,
                port = $6, verify_tls = $7, memory_mb = $8, disk_mb = $9, cpu_cores = $10,
                maintenance = $11, updated_at = now()
         where id = $12
         returning id, name, description, location, fqdn, scheme, port, daemon_token_enc,
                   daemon_token_hash, fingerprint, verify_tls, memory_mb, disk_mb, cpu_cores,
                   maintenance, daemon_version, last_seen_at, created_at, updated_at",
    )
    .bind(&name)
    .bind(request.description.unwrap_or(existing.description))
    .bind(request.location.unwrap_or(existing.location))
    .bind(&fqdn)
    .bind(&scheme)
    .bind(port)
    .bind(request.verify_tls.unwrap_or(existing.verify_tls))
    .bind(request.memory_mb.unwrap_or(existing.memory_mb))
    .bind(request.disk_mb.unwrap_or(existing.disk_mb))
    .bind(request.cpu_cores.unwrap_or(existing.cpu_cores))
    .bind(request.maintenance.unwrap_or(existing.maintenance))
    .bind(existing.id)
    .fetch_one(&state.db)
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "node.updated",
        "node",
        node.id,
        json!({ "name": node.name }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(node_json(&node, None))))
}

async fn remove(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    auth.require_admin()?;
    let node = load_node(&state, &id).await?;
    let servers: i64 = sqlx::query_scalar("select count(*) from servers where node_id = $1")
        .bind(node.id)
        .fetch_one(&state.db)
        .await?;
    if servers > 0 {
        return Err(ApiError::conflict(format!(
            "node still hosts {servers} server(s); transfer or delete them first"
        )));
    }
    sqlx::query("delete from nodes where id = $1")
        .bind(node.id)
        .execute(&state.db)
        .await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "node.deleted",
        "node",
        node.id,
        json!({ "name": node.name }),
        &ip,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct AllocationQuery {
    pub page: Option<i64>,
    pub per_page: Option<i64>,
    pub search: Option<String>,
    pub free: Option<bool>,
}

#[derive(sqlx::FromRow, serde::Serialize)]
struct AllocationRow {
    id: Uuid,
    ip: String,
    port: i32,
    alias: Option<String>,
    server_id: Option<Uuid>,
    server_name: Option<String>,
    server_uuid: Option<Uuid>,
    created_at: chrono::DateTime<Utc>,
}

async fn list_allocations(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    Query(query): Query<AllocationQuery>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let node = load_node(&state, &id).await?;
    let (page, per_page, offset) = page_params(query.page, query.per_page);
    let search = format!("%{}%", query.search.unwrap_or_default().trim());
    let free = query.free.unwrap_or(false);

    let total: i64 = sqlx::query_scalar(
        "select count(*) from allocations a
         where a.node_id = $1
           and (a.ip ilike $2 or a.port::text like $2 or coalesce(a.alias, '') ilike $2)
           and (not $3 or a.server_id is null)",
    )
    .bind(node.id)
    .bind(&search)
    .bind(free)
    .fetch_one(&state.db)
    .await?;

    let rows = sqlx::query_as::<_, AllocationRow>(
        "select a.id, a.ip, a.port, a.alias, a.server_id, s.name as server_name,
                s.uuid as server_uuid, a.created_at
         from allocations a left join servers s on s.id = a.server_id
         where a.node_id = $1
           and (a.ip ilike $2 or a.port::text like $2 or coalesce(a.alias, '') ilike $2)
           and (not $3 or a.server_id is null)
         order by a.ip, a.port
         limit $4 offset $5",
    )
    .bind(node.id)
    .bind(&search)
    .bind(free)
    .bind(per_page)
    .bind(offset)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(helpers::collection(rows, total, page, per_page)))
}

#[derive(Deserialize)]
pub struct CreateAllocation {
    #[serde(default = "default_ip")]
    pub ip: String,
    pub port: i32,
    pub alias: Option<String>,
}

fn default_ip() -> String {
    "0.0.0.0".into()
}

async fn create_allocation(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    Json(request): Json<CreateAllocation>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    auth.require_admin()?;
    let node = load_node(&state, &id).await?;
    if !(1..=65535).contains(&request.port) {
        return Err(ApiError::validation("port must be between 1 and 65535"));
    }
    let ip = request.ip.trim().to_string();
    if ip.is_empty() || ip.len() > 64 {
        return Err(ApiError::validation("invalid ip"));
    }
    let alias = request
        .alias
        .as_deref()
        .map(str::trim)
        .filter(|a| !a.is_empty());
    let allocation = sqlx::query_as::<_, Allocation>(
        "insert into allocations (node_id, ip, port, alias) values ($1, $2, $3, $4)
         returning id, node_id, ip, port, alias, server_id, created_at",
    )
    .bind(node.id)
    .bind(&ip)
    .bind(request.port)
    .bind(alias)
    .fetch_one(&state.db)
    .await
    .map_err(|err| match err {
        sqlx::Error::Database(db) if db.is_unique_violation() => ApiError::conflict(format!(
            "{ip}:{} is already allocated on this node",
            request.port
        )),
        other => other.into(),
    })?;
    Ok((StatusCode::CREATED, Json(helpers::ok(allocation))))
}

#[derive(Deserialize)]
pub struct BulkAllocations {
    #[serde(default = "default_ip")]
    pub ip: String,
    pub start_port: i32,
    pub end_port: i32,
    pub alias: Option<String>,
}

async fn create_allocations_bulk(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    Json(request): Json<BulkAllocations>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let node = load_node(&state, &id).await?;
    if !(1..=65535).contains(&request.start_port)
        || !(1..=65535).contains(&request.end_port)
        || request.start_port > request.end_port
    {
        return Err(ApiError::validation("invalid port range"));
    }
    let count = request.end_port - request.start_port + 1;
    if count > 2000 {
        return Err(ApiError::validation(
            "a single bulk import is limited to 2000 ports",
        ));
    }
    let alias = request
        .alias
        .as_deref()
        .map(str::trim)
        .filter(|a| !a.is_empty());

    let mut created = 0i64;
    let mut skipped = 0i64;
    let mut tx = state.db.begin().await?;
    for port in request.start_port..=request.end_port {
        let result = sqlx::query(
            "insert into allocations (node_id, ip, port, alias) values ($1, $2, $3, $4)
             on conflict (node_id, ip, port) do nothing",
        )
        .bind(node.id)
        .bind(request.ip.trim())
        .bind(port)
        .bind(alias)
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() == 1 {
            created += 1;
        } else {
            skipped += 1;
        }
    }
    tx.commit().await?;

    Ok(Json(helpers::ok(json!({
        "created": created,
        "skipped": skipped,
        "range": { "start": request.start_port, "end": request.end_port }
    }))))
}

async fn delete_allocation(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((id, allocation_id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    auth.require_admin()?;
    let node = load_node(&state, &id).await?;
    let allocation: Uuid =
        Uuid::parse_str(&allocation_id).map_err(|_| ApiError::not_found("allocation not found"))?;
    let assigned: Option<Option<Uuid>> =
        sqlx::query_scalar("select server_id from allocations where id = $1 and node_id = $2")
            .bind(allocation)
            .bind(node.id)
            .fetch_optional(&state.db)
            .await?;
    match assigned {
        None => return Err(ApiError::not_found("allocation not found")),
        Some(Some(_)) => {
            return Err(ApiError::conflict(
                "allocation is assigned to a server; remove it from the server first",
            ))
        }
        Some(None) => {}
    }
    sqlx::query("delete from allocations where id = $1")
        .bind(allocation)
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn system(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let node = load_node(&state, &id).await?;
    let client = NodeClient::new(&state, node.clone()).await?;
    let system = client.system().await?;
    let version = system
        .get("version")
        .and_then(Value::as_str)
        .map(str::to_string);
    sqlx::query("update nodes set last_seen_at = now(), daemon_version = $1 where id = $2")
        .bind(version)
        .bind(node.id)
        .execute(&state.db)
        .await?;
    Ok(Json(helpers::ok(system)))
}

async fn install_details(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let node = load_node(&state, &id).await?;
    let token = state.encryptor.decrypt(&node.daemon_token_enc)?;
    Ok(Json(helpers::ok(install_payload(
        &node, &token, &state.cfg,
    ))))
}

async fn rotate_token(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    auth.require_root()?;
    let node = load_node(&state, &id).await?;
    let token = new_node_token();
    let encrypted = state.encryptor.encrypt(&token)?;
    let hash = sha256_hex(token.as_bytes());
    sqlx::query("update nodes set daemon_token_enc = $1, daemon_token_hash = $2, updated_at = now() where id = $3")
        .bind(&encrypted)
        .bind(&hash)
        .bind(node.id)
        .execute(&state.db)
        .await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "node.token_rotated",
        "node",
        node.id,
        json!({ "name": node.name }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(install_payload(
        &node, &token, &state.cfg,
    ))))
}

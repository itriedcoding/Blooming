use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::FromRow;
use uuid::Uuid;

use crate::access::require_server;
use crate::auth::AuthedUser;
use crate::crypto::random_hex;
use crate::error::{ApiError, ApiResult};
use crate::helpers;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/client/servers/{uuid}/databases",
            get(list_for_server).post(create_database),
        )
        .route(
            "/client/servers/{uuid}/databases/{id}/password",
            post(rotate_password),
        )
        .route(
            "/client/servers/{uuid}/databases/{id}",
            axum::routing::delete(delete_database),
        )
        .route(
            "/client/servers/{uuid}/database-hosts",
            get(list_hosts_for_client),
        )
        .route("/admin/database-hosts", get(list_hosts).post(create_host))
        .route(
            "/admin/database-hosts/{id}",
            axum::routing::patch(update_host).delete(delete_host),
        )
        .route("/admin/database-hosts/{id}/test", post(test_host))
        .route(
            "/admin/database-hosts/{id}/databases",
            get(list_host_databases),
        )
}

// ---------------------------------------------------------------------------
// Rows
// ---------------------------------------------------------------------------

#[derive(FromRow)]
struct ClientDatabaseRow {
    id: Uuid,
    uuid: Uuid,
    name: String,
    username: String,
    password_enc: String,
    remote: String,
    created_at: DateTime<Utc>,
    host_name: String,
    host_host: String,
    host_port: i32,
}

#[derive(FromRow)]
struct HostRow {
    id: Uuid,
    name: String,
    host: String,
    port: i32,
    username: String,
    password_enc: String,
    max_databases: i32,
    node_id: Option<Uuid>,
    maintenance: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    node_name: String,
    database_count: i64,
}

#[derive(FromRow)]
struct HostDatabaseRow {
    id: Uuid,
    uuid: Uuid,
    name: String,
    username: String,
    remote: String,
    created_at: DateTime<Utc>,
    server_uuid: Uuid,
    server_name: String,
    owner_username: String,
}

#[derive(FromRow)]
struct ClientHostRow {
    id: Uuid,
    name: String,
    host: String,
    port: i32,
    max_databases: i32,
    maintenance: bool,
    node_name: String,
    database_count: i64,
}

// ---------------------------------------------------------------------------
// Validation helpers
// ---------------------------------------------------------------------------

fn validate_database_name(name: &str) -> ApiResult<String> {
    let trimmed = name.trim();
    if !(3..=32).contains(&trimmed.len())
        || !trimmed
            .chars()
            .all(|value| value.is_ascii_alphanumeric() || value == '_')
    {
        return Err(ApiError::validation(
            "database name must be 3-32 characters of letters, numbers or underscore",
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_remote(remote: &str) -> ApiResult<String> {
    let trimmed = remote.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(ApiError::validation(
            "remote access must be between 1 and 64 characters",
        ));
    }
    if !trimmed.chars().all(|value| {
        value.is_ascii_alphanumeric() || matches!(value, '.' | ':' | '%' | '_' | '-' | '/')
    }) {
        return Err(ApiError::validation(
            "remote access may only contain addresses, CIDR ranges and the % wildcard",
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_host_address(host: &str, port: i32) -> ApiResult<()> {
    let trimmed = host.trim();
    if trimmed.is_empty() || trimmed.len() > 255 || trimmed.split_whitespace().count() != 1 {
        return Err(ApiError::validation(
            "a single valid hostname or address is required",
        ));
    }
    if !(1..=65535).contains(&port) {
        return Err(ApiError::validation("port must be between 1 and 65535"));
    }
    Ok(())
}

fn host_json(row: &HostRow) -> Value {
    json!({
        "id": row.id,
        "name": row.name,
        "host": row.host,
        "port": row.port,
        "username": row.username,
        "has_password": !row.password_enc.is_empty(),
        "max_databases": row.max_databases,
        "database_count": row.database_count,
        "node_id": row.node_id,
        "node_name": row.node_name,
        "maintenance": row.maintenance,
        "created_at": row.created_at,
        "updated_at": row.updated_at,
    })
}

async fn load_host_row(state: &AppState, id: Uuid) -> ApiResult<HostRow> {
    sqlx::query_as::<_, HostRow>(
        "select h.id, h.name, h.host, h.port, h.username, h.password_enc, h.max_databases,
                h.node_id, h.maintenance, h.created_at, h.updated_at,
                coalesce(n.name, '') as node_name,
                (select count(*) from server_databases d where d.host_id = h.id) as database_count
         from database_hosts h left join nodes n on n.id = h.node_id
         where h.id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("database host not found"))
}

// ---------------------------------------------------------------------------
// Client endpoints
// ---------------------------------------------------------------------------

async fn list_for_server(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("database.read")).await?;
    let rows = sqlx::query_as::<_, ClientDatabaseRow>(
        "select d.id, d.uuid, d.name, d.username, d.password_enc, d.remote, d.created_at,
                h.name as host_name, h.host as host_host, h.port as host_port
         from server_databases d
         join database_hosts h on h.id = d.host_id
         where d.server_id = $1
         order by d.created_at desc",
    )
    .bind(access.server.id)
    .fetch_all(&state.db)
    .await?;

    let can_read_password = access.is_owner || access.is_admin;
    let mut rows_out = Vec::with_capacity(rows.len());
    for row in rows {
        let password = if can_read_password {
            Some(state.encryptor.decrypt(&row.password_enc)?)
        } else {
            None
        };
        rows_out.push(json!({
            "id": row.id,
            "uuid": row.uuid,
            "name": row.name,
            "username": row.username,
            "password": password,
            "remote": row.remote,
            "created_at": row.created_at,
            "host": {
                "name": row.host_name,
                "host": row.host_host,
                "port": row.host_port,
            },
        }));
    }

    Ok(Json(helpers::ok(rows_out)))
}

async fn list_hosts_for_client(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("database.create")).await?;
    let rows = sqlx::query_as::<_, ClientHostRow>(
        "select h.id, h.name, h.host, h.port, h.max_databases, h.maintenance,
                coalesce(n.name, '') as node_name,
                (select count(*) from server_databases d where d.host_id = h.id) as database_count
         from database_hosts h left join nodes n on n.id = h.node_id
         order by h.name",
    )
    .fetch_all(&state.db)
    .await?;

    let server_databases: i64 =
        sqlx::query_scalar("select count(*) from server_databases where server_id = $1")
            .bind(access.server.id)
            .fetch_one(&state.db)
            .await?;

    let rows_out: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            json!({
                "id": row.id,
                "name": row.name,
                "host": row.host,
                "port": row.port,
                "max_databases": row.max_databases,
                "database_count": row.database_count,
                "available": !row.maintenance && row.database_count < row.max_databases as i64,
                "maintenance": row.maintenance,
                "node_name": row.node_name,
            })
        })
        .collect();

    Ok(Json(helpers::ok(json!({
        "hosts": rows_out,
        "server_databases": server_databases,
    }))))
}

#[derive(Deserialize)]
pub struct CreateDatabaseRequest {
    pub host_id: Uuid,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub remote: Option<String>,
}

async fn create_database(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<CreateDatabaseRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let access = require_server(&state, &auth.user, &uuid, Some("database.create")).await?;
    let host = load_host_row(&state, request.host_id).await?;
    if host.maintenance {
        return Err(ApiError::conflict(
            "the selected database host is in maintenance",
        ));
    }
    if host.database_count >= host.max_databases as i64 {
        return Err(ApiError::conflict(format!(
            "the selected database host has reached its limit of {} databases",
            host.max_databases
        )));
    }

    let remote = validate_remote(request.remote.as_deref().unwrap_or("%"))?;

    // Allocate a free database name on the host. An explicit name must be unique.
    let name = match request
        .name
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        Some(value) => {
            let name = validate_database_name(value)?;
            let taken: bool = sqlx::query_scalar(
                "select exists(select 1 from server_databases where host_id = $1 and name = $2)",
            )
            .bind(host.id)
            .bind(&name)
            .fetch_one(&state.db)
            .await?;
            if taken {
                return Err(ApiError::conflict(
                    "that database name is already used on this host",
                ));
            }
            name
        }
        None => {
            let mut candidate = String::new();
            for index in 1..=500 {
                let next = format!("s{}_{}", access.server.uuid_short, index);
                let taken: bool = sqlx::query_scalar(
                    "select exists(select 1 from server_databases where host_id = $1 and name = $2)",
                )
                .bind(host.id)
                .bind(&next)
                .fetch_one(&state.db)
                .await?;
                if !taken {
                    candidate = next;
                    break;
                }
            }
            if candidate.is_empty() {
                return Err(ApiError::conflict(
                    "unable to allocate a free database name on this host",
                ));
            }
            candidate
        }
    };

    let username = {
        let mut candidate = String::new();
        for index in 1..=500 {
            let next = format!("u{}{}", access.server.uuid_short, index);
            let taken: bool = sqlx::query_scalar(
                "select exists(select 1 from server_databases where host_id = $1 and username = $2)",
            )
            .bind(host.id)
            .bind(&next)
            .fetch_one(&state.db)
            .await?;
            if !taken {
                candidate = next;
                break;
            }
        }
        if candidate.is_empty() {
            return Err(ApiError::conflict(
                "unable to allocate a free database username on this host",
            ));
        }
        candidate
    };

    let password = random_hex(12);
    let password_enc = state.encryptor.encrypt(&password)?;

    let row = sqlx::query_as::<_, (Uuid, Uuid, String, String, String, DateTime<Utc>)>(
        "insert into server_databases (server_id, host_id, name, username, password_enc, remote)
         values ($1, $2, $3, $4, $5, $6)
         returning id, uuid, name, username, remote, created_at",
    )
    .bind(access.server.id)
    .bind(host.id)
    .bind(&name)
    .bind(&username)
    .bind(&password_enc)
    .bind(&remote)
    .fetch_one(&state.db)
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "database:created",
        json!({ "database": row.1, "name": row.2, "host": host.name }),
        &ip,
    )
    .await;
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "database.created",
        "server_database",
        row.0,
        json!({
            "server": access.server.uuid,
            "name": row.2,
            "host": host.name,
            "remote": row.4,
        }),
        &ip,
    )
    .await;

    Ok((
        StatusCode::CREATED,
        Json(helpers::ok(json!({
            "id": row.0,
            "uuid": row.1,
            "name": row.2,
            "username": row.3,
            "password": password,
            "remote": row.4,
            "created_at": row.5,
            "host": {
                "name": host.name,
                "host": host.host,
                "port": host.port,
            },
        }))),
    ))
}

async fn database_for(state: &AppState, server_id: Uuid, id: &str) -> ApiResult<ClientDatabaseRow> {
    let id = Uuid::parse_str(id).map_err(|_| ApiError::not_found("database not found"))?;
    sqlx::query_as::<_, ClientDatabaseRow>(
        "select d.id, d.uuid, d.name, d.username, d.password_enc, d.remote, d.created_at,
                h.name as host_name, h.host as host_host, h.port as host_port
         from server_databases d
         join database_hosts h on h.id = d.host_id
         where d.id = $1 and d.server_id = $2",
    )
    .bind(id)
    .bind(server_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("database not found"))
}

async fn rotate_password(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("database.create")).await?;
    let database = database_for(&state, access.server.id, &id).await?;

    let password = random_hex(12);
    let password_enc = state.encryptor.encrypt(&password)?;
    sqlx::query("update server_databases set password_enc = $1 where id = $2")
        .bind(&password_enc)
        .bind(database.id)
        .execute(&state.db)
        .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "database:password_rotated",
        json!({ "database": database.uuid, "name": database.name }),
        &ip,
    )
    .await;
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "database.password_rotated",
        "server_database",
        database.id,
        json!({ "server": access.server.uuid, "name": database.name }),
        &ip,
    )
    .await;

    Ok(Json(helpers::ok(json!({ "password": password }))))
}

async fn delete_database(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("database.delete")).await?;
    let database = database_for(&state, access.server.id, &id).await?;

    sqlx::query("delete from server_databases where id = $1")
        .bind(database.id)
        .execute(&state.db)
        .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "database:deleted",
        json!({ "database": database.uuid, "name": database.name }),
        &ip,
    )
    .await;
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "database.deleted",
        "server_database",
        database.id,
        json!({ "server": access.server.uuid, "name": database.name }),
        &ip,
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Admin endpoints
// ---------------------------------------------------------------------------

async fn list_hosts(State(state): State<AppState>, auth: AuthedUser) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let rows = sqlx::query_as::<_, HostRow>(
        "select h.id, h.name, h.host, h.port, h.username, h.password_enc, h.max_databases,
                h.node_id, h.maintenance, h.created_at, h.updated_at,
                coalesce(n.name, '') as node_name,
                (select count(*) from server_databases d where d.host_id = h.id) as database_count
         from database_hosts h left join nodes n on n.id = h.node_id
         order by h.name",
    )
    .fetch_all(&state.db)
    .await?;
    let rows: Vec<Value> = rows.iter().map(host_json).collect();
    Ok(Json(helpers::ok(rows)))
}

#[derive(Deserialize)]
pub struct CreateHostRequest {
    pub name: String,
    pub host: String,
    #[serde(default)]
    pub port: Option<i32>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub max_databases: Option<i32>,
    #[serde(default)]
    pub node_id: Option<String>,
}

async fn create_host(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<CreateHostRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    auth.require_root()?;
    let name = helpers::validate_name(&request.name, "name", 2, 64)?;
    let host = request.host.trim().to_string();
    let port = request.port.unwrap_or(3306);
    validate_host_address(&host, port)?;
    let username = request.username.unwrap_or_default().trim().to_string();
    if username.len() > 64 {
        return Err(ApiError::validation(
            "username must be at most 64 characters",
        ));
    }
    let max_databases = request.max_databases.unwrap_or(100);
    if !(0..=100_000).contains(&max_databases) {
        return Err(ApiError::validation(
            "max databases must be between 0 and 100000",
        ));
    }
    let node_id = match request.node_id.as_deref().map(str::trim) {
        Some(value) if !value.is_empty() => Some(
            Uuid::parse_str(value)
                .map_err(|_| ApiError::validation("node_id is not a valid UUID"))?,
        ),
        _ => None,
    };
    if let Some(node_id) = node_id {
        let exists: bool = sqlx::query_scalar("select exists(select 1 from nodes where id = $1)")
            .bind(node_id)
            .fetch_one(&state.db)
            .await?;
        if !exists {
            return Err(ApiError::validation("the selected node does not exist"));
        }
    }

    let password_enc = match request.password.as_deref() {
        Some(value) if !value.is_empty() => state.encryptor.encrypt(value)?,
        _ => String::new(),
    };

    let id: Uuid = sqlx::query_scalar(
        "insert into database_hosts (name, host, port, username, password_enc, max_databases, node_id)
         values ($1, $2, $3, $4, $5, $6, $7)
         returning id",
    )
    .bind(&name)
    .bind(&host)
    .bind(port)
    .bind(&username)
    .bind(&password_enc)
    .bind(max_databases)
    .bind(node_id)
    .fetch_one(&state.db)
    .await?;

    let row = load_host_row(&state, id).await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "database_host.created",
        "database_host",
        id,
        json!({ "name": row.name, "host": row.host, "port": row.port }),
        &ip,
    )
    .await;

    Ok((StatusCode::CREATED, Json(helpers::ok(host_json(&row)))))
}

#[derive(Deserialize)]
pub struct UpdateHostRequest {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub port: Option<i32>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub clear_password: Option<bool>,
    #[serde(default)]
    pub max_databases: Option<i32>,
    #[serde(default)]
    pub node_id: Option<String>,
    #[serde(default)]
    pub maintenance: Option<bool>,
}

async fn update_host(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(request): Json<UpdateHostRequest>,
) -> ApiResult<Json<Value>> {
    auth.require_root()?;
    let id = helpers::parse_uuid(&id, "id")?;
    let existing = load_host_row(&state, id).await?;

    let name = match request.name.as_deref() {
        Some(value) => helpers::validate_name(value, "name", 2, 64)?,
        None => existing.name.clone(),
    };
    let host = match request.host.as_deref() {
        Some(value) => value.trim().to_string(),
        None => existing.host.clone(),
    };
    let port = request.port.unwrap_or(existing.port);
    validate_host_address(&host, port)?;
    let username = match request.username.as_deref() {
        Some(value) => value.trim().to_string(),
        None => existing.username.clone(),
    };
    if username.len() > 64 {
        return Err(ApiError::validation(
            "username must be at most 64 characters",
        ));
    }
    let max_databases = request.max_databases.unwrap_or(existing.max_databases);
    if !(0..=100_000).contains(&max_databases) {
        return Err(ApiError::validation(
            "max databases must be between 0 and 100000",
        ));
    }

    let node_id = match request.node_id.as_deref().map(str::trim) {
        Some("") => None,
        Some(value) => Some(
            Uuid::parse_str(value)
                .map_err(|_| ApiError::validation("node_id is not a valid UUID"))?,
        ),
        None => existing.node_id,
    };
    if let Some(node_id) = node_id {
        let exists: bool = sqlx::query_scalar("select exists(select 1 from nodes where id = $1)")
            .bind(node_id)
            .fetch_one(&state.db)
            .await?;
        if !exists {
            return Err(ApiError::validation("the selected node does not exist"));
        }
    }

    let password_enc = if request.clear_password.unwrap_or(false) {
        String::new()
    } else {
        match request.password.as_deref() {
            Some(value) if !value.is_empty() => state.encryptor.encrypt(value)?,
            _ => existing.password_enc.clone(),
        }
    };

    sqlx::query(
        "update database_hosts
         set name = $1, host = $2, port = $3, username = $4, password_enc = $5,
             max_databases = $6, node_id = $7, maintenance = $8, updated_at = now()
         where id = $9",
    )
    .bind(&name)
    .bind(&host)
    .bind(port)
    .bind(&username)
    .bind(&password_enc)
    .bind(max_databases)
    .bind(node_id)
    .bind(request.maintenance.unwrap_or(existing.maintenance))
    .bind(id)
    .execute(&state.db)
    .await?;

    let row = load_host_row(&state, id).await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "database_host.updated",
        "database_host",
        id,
        json!({
            "name": row.name,
            "host": row.host,
            "port": row.port,
            "maintenance": row.maintenance,
            "password_changed": !password_enc.is_empty(),
        }),
        &ip,
    )
    .await;

    Ok(Json(helpers::ok(host_json(&row))))
}

async fn delete_host(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    auth.require_root()?;
    let id = helpers::parse_uuid(&id, "id")?;
    let row = load_host_row(&state, id).await?;
    if row.database_count > 0 {
        return Err(ApiError::conflict(format!(
            "{} databases are still hosted here; remove them first",
            row.database_count
        )));
    }
    sqlx::query("delete from database_hosts where id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "database_host.deleted",
        "database_host",
        id,
        json!({ "name": row.name, "host": row.host }),
        &ip,
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}

async fn test_host(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let id = helpers::parse_uuid(&id, "id")?;
    let row = load_host_row(&state, id).await?;

    let started = std::time::Instant::now();
    let address = format!("{}:{}", row.host, row.port);
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        tokio::net::TcpStream::connect(&address),
    )
    .await;

    let (reachable, error) = match result {
        Ok(Ok(_)) => (true, String::new()),
        Ok(Err(err)) => (false, err.to_string()),
        Err(_) => (false, "connection timed out after 5 seconds".to_string()),
    };
    let latency_ms = started.elapsed().as_millis() as u64;

    Ok(Json(helpers::ok(json!({
        "reachable": reachable,
        "latency_ms": latency_ms,
        "address": address,
        "error": error,
    }))))
}

async fn list_host_databases(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let id = helpers::parse_uuid(&id, "id")?;
    let _host = load_host_row(&state, id).await?;

    let rows = sqlx::query_as::<_, HostDatabaseRow>(
        "select d.id, d.uuid, d.name, d.username, d.remote, d.created_at,
                s.uuid as server_uuid, s.name as server_name, u.username as owner_username
         from server_databases d
         join servers s on s.id = d.server_id
         join users u on u.id = s.owner_id
         where d.host_id = $1
         order by d.created_at desc",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;

    let rows: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            json!({
                "id": row.id,
                "uuid": row.uuid,
                "name": row.name,
                "username": row.username,
                "remote": row.remote,
                "created_at": row.created_at,
                "server": {
                    "uuid": row.server_uuid,
                    "name": row.server_name,
                },
                "owner": row.owner_username,
            })
        })
        .collect();

    Ok(Json(helpers::ok(rows)))
}

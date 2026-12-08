//! Feature-pack endpoints (1.1.0): server tags and notes, favorites,
//! per-server extras for list views, file search, account export and
//! self-service account deletion, invite codes, admin user tools
//! (servers, session revocation, impersonation) and node metric history.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use axum_extra::extract::cookie::CookieJar;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::access::require_server;
use crate::auth::{create_session, session_cookie, verify_password, AuthedUser};
use crate::daemon::NodeClient;
use crate::error::{ApiError, ApiResult};
use crate::helpers;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/client/server-extras", get(server_extras))
        .route(
            "/client/servers/{uuid}/tags",
            get(get_tags).put(set_tags),
        )
        .route(
            "/client/servers/{uuid}/notes",
            get(get_notes).patch(update_notes),
        )
        .route(
            "/admin/servers/{uuid}/notes",
            patch(update_admin_notes),
        )
        .route(
            "/client/servers/{uuid}/favorite",
            post(add_favorite).delete(remove_favorite),
        )
        .route("/client/servers/{uuid}/files/search", get(search_files))
        .route("/client/account/export", get(export_account))
        .route("/client/account/delete", post(delete_account))
        .route(
            "/admin/invites",
            get(list_invites).post(create_invite),
        )
        .route("/admin/invites/{id}", delete(delete_invite))
        .route("/admin/users/{id}/servers", get(admin_user_servers))
        .route(
            "/admin/users/{id}/sessions",
            delete(admin_revoke_sessions),
        )
        .route("/admin/users/{id}/impersonate", post(impersonate))
        .route("/admin/nodes/{id}/metrics", get(node_metrics))
}

// ---------------------------------------------------------------------------
// Tags
// ---------------------------------------------------------------------------

async fn load_tags(state: &AppState, server_id: Uuid) -> ApiResult<Vec<String>> {
    let rows = sqlx::query_as::<_, (String,)>(
        "select tag from server_tags where server_id = $1 order by tag",
    )
    .bind(server_id)
    .fetch_all(&state.db)
    .await?;
    Ok(rows.into_iter().map(|(tag,)| tag).collect())
}

pub fn validate_tags(input: &[String]) -> ApiResult<Vec<String>> {
    if input.len() > 10 {
        return Err(ApiError::validation("a server may have at most 10 tags"));
    }
    let mut tags: Vec<String> = Vec::new();
    for raw in input {
        let tag = raw.trim().to_lowercase();
        let valid = (1..=24).contains(&tag.len())
            && tag
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'));
        if !valid {
            return Err(ApiError::validation(format!(
                "invalid tag '{raw}': use 1-24 lowercase letters, numbers, dashes or underscores"
            )));
        }
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    tags.sort();
    Ok(tags)
}

async fn get_tags(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, None).await?;
    let tags = load_tags(&state, access.server.id).await?;
    Ok(Json(helpers::ok(json!({ "tags": tags }))))
}

#[derive(Deserialize)]
pub struct TagsRequest {
    #[serde(default)]
    pub tags: Vec<String>,
}

async fn set_tags(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<TagsRequest>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("settings.rename")).await?;
    let tags = validate_tags(&request.tags)?;
    let mut tx = state.db.begin().await?;
    sqlx::query("delete from server_tags where server_id = $1")
        .bind(access.server.id)
        .execute(&mut *tx)
        .await?;
    for tag in &tags {
        sqlx::query("insert into server_tags (server_id, tag) values ($1, $2)")
            .bind(access.server.id)
            .bind(tag)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "server:tags",
        json!({ "tags": tags }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(json!({ "tags": tags }))))
}

// ---------------------------------------------------------------------------
// Notes (owner notes + admin-only notes)
// ---------------------------------------------------------------------------

async fn get_notes(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, None).await?;
    let (notes, admin_notes) = sqlx::query_as::<_, (String, String)>(
        "select notes, admin_notes from servers where id = $1",
    )
    .bind(access.server.id)
    .fetch_one(&state.db)
    .await?;
    let is_admin = auth.user.is_admin || auth.user.root_admin;
    Ok(Json(helpers::ok(json!({
        "notes": notes,
        "admin_notes": if is_admin { Value::String(admin_notes) } else { Value::Null },
    }))))
}

#[derive(Deserialize)]
pub struct NotesRequest {
    pub notes: String,
}

async fn update_notes(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<NotesRequest>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("settings.rename")).await?;
    if request.notes.len() > 5000 {
        return Err(ApiError::validation(
            "notes must be 5000 characters or fewer",
        ));
    }
    sqlx::query("update servers set notes = $1, updated_at = now() where id = $2")
        .bind(&request.notes)
        .bind(access.server.id)
        .execute(&state.db)
        .await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "server:notes",
        json!({}),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(json!({ "notes": request.notes }))))
}

#[derive(Deserialize)]
pub struct AdminNotesRequest {
    pub notes: String,
}

async fn update_admin_notes(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<AdminNotesRequest>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let server = crate::access::load_server(&state, &uuid).await?;
    if request.notes.len() > 5000 {
        return Err(ApiError::validation(
            "admin notes must be 5000 characters or fewer",
        ));
    }
    sqlx::query("update servers set admin_notes = $1, updated_at = now() where id = $2")
        .bind(&request.notes)
        .bind(server.id)
        .execute(&state.db)
        .await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "server.admin_notes",
        "server",
        server.id,
        json!({ "name": server.name }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(
        json!({ "admin_notes": request.notes }),
    )))
}

// ---------------------------------------------------------------------------
// Favorites + list extras
// ---------------------------------------------------------------------------

async fn add_favorite(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, None).await?;
    sqlx::query(
        "insert into user_server_favorites (user_id, server_id) values ($1, $2)
         on conflict do nothing",
    )
    .bind(auth.user.id)
    .bind(access.server.id)
    .execute(&state.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_favorite(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, None).await?;
    sqlx::query("delete from user_server_favorites where user_id = $1 and server_id = $2")
        .bind(auth.user.id)
        .bind(access.server.id)
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// One round trip for list views: tags, favorite state and the suspension
/// reason for every server the caller can see, keyed by server UUID.
async fn server_extras(
    State(state): State<AppState>,
    auth: AuthedUser,
) -> ApiResult<Json<Value>> {
    let rows = sqlx::query_as::<_, (String, Option<String>, Option<Vec<String>>, bool)>(
        "select s.uuid::text, s.suspension_reason,
                (select array_agg(t.tag order by t.tag) from server_tags t
                  where t.server_id = s.id),
                exists (select 1 from user_server_favorites f
                         where f.user_id = $3 and f.server_id = s.id)
         from servers s
         where s.owner_id = $1 or $2
            or exists (select 1 from server_subusers su
                        where su.server_id = s.id and su.user_id = $1)",
    )
    .bind(auth.user.id)
    .bind(auth.user.is_admin || auth.user.root_admin)
    .bind(auth.user.id)
    .fetch_all(&state.db)
    .await?;
    let mut map = serde_json::Map::new();
    for (uuid, reason, tags, favorite) in rows {
        map.insert(
            uuid,
            json!({
                "tags": tags.unwrap_or_default(),
                "favorite": favorite,
                "suspension_reason": reason,
            }),
        );
    }
    Ok(Json(helpers::ok(Value::Object(map))))
}

/// Percent-encodes a query parameter value, keeping path slashes intact.
fn encode_query(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// File search (depth-capped walk over the daemon file listing)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct SearchQuery {
    pub q: String,
    #[serde(default)]
    pub path: Option<String>,
}

async fn search_files(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    Query(query): Query<SearchQuery>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("file.read")).await?;
    let needle = query.q.trim().to_lowercase();
    if needle.len() < 2 {
        return Err(ApiError::validation(
            "search query must be at least 2 characters",
        ));
    }
    let start = query.path.clone().unwrap_or_else(|| "/".into());
    if start.contains("..") {
        return Err(ApiError::validation("invalid search path"));
    }
    let node = crate::routes::client::load_node(&state, access.server.node_id).await?;
    let client = NodeClient::new(&state, node).await?;

    let mut results: Vec<Value> = Vec::new();
    let mut queue: Vec<(String, usize)> = vec![(start, 0)];
    let mut visited: usize = 0;
    while let Some((dir, depth)) = queue.pop() {
        if results.len() >= 100 || visited >= 3000 {
            break;
        }
        let data = match client
            .get(&format!(
                "/servers/{}/files?path={}",
                access.server.uuid,
                encode_query(&dir)
            ))
            .await
        {
            Ok(data) => data,
            Err(_) => continue,
        };
        let entries = data.as_array().cloned().unwrap_or_default();
        for entry in entries {
            visited += 1;
            let name = entry
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if name.is_empty() || name == ".blooming" {
                continue;
            }
            let is_dir = entry
                .get("directory")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let full = if dir == "/" {
                format!("/{name}")
            } else {
                format!("{dir}/{name}")
            };
            if name.to_lowercase().contains(&needle) {
                results.push(json!({
                    "name": name,
                    "path": full,
                    "directory": is_dir,
                    "size": entry.get("size").and_then(Value::as_i64).unwrap_or(0),
                }));
                if results.len() >= 100 {
                    break;
                }
            }
            if is_dir && depth < 6 {
                queue.push((full, depth + 1));
            }
        }
    }
    Ok(Json(helpers::ok(json!({
        "results": results,
        "truncated": results.len() >= 100 || visited >= 3000,
    }))))
}

// ---------------------------------------------------------------------------
// Account export + self-service deletion
// ---------------------------------------------------------------------------

async fn export_account(
    State(state): State<AppState>,
    auth: AuthedUser,
) -> ApiResult<(HeaderMap, Json<Value>)> {
    let user = &auth.user;
    let servers = sqlx::query_as::<_, (String, String, String, bool, String, i32, i32, i32, DateTime<Utc>)>(
        "select s.uuid::text, s.name, s.status, s.suspended, s.install_status,
                s.memory_mb, s.disk_mb, s.cpu_percent, s.created_at
         from servers s where s.owner_id = $1 order by s.created_at",
    )
    .bind(user.id)
    .fetch_all(&state.db)
    .await?;
    let keys = sqlx::query_as::<_, (String, String, String, Option<DateTime<Utc>>, Option<DateTime<Utc>>, DateTime<Utc>, Vec<String>)>(
        "select id::text, name, identifier, last_used_at, expires_at, created_at, allowed_ips
         from api_keys where user_id = $1 order by created_at",
    )
    .bind(user.id)
    .fetch_all(&state.db)
    .await?;
    let sessions = sqlx::query_as::<_, (String, String, String, DateTime<Utc>, DateTime<Utc>)>(
        "select id::text, ip, user_agent, created_at, expires_at
         from sessions where user_id = $1 order by created_at desc",
    )
    .bind(user.id)
    .fetch_all(&state.db)
    .await?;
    let activities = sqlx::query_as::<_, (String, String, Value, DateTime<Utc>)>(
        "select s.uuid::text, a.event, a.metadata, a.created_at
         from server_activities a join servers s on s.id = a.server_id
         where a.user_id = $1 order by a.created_at desc limit 500",
    )
    .bind(user.id)
    .fetch_all(&state.db)
    .await?;
    let tickets = sqlx::query_as::<_, (String, String, String, DateTime<Utc>)>(
        "select uuid::text, subject, status, created_at from tickets
         where user_id = $1 order by created_at desc",
    )
    .bind(user.id)
    .fetch_all(&state.db)
    .await?;

    let export = json!({
        "exported_at": Utc::now(),
        "account": {
            "id": user.id,
            "uuid": user.uuid,
            "username": user.username,
            "email": user.email,
            "name_first": user.name_first,
            "name_last": user.name_last,
            "is_admin": user.is_admin,
            "root_admin": user.root_admin,
            "server_limit": user.server_limit,
            "created_at": user.created_at,
        },
        "servers": servers.iter().map(|s| json!({
            "uuid": s.0, "name": s.1, "status": s.2, "suspended": s.3,
            "install_status": s.4, "memory_mb": s.5, "disk_mb": s.6,
            "cpu_percent": s.7, "created_at": s.8,
        })).collect::<Vec<_>>(),
        "api_keys": keys.iter().map(|k| json!({
            "id": k.0, "name": k.1, "identifier": k.2, "last_used_at": k.3,
            "expires_at": k.4, "created_at": k.5, "allowed_ips": k.6,
        })).collect::<Vec<_>>(),
        "sessions": sessions.iter().map(|s| json!({
            "id": s.0, "ip": s.1, "user_agent": s.2,
            "created_at": s.3, "expires_at": s.4,
        })).collect::<Vec<_>>(),
        "activity": activities.iter().map(|a| json!({
            "server": a.0, "event": a.1, "metadata": a.2, "created_at": a.3,
        })).collect::<Vec<_>>(),
        "tickets": tickets.iter().map(|t| json!({
            "uuid": t.0, "subject": t.1, "status": t.2, "created_at": t.3,
        })).collect::<Vec<_>>(),
    });

    let mut headers = HeaderMap::new();
    headers.insert(
        axum::http::header::CONTENT_DISPOSITION,
        axum::http::HeaderValue::from_static(
            "attachment; filename=\"blooming-account-export.json\"",
        ),
    );
    Ok((headers, Json(export)))
}

#[derive(Deserialize)]
pub struct DeleteAccountRequest {
    pub password: String,
}

async fn delete_account(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    jar: CookieJar,
    Json(request): Json<DeleteAccountRequest>,
) -> ApiResult<(CookieJar, Json<Value>)> {
    if auth.user.root_admin {
        return Err(ApiError::forbidden(
            "the root administrator account cannot be deleted",
        ));
    }
    if !verify_password(auth.user.password_hash.clone(), request.password).await {
        return Err(ApiError::forbidden("current password is incorrect"));
    }
    let owned: i64 = sqlx::query_scalar("select count(*) from servers where owner_id = $1")
        .bind(auth.user.id)
        .fetch_one(&state.db)
        .await?;
    if owned > 0 {
        return Err(ApiError::conflict(
            "delete or transfer your servers before deleting your account",
        ));
    }
    if auth.user.is_admin {
        let admins: i64 = sqlx::query_scalar(
            "select count(*) from users where (is_admin or root_admin) and id <> $1",
        )
        .bind(auth.user.id)
        .fetch_one(&state.db)
        .await?;
        if admins == 0 {
            return Err(ApiError::conflict(
                "you are the last administrator; promote another administrator first",
            ));
        }
    }
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "account.deleted",
        "user",
        auth.user.id,
        json!({ "username": auth.user.username }),
        &ip,
    )
    .await;
    sqlx::query("delete from users where id = $1")
        .bind(auth.user.id)
        .execute(&state.db)
        .await?;
    Ok((
        jar.remove(crate::auth::clear_session_cookie()),
        Json(helpers::ok(json!({ "deleted": true }))),
    ))
}

// ---------------------------------------------------------------------------
// Invite codes (admin)
// ---------------------------------------------------------------------------

fn invite_json(row: &(Uuid, String, Option<i32>, i32, Option<DateTime<Utc>>, DateTime<Utc>, Option<String>)) -> Value {
    json!({
        "id": row.0,
        "code": row.1,
        "max_uses": row.2,
        "uses": row.3,
        "expires_at": row.4,
        "created_at": row.5,
        "created_by": row.6,
        "exhausted": row.2.map(|max| row.3 >= max).unwrap_or(false),
        "expired": row.4.map(|at| at < Utc::now()).unwrap_or(false),
    })
}

async fn list_invites(
    State(state): State<AppState>,
    auth: AuthedUser,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let rows = sqlx::query_as::<_, (Uuid, String, Option<i32>, i32, Option<DateTime<Utc>>, DateTime<Utc>, Option<String>)>(
        "select i.id, i.code, i.max_uses, i.uses, i.expires_at, i.created_at, u.username
         from invite_codes i left join users u on u.id = i.created_by
         order by i.created_at desc",
    )
    .fetch_all(&state.db)
    .await?;
    let data: Vec<Value> = rows.iter().map(invite_json).collect();
    let total = data.len() as i64;
    Ok(Json(helpers::collection(data, total, 1, total.max(1))))
}

#[derive(Deserialize)]
pub struct CreateInviteRequest {
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub max_uses: Option<i32>,
    #[serde(default)]
    pub expires_in_days: Option<i64>,
}

async fn create_invite(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<CreateInviteRequest>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let code = match request.code.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        Some(code) => {
            let valid = (4..=64).contains(&code.len())
                && code
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
            if !valid {
                return Err(ApiError::validation(
                    "invite code must be 4-64 characters of letters, numbers, dashes or underscores",
                ));
            }
            code.to_string()
        }
        None => format!("BLM-{}", crate::crypto::random_hex(5).to_uppercase()),
    };
    if let Some(max) = request.max_uses {
        if !(1..=100000).contains(&max) {
            return Err(ApiError::validation(
                "max_uses must be between 1 and 100000",
            ));
        }
    }
    let expires_at = request
        .expires_in_days
        .filter(|days| *days > 0)
        .map(|days| Utc::now() + chrono::Duration::days(days.min(3650)));
    let exists: bool = sqlx::query_scalar("select exists(select 1 from invite_codes where code = $1)")
        .bind(&code)
        .fetch_one(&state.db)
        .await?;
    if exists {
        return Err(ApiError::conflict("an invite code with this value already exists"));
    }
    let row = sqlx::query_as::<_, (Uuid, String, Option<i32>, i32, Option<DateTime<Utc>>, DateTime<Utc>, Option<String>)>(
        "insert into invite_codes (code, max_uses, expires_at, created_by)
         values ($1, $2, $3, $4)
         returning id, code, max_uses, uses, expires_at, created_at,
                   (select username from users where id = $4)",
    )
    .bind(&code)
    .bind(request.max_uses)
    .bind(expires_at)
    .bind(auth.user.id)
    .fetch_one(&state.db)
    .await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "invite.created",
        "invite",
        row.0,
        json!({ "code": code, "max_uses": request.max_uses }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(invite_json(&row))))
}

async fn delete_invite(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    auth.require_admin()?;
    let invite_id = helpers::parse_uuid(&id, "invite id")?;
    let result = sqlx::query("delete from invite_codes where id = $1")
        .bind(invite_id)
        .execute(&state.db)
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found("invite code not found"));
    }
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "invite.deleted",
        "invite",
        invite_id,
        json!({}),
        &ip,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Admin user tools: servers, session revocation, impersonation
// ---------------------------------------------------------------------------

async fn admin_user_servers(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let user_id = helpers::parse_uuid(&id, "user id")?;
    let exists: bool =
        sqlx::query_scalar("select exists(select 1 from users where id = $1)")
            .bind(user_id)
            .fetch_one(&state.db)
            .await?;
    if !exists {
        return Err(ApiError::not_found("user not found"));
    }
    let rows = sqlx::query_as::<_, (String, String, String, bool, String, i32, i32, i32, String, String, DateTime<Utc>)>(
        "select s.uuid::text, s.name, s.status, s.suspended, s.install_status,
                s.memory_mb, s.disk_mb, s.cpu_percent, n.name, e.name, s.created_at
         from servers s
         join nodes n on n.id = s.node_id
         join eggs e on e.id = s.egg_id
         where s.owner_id = $1
         order by s.created_at desc",
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await?;
    let data: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "uuid": r.0, "name": r.1, "status": r.2, "suspended": r.3,
                "install_status": r.4, "memory_mb": r.5, "disk_mb": r.6,
                "cpu_percent": r.7, "node": r.8, "egg": r.9, "created_at": r.10,
            })
        })
        .collect();
    let total = data.len() as i64;
    Ok(Json(helpers::collection(data, total, 1, total.max(1))))
}

async fn admin_revoke_sessions(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let user_id = helpers::parse_uuid(&id, "user id")?;
    let exists: bool =
        sqlx::query_scalar("select exists(select 1 from users where id = $1)")
            .bind(user_id)
            .fetch_one(&state.db)
            .await?;
    if !exists {
        return Err(ApiError::not_found("user not found"));
    }
    let result = sqlx::query("delete from sessions where user_id = $1")
        .bind(user_id)
        .execute(&state.db)
        .await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "user.sessions_revoked",
        "user",
        user_id,
        json!({ "revoked": result.rows_affected() }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(
        json!({ "revoked": result.rows_affected() }),
    )))
}

async fn impersonate(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
    jar: CookieJar,
) -> ApiResult<(CookieJar, Json<Value>)> {
    auth.require_admin()?;
    let user_id = helpers::parse_uuid(&id, "user id")?;
    if user_id == auth.user.id {
        return Err(ApiError::validation("you cannot impersonate yourself"));
    }
    let target = sqlx::query_as::<_, crate::models::User>(
        "select id, uuid, username, email, name_first, name_last, password_hash,
                is_admin, root_admin, suspended, server_limit, memory_limit_mb,
                disk_limit_mb, cpu_limit, created_at, updated_at
         from users where id = $1",
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("user not found"))?;
    if target.root_admin && !auth.user.root_admin {
        return Err(ApiError::forbidden(
            "only a root administrator can impersonate another root administrator",
        ));
    }
    if target.suspended {
        return Err(ApiError::conflict("this account is suspended"));
    }
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    let user_agent = helpers::user_agent(&headers);
    let (token, _session) = create_session(
        &state.db,
        target.id,
        &ip,
        &user_agent,
        state.cfg.session_lifetime_hours,
    )
    .await?;
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "user.impersonated",
        "user",
        target.id,
        json!({ "username": target.username }),
        &ip,
    )
    .await;
    let cookie = session_cookie(&state.cfg, token, state.cfg.session_lifetime_hours);
    Ok((
        jar.add(cookie),
        Json(helpers::ok(json!({
            "user": target,
            "impersonated_by": auth.user.username,
        }))),
    ))
}

// ---------------------------------------------------------------------------
// Node metric history
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct MetricsQuery {
    #[serde(default)]
    pub hours: Option<i64>,
}

async fn node_metrics(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    Query(query): Query<MetricsQuery>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let node_id = helpers::parse_uuid(&id, "node id")?;
    let exists: bool =
        sqlx::query_scalar("select exists(select 1 from nodes where id = $1)")
            .bind(node_id)
            .fetch_one(&state.db)
            .await?;
    if !exists {
        return Err(ApiError::not_found("node not found"));
    }
    let hours = query.hours.unwrap_or(24).clamp(1, 168) as i32;
    let rows = sqlx::query_as::<_, (DateTime<Utc>, i32, i32, f64, i64, i64)>(
        "select recorded_at, servers_total, servers_running, cpu_percent,
                memory_bytes, disk_bytes
         from node_metric_samples
         where node_id = $1 and recorded_at > now() - make_interval(hours => $2)
         order by recorded_at asc
         limit 2000",
    )
    .bind(node_id)
    .bind(hours)
    .fetch_all(&state.db)
    .await?;
    let data: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "recorded_at": r.0,
                "servers_total": r.1,
                "servers_running": r.2,
                "cpu_percent": r.3,
                "memory_bytes": r.4,
                "disk_bytes": r.5,
            })
        })
        .collect();
    Ok(Json(helpers::ok(json!({ "hours": hours, "samples": data }))))
}

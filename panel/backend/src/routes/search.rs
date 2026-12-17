//! Global search across servers, tickets, users, eggs and nodes.

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::FromRow;

use crate::auth::AuthedUser;
use crate::error::ApiResult;
use crate::helpers;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/client/search", get(search))
}

#[derive(Deserialize)]
struct SearchQuery {
    #[serde(default)]
    q: Option<String>,
}

#[derive(Debug, FromRow, serde::Serialize)]
struct ServerHit {
    uuid: uuid::Uuid,
    name: String,
    status: String,
    suspended: bool,
    node_name: String,
}

#[derive(Debug, FromRow, serde::Serialize)]
struct TicketHit {
    uuid: uuid::Uuid,
    subject: String,
    status: String,
    owner_username: String,
}

#[derive(Debug, FromRow, serde::Serialize)]
struct UserHit {
    id: uuid::Uuid,
    username: String,
    email: String,
    name: String,
}

#[derive(Debug, FromRow, serde::Serialize)]
struct EggHit {
    id: uuid::Uuid,
    name: String,
}

#[derive(Debug, FromRow, serde::Serialize)]
struct NodeHit {
    id: uuid::Uuid,
    name: String,
    fqdn: String,
    maintenance: bool,
}

/// Builds a safe `%term%` LIKE pattern with `\` as the escape character, so
/// user supplied `%` and `_` match literally.
fn like_pattern(term: &str) -> String {
    let escaped = term
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

async fn search(
    State(state): State<AppState>,
    auth: AuthedUser,
    Query(query): Query<SearchQuery>,
) -> ApiResult<Json<Value>> {
    let term: String = query
        .q
        .unwrap_or_default()
        .trim()
        .chars()
        .take(100)
        .collect();
    if term.chars().count() < 2 {
        return Ok(Json(helpers::ok(json!({
            "servers": [],
            "tickets": [],
            "users": [],
            "eggs": [],
            "nodes": [],
        }))));
    }

    let pattern = like_pattern(&term);
    let is_admin = auth.user.is_admin || auth.user.root_admin;

    let servers = sqlx::query_as::<_, ServerHit>(
        "select s.uuid, s.name, s.status, s.suspended, n.name as node_name
         from servers s
         join nodes n on n.id = s.node_id
         where (s.owner_id = $1 or $2 or exists (
                   select 1 from server_subusers su
                   where su.server_id = s.id and su.user_id = $1
               ))
           and (s.name ilike $3 escape '\\' or s.uuid_short ilike $3 escape '\\')
         order by s.name
         limit 8",
    )
    .bind(auth.user.id)
    .bind(is_admin)
    .bind(&pattern)
    .fetch_all(&state.db)
    .await?;

    let tickets = sqlx::query_as::<_, TicketHit>(
        "select t.uuid, t.subject, t.status, u.username as owner_username
         from tickets t
         join users u on u.id = t.user_id
         where ($1 or t.user_id = $2)
           and (t.subject ilike $3 escape '\\' or t.uuid::text ilike $3 escape '\\')
         order by t.updated_at desc
         limit 5",
    )
    .bind(is_admin)
    .bind(auth.user.id)
    .bind(&pattern)
    .fetch_all(&state.db)
    .await?;

    let (users, eggs, nodes) = if is_admin {
        let users = sqlx::query_as::<_, UserHit>(
            "select u.id, u.username, u.email,
                    coalesce(nullif(trim(u.name_first || ' ' || u.name_last), ''), u.username) as name
             from users u
             where u.username ilike $1 escape '\\'
                or u.email ilike $1 escape '\\'
                or u.name_first ilike $1 escape '\\'
                or u.name_last ilike $1 escape '\\'
                or (u.name_first || ' ' || u.name_last) ilike $1 escape '\\'
             order by u.username
             limit 5",
        )
        .bind(&pattern)
        .fetch_all(&state.db)
        .await?;

        let eggs = sqlx::query_as::<_, EggHit>(
            "select id, name from eggs
             where name ilike $1 escape '\\'
             order by name
             limit 5",
        )
        .bind(&pattern)
        .fetch_all(&state.db)
        .await?;

        let nodes = sqlx::query_as::<_, NodeHit>(
            "select id, name, fqdn, maintenance from nodes
             where name ilike $1 escape '\\' or fqdn ilike $1 escape '\\'
             order by name
             limit 5",
        )
        .bind(&pattern)
        .fetch_all(&state.db)
        .await?;

        (users, eggs, nodes)
    } else {
        (Vec::new(), Vec::new(), Vec::new())
    };

    Ok(Json(helpers::ok(json!({
        "servers": servers,
        "tickets": tickets,
        "users": users,
        "eggs": eggs,
        "nodes": nodes,
    }))))
}

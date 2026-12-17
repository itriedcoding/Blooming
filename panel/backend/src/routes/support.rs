use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::auth::AuthedUser;
use crate::error::{ApiError, ApiResult};
use crate::helpers;
use crate::state::AppState;

const TICKET_STATUSES: [&str; 4] = ["open", "pending", "resolved", "closed"];
const TICKET_PRIORITIES: [&str; 4] = ["low", "normal", "high", "urgent"];
const TICKET_CATEGORIES: [&str; 4] = ["general", "technical", "billing", "abuse"];
const ANNOUNCEMENT_LEVELS: [&str; 3] = ["info", "warning", "critical"];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/client/tickets", get(list_my_tickets).post(create_ticket))
        .route("/client/tickets/{uuid}", get(my_ticket_detail))
        .route("/client/tickets/{uuid}/replies", post(reply_to_ticket))
        .route("/client/tickets/{uuid}/close", post(close_ticket))
        .route("/client/announcements", get(list_announcements))
        .route(
            "/client/announcements/{id}/dismiss",
            post(dismiss_announcement),
        )
        .route("/client/notifications", get(list_notifications))
        .route(
            "/client/notifications/read-all",
            post(read_all_notifications),
        )
        .route("/client/notifications/{id}/read", post(read_notification))
        .route("/client/notifications/{id}", delete(delete_notification))
        .route("/admin/tickets", get(admin_list_tickets))
        .route(
            "/admin/tickets/{uuid}",
            get(admin_ticket_detail)
                .patch(update_ticket)
                .delete(delete_ticket),
        )
        .route("/admin/tickets/{uuid}/replies", post(admin_reply))
        .route(
            "/admin/announcements",
            get(admin_list_announcements).post(create_announcement),
        )
        .route(
            "/admin/announcements/{id}",
            patch(update_announcement).delete(delete_announcement),
        )
        .route(
            "/admin/ticket-canned-responses",
            get(list_canned_responses).post(create_canned_response),
        )
        .route(
            "/admin/ticket-canned-responses/{id}",
            patch(update_canned_response).delete(delete_canned_response),
        )
}

const TICKET_SELECT: &str = "
    select t.id, t.uuid, t.user_id, t.server_id, t.subject, t.category, t.priority,
           t.status, t.assigned_to, t.created_at, t.updated_at, t.last_reply_at,
           (select count(*) from ticket_replies r where r.ticket_id = t.id) as reply_count,
           u.username as owner_username, u.email as owner_email,
           u.name_first as owner_first, u.name_last as owner_last,
           s.name as server_name, a.username as assigned_name
    from tickets t
    join users u on u.id = t.user_id
    left join servers s on s.id = t.server_id
    left join users a on a.id = t.assigned_to
";

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Ticket {
    pub id: Uuid,
    pub uuid: Uuid,
    pub user_id: Uuid,
    pub server_id: Option<Uuid>,
    pub subject: String,
    pub category: String,
    pub priority: String,
    pub status: String,
    pub assigned_to: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub last_reply_at: Option<DateTime<Utc>>,
    pub reply_count: i64,
    pub owner_username: String,
    pub owner_email: String,
    pub owner_first: String,
    pub owner_last: String,
    pub server_name: Option<String>,
    pub assigned_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct TicketReply {
    pub id: i64,
    pub ticket_id: Uuid,
    pub user_id: Option<Uuid>,
    pub author_name: String,
    pub is_staff: bool,
    pub body: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Announcement {
    pub id: Uuid,
    pub title: String,
    pub body: String,
    pub level: String,
    pub active: bool,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub creator_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Notification {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub link: Option<String>,
    pub read_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
struct PageQuery {
    page: Option<i64>,
    per_page: Option<i64>,
    status: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AdminTicketQuery {
    page: Option<i64>,
    per_page: Option<i64>,
    status: Option<String>,
    priority: Option<String>,
    search: Option<String>,
}

#[derive(Debug, Deserialize)]
struct NotificationQuery {
    page: Option<i64>,
    per_page: Option<i64>,
    unread: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct CreateTicketRequest {
    pub subject: String,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub priority: Option<String>,
    #[serde(default, alias = "server_id")]
    pub server_uuid: Option<String>,
    pub body: String,
}

#[derive(Debug, Deserialize)]
pub struct ReplyRequest {
    pub body: String,
}

#[derive(Debug, Deserialize)]
pub struct AdminReplyRequest {
    pub body: String,
    #[serde(default)]
    pub status: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateTicketRequest {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub priority: Option<String>,
    #[serde(default)]
    pub assigned_to: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct AnnouncementRequest {
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub level: Option<String>,
    #[serde(default)]
    pub active: Option<bool>,
    #[serde(default)]
    pub ends_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize)]
pub struct AnnouncementUpdate {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub level: Option<String>,
    #[serde(default)]
    pub active: Option<bool>,
    #[serde(default)]
    pub ends_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub clear_ends_at: Option<bool>,
}

fn one_of(value: &str, allowed: &[&str], field: &str) -> ApiResult<String> {
    let value = value.trim().to_lowercase();
    if allowed.contains(&value.as_str()) {
        Ok(value)
    } else {
        Err(ApiError::validation(format!(
            "{field} must be one of: {}",
            allowed.join(", ")
        )))
    }
}

fn optional_one_of(
    value: Option<&String>,
    allowed: &[&str],
    field: &str,
) -> ApiResult<Option<String>> {
    match value
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
    {
        Some(value) => Ok(Some(one_of(value, allowed, field)?)),
        None => Ok(None),
    }
}

fn ticket_filter(value: Option<&String>) -> ApiResult<String> {
    Ok(optional_one_of(value, &TICKET_STATUSES, "status")?.unwrap_or_default())
}

/// Inserts an in-panel notification. Preference opt-outs recorded by the
/// account security page (`notification_preferences.events`) are honoured.
pub async fn push_notification(
    db: &PgPool,
    user_id: Uuid,
    kind: &str,
    title: &str,
    body: &str,
    link: Option<&str>,
) {
    let disabled: Result<bool, sqlx::Error> = sqlx::query_scalar(
        "select coalesce(
             (select (p.events ->> $2) = 'false'
              from notification_preferences p where p.user_id = $1),
             false)",
    )
    .bind(user_id)
    .bind(kind)
    .fetch_one(db)
    .await;

    if matches!(disabled, Ok(true)) {
        return;
    }

    let result = sqlx::query(
        "insert into notifications (user_id, kind, title, body, link)
         values ($1, $2, $3, $4, $5)",
    )
    .bind(user_id)
    .bind(kind)
    .bind(title)
    .bind(body)
    .bind(link)
    .execute(db)
    .await;

    if let Err(err) = result {
        tracing::warn!(error = %err, kind, "unable to write notification");
    }
}

async fn notify_admins(db: &PgPool, title: &str, body: &str, link: Option<&str>) {
    let result = sqlx::query(
        "insert into notifications (user_id, kind, title, body, link)
         select u.id, 'ticket', $1, $2, $3 from users u
         where (u.is_admin or u.root_admin) and not u.suspended",
    )
    .bind(title)
    .bind(body)
    .bind(link)
    .execute(db)
    .await;
    if let Err(err) = result {
        tracing::warn!(error = %err, "unable to notify administrators");
    }
}

async fn notify_all_users(db: &PgPool, title: &str, body: &str, link: Option<&str>) {
    let result = sqlx::query(
        "insert into notifications (user_id, kind, title, body, link)
         select u.id, 'announcement', $1, $2, $3 from users u
         where not u.suspended
           and coalesce(
               (select (p.events ->> 'announcement') = 'false'
                from notification_preferences p where p.user_id = u.id),
               false) = false",
    )
    .bind(title)
    .bind(body)
    .bind(link)
    .execute(db)
    .await;
    if let Err(err) = result {
        tracing::warn!(error = %err, "unable to broadcast announcement notification");
    }
}

async fn load_ticket_by_uuid(db: &PgPool, uuid: &str) -> ApiResult<Ticket> {
    let uuid = Uuid::parse_str(uuid).map_err(|_| ApiError::not_found("ticket not found"))?;
    sqlx::query_as::<_, Ticket>(&format!("{TICKET_SELECT} where t.uuid = $1"))
        .bind(uuid)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| ApiError::not_found("ticket not found"))
}

async fn load_ticket_by_id(db: &PgPool, id: Uuid) -> ApiResult<Ticket> {
    sqlx::query_as::<_, Ticket>(&format!("{TICKET_SELECT} where t.id = $1"))
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| ApiError::not_found("ticket not found"))
}

async fn replies_for(db: &PgPool, ticket_id: Uuid) -> ApiResult<Vec<TicketReply>> {
    Ok(sqlx::query_as::<_, TicketReply>(
        "select id, ticket_id, user_id, author_name, is_staff, body, created_at
         from ticket_replies where ticket_id = $1 order by created_at asc, id asc",
    )
    .bind(ticket_id)
    .fetch_all(db)
    .await?)
}

fn detail(ticket: Ticket, replies: Vec<TicketReply>) -> Value {
    json!({ "ticket": ticket, "replies": replies })
}

fn display_name(user: &crate::models::User) -> String {
    let name = user.name();
    if name.trim().is_empty() {
        user.username.clone()
    } else {
        name
    }
}

async fn list_my_tickets(
    State(state): State<AppState>,
    auth: AuthedUser,
    Query(query): Query<PageQuery>,
) -> ApiResult<Json<Value>> {
    let status = ticket_filter(query.status.as_ref())?;
    let (page, per_page, offset) = helpers::page_params(query.page, query.per_page);

    let total: i64 = sqlx::query_scalar(
        "select count(*) from tickets t where t.user_id = $1 and ($2 = '' or t.status = $2)",
    )
    .bind(auth.user.id)
    .bind(&status)
    .fetch_one(&state.db)
    .await?;

    let tickets = sqlx::query_as::<_, Ticket>(&format!(
        "{TICKET_SELECT} where t.user_id = $1 and ($2 = '' or t.status = $2)
         order by t.updated_at desc limit $3 offset $4"
    ))
    .bind(auth.user.id)
    .bind(&status)
    .bind(per_page)
    .bind(offset)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(helpers::collection(tickets, total, page, per_page)))
}

async fn create_ticket(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<CreateTicketRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let subject = helpers::validate_name(&request.subject, "subject", 4, 140)?;
    let body = helpers::validate_name(&request.body, "message", 10, 5000)?;
    let category = optional_one_of(request.category.as_ref(), &TICKET_CATEGORIES, "category")?
        .unwrap_or_else(|| "general".to_string());
    let priority = optional_one_of(request.priority.as_ref(), &TICKET_PRIORITIES, "priority")?
        .unwrap_or_else(|| "normal".to_string());

    let server_id = match request
        .server_uuid
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(value) => {
            let uuid = Uuid::parse_str(value)
                .map_err(|_| ApiError::validation("server_id is not a valid UUID"))?;
            let row: Option<(Uuid, String)> = sqlx::query_as(
                "select s.id, s.name from servers s
                 where s.uuid = $1
                   and (s.owner_id = $2
                        or exists (select 1 from server_subusers su
                                   where su.server_id = s.id and su.user_id = $2))",
            )
            .bind(uuid)
            .bind(auth.user.id)
            .fetch_optional(&state.db)
            .await?;
            let (id, name) = row.ok_or_else(|| ApiError::not_found("server not found"))?;
            Some((id, name))
        }
        None => None,
    };

    let ticket = sqlx::query_as::<_, (Uuid, Uuid)>(
        "insert into tickets (user_id, server_id, subject, category, priority)
         values ($1, $2, $3, $4, $5) returning id, uuid",
    )
    .bind(auth.user.id)
    .bind(server_id.as_ref().map(|(id, _)| *id))
    .bind(&subject)
    .bind(&category)
    .bind(&priority)
    .fetch_one(&state.db)
    .await?;

    let author = display_name(&auth.user);
    sqlx::query(
        "insert into ticket_replies (ticket_id, user_id, author_name, is_staff, body)
         values ($1, $2, $3, false, $4)",
    )
    .bind(ticket.0)
    .bind(auth.user.id)
    .bind(&author)
    .bind(&body)
    .execute(&state.db)
    .await?;

    sqlx::query("update tickets set last_reply_at = now(), updated_at = now() where id = $1")
        .bind(ticket.0)
        .execute(&state.db)
        .await?;

    notify_admins(
        &state.db,
        &format!("New ticket: {subject}"),
        &format!("{} opened a {} priority ticket.", author, priority.as_str()),
        Some("/admin/support"),
    )
    .await;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "ticket.created",
        "ticket",
        ticket.1,
        json!({ "subject": subject, "category": category, "priority": priority, "server": server_id.map(|(_, name)| name) }),
        &ip,
    )
    .await;

    let ticket = load_ticket_by_id(&state.db, ticket.0).await?;
    Ok((StatusCode::CREATED, Json(helpers::ok(ticket))))
}

async fn my_ticket_detail(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let ticket = load_ticket_by_uuid(&state.db, &uuid).await?;
    if ticket.user_id != auth.user.id && !(auth.user.is_admin || auth.user.root_admin) {
        return Err(ApiError::not_found("ticket not found"));
    }
    let replies = replies_for(&state.db, ticket.id).await?;
    Ok(Json(helpers::ok(detail(ticket, replies))))
}

async fn reply_to_ticket(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<ReplyRequest>,
) -> ApiResult<Json<Value>> {
    let ticket = load_ticket_by_uuid(&state.db, &uuid).await?;
    if ticket.user_id != auth.user.id {
        return Err(ApiError::not_found("ticket not found"));
    }
    if ticket.status == "closed" {
        return Err(ApiError::conflict("this ticket is closed"));
    }
    let body = helpers::validate_name(&request.body, "message", 2, 5000)?;

    sqlx::query(
        "insert into ticket_replies (ticket_id, user_id, author_name, is_staff, body)
         values ($1, $2, $3, false, $4)",
    )
    .bind(ticket.id)
    .bind(auth.user.id)
    .bind(display_name(&auth.user))
    .bind(&body)
    .execute(&state.db)
    .await?;

    let next_status = if ticket.status == "resolved" {
        "open"
    } else {
        ticket.status.as_str()
    };
    sqlx::query(
        "update tickets set status = $2, last_reply_at = now(), updated_at = now() where id = $1",
    )
    .bind(ticket.id)
    .bind(next_status)
    .execute(&state.db)
    .await?;

    notify_admins(
        &state.db,
        &format!("Reply on: {}", ticket.subject),
        &format!(
            "{} replied to ticket #{}",
            display_name(&auth.user),
            &ticket.uuid.to_string()[..8]
        ),
        Some("/admin/support"),
    )
    .await;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "ticket.replied",
        "ticket",
        ticket.uuid,
        json!({ "from": "client" }),
        &ip,
    )
    .await;

    let ticket = load_ticket_by_id(&state.db, ticket.id).await?;
    let replies = replies_for(&state.db, ticket.id).await?;
    Ok(Json(helpers::ok(detail(ticket, replies))))
}

async fn close_ticket(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let ticket = load_ticket_by_uuid(&state.db, &uuid).await?;
    if ticket.user_id != auth.user.id {
        return Err(ApiError::not_found("ticket not found"));
    }
    if ticket.status != "closed" {
        sqlx::query("update tickets set status = 'closed', updated_at = now() where id = $1")
            .bind(ticket.id)
            .execute(&state.db)
            .await?;
    }
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "ticket.closed",
        "ticket",
        ticket.uuid,
        json!({ "subject": ticket.subject }),
        &ip,
    )
    .await;
    let ticket = load_ticket_by_id(&state.db, ticket.id).await?;
    Ok(Json(helpers::ok(ticket)))
}

async fn list_announcements(
    State(state): State<AppState>,
    auth: AuthedUser,
) -> ApiResult<Json<Value>> {
    let announcements = sqlx::query_as::<_, Announcement>(
        "select a.id, a.title, a.body, a.level, a.active, a.starts_at, a.ends_at,
                a.created_at, u.username as creator_name
         from announcements a left join users u on u.id = a.created_by
         where a.active and a.starts_at <= now() and (a.ends_at is null or a.ends_at > now())
           and not exists (select 1 from announcement_dismissals d
                           where d.announcement_id = a.id and d.user_id = $1)
         order by a.created_at desc limit 10",
    )
    .bind(auth.user.id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(helpers::ok(announcements)))
}

async fn dismiss_announcement(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let id = Uuid::parse_str(&id).map_err(|_| ApiError::not_found("announcement not found"))?;
    let exists: bool =
        sqlx::query_scalar("select exists (select 1 from announcements where id = $1)")
            .bind(id)
            .fetch_one(&state.db)
            .await?;
    if !exists {
        return Err(ApiError::not_found("announcement not found"));
    }
    sqlx::query(
        "insert into announcement_dismissals (announcement_id, user_id) values ($1, $2)
         on conflict (announcement_id, user_id) do nothing",
    )
    .bind(id)
    .bind(auth.user.id)
    .execute(&state.db)
    .await?;
    Ok(Json(helpers::ok(true)))
}

async fn list_notifications(
    State(state): State<AppState>,
    auth: AuthedUser,
    Query(query): Query<NotificationQuery>,
) -> ApiResult<Json<Value>> {
    let (page, per_page, offset) = helpers::page_params(query.page, query.per_page);
    let unread_only = query.unread.unwrap_or(0) != 0;

    let total: i64 = sqlx::query_scalar(
        "select count(*) from notifications
         where user_id = $1 and (not $2 or read_at is null)",
    )
    .bind(auth.user.id)
    .bind(unread_only)
    .fetch_one(&state.db)
    .await?;

    let unread: i64 = sqlx::query_scalar(
        "select count(*) from notifications where user_id = $1 and read_at is null",
    )
    .bind(auth.user.id)
    .fetch_one(&state.db)
    .await?;

    let items = sqlx::query_as::<_, Notification>(
        "select id, kind, title, body, link, read_at, created_at
         from notifications
         where user_id = $1 and (not $2 or read_at is null)
         order by created_at desc, id desc limit $3 offset $4",
    )
    .bind(auth.user.id)
    .bind(unread_only)
    .bind(per_page)
    .bind(offset)
    .fetch_all(&state.db)
    .await?;

    let mut payload = helpers::collection(items, total, page, per_page);
    if let Some(meta) = payload.get_mut("meta").and_then(Value::as_object_mut) {
        meta.insert("unread".into(), json!(unread));
    }
    Ok(Json(payload))
}

async fn read_notification(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let result = sqlx::query(
        "update notifications set read_at = now()
         where id = $1 and user_id = $2 and read_at is null",
    )
    .bind(id)
    .bind(auth.user.id)
    .execute(&state.db)
    .await?;
    if result.rows_affected() == 0 {
        let exists: bool = sqlx::query_scalar(
            "select exists (select 1 from notifications where id = $1 and user_id = $2)",
        )
        .bind(id)
        .bind(auth.user.id)
        .fetch_one(&state.db)
        .await?;
        if !exists {
            return Err(ApiError::not_found("notification not found"));
        }
    }
    Ok(Json(helpers::ok(true)))
}

async fn read_all_notifications(
    State(state): State<AppState>,
    auth: AuthedUser,
) -> ApiResult<Json<Value>> {
    let result = sqlx::query(
        "update notifications set read_at = now() where user_id = $1 and read_at is null",
    )
    .bind(auth.user.id)
    .execute(&state.db)
    .await?;
    Ok(Json(helpers::ok(
        json!({ "updated": result.rows_affected() }),
    )))
}

async fn delete_notification(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    let result = sqlx::query("delete from notifications where id = $1 and user_id = $2")
        .bind(id)
        .bind(auth.user.id)
        .execute(&state.db)
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found("notification not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn admin_list_tickets(
    State(state): State<AppState>,
    auth: AuthedUser,
    Query(query): Query<AdminTicketQuery>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let (page, per_page, offset) = helpers::page_params(query.page, query.per_page);
    let status = ticket_filter(query.status.as_ref())?;
    let priority = optional_one_of(query.priority.as_ref(), &TICKET_PRIORITIES, "priority")?
        .unwrap_or_default();
    let search = format!("%{}%", query.search.as_deref().unwrap_or_default().trim());

    let total: i64 = sqlx::query_scalar(
        "select count(*) from tickets t join users u on u.id = t.user_id
         where ($1 = '' or t.status = $1)
           and ($2 = '' or t.priority = $2)
           and ($3 = '%%' or t.subject ilike $3 or u.username ilike $3 or u.email ilike $3)",
    )
    .bind(&status)
    .bind(&priority)
    .bind(&search)
    .fetch_one(&state.db)
    .await?;

    let tickets = sqlx::query_as::<_, Ticket>(&format!(
        "{TICKET_SELECT}
         where ($1 = '' or t.status = $1)
           and ($2 = '' or t.priority = $2)
           and ($3 = '%%' or t.subject ilike $3 or u.username ilike $3 or u.email ilike $3)
         order by t.updated_at desc limit $4 offset $5"
    ))
    .bind(&status)
    .bind(&priority)
    .bind(&search)
    .bind(per_page)
    .bind(offset)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(helpers::collection(tickets, total, page, per_page)))
}

async fn admin_ticket_detail(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let ticket = load_ticket_by_uuid(&state.db, &uuid).await?;
    let replies = replies_for(&state.db, ticket.id).await?;
    Ok(Json(helpers::ok(detail(ticket, replies))))
}

async fn admin_reply(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<AdminReplyRequest>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let ticket = load_ticket_by_uuid(&state.db, &uuid).await?;
    let body = helpers::validate_name(&request.body, "message", 2, 5000)?;
    let status = optional_one_of(request.status.as_ref(), &TICKET_STATUSES, "status")?;

    sqlx::query(
        "insert into ticket_replies (ticket_id, user_id, author_name, is_staff, body)
         values ($1, $2, $3, true, $4)",
    )
    .bind(ticket.id)
    .bind(auth.user.id)
    .bind(display_name(&auth.user))
    .bind(&body)
    .execute(&state.db)
    .await?;

    let next_status = status.unwrap_or_else(|| {
        if ticket.status == "open" {
            "pending".to_string()
        } else {
            ticket.status.clone()
        }
    });
    sqlx::query(
        "update tickets set status = $2, last_reply_at = now(), updated_at = now(),
                assigned_to = coalesce(assigned_to, $3)
         where id = $1",
    )
    .bind(ticket.id)
    .bind(&next_status)
    .bind(auth.user.id)
    .execute(&state.db)
    .await?;

    push_notification(
        &state.db,
        ticket.user_id,
        "ticket",
        &format!("Support replied: {}", ticket.subject),
        &body.chars().take(180).collect::<String>(),
        Some("/support"),
    )
    .await;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "ticket.replied",
        "ticket",
        ticket.uuid,
        json!({ "from": "staff", "status": next_status }),
        &ip,
    )
    .await;

    let ticket = load_ticket_by_id(&state.db, ticket.id).await?;
    let replies = replies_for(&state.db, ticket.id).await?;
    Ok(Json(helpers::ok(detail(ticket, replies))))
}

async fn update_ticket(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<UpdateTicketRequest>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let ticket = load_ticket_by_uuid(&state.db, &uuid).await?;
    let status = optional_one_of(request.status.as_ref(), &TICKET_STATUSES, "status")?;
    let priority = optional_one_of(request.priority.as_ref(), &TICKET_PRIORITIES, "priority")?;

    let assigned_to = match request.assigned_to.as_deref().map(str::trim) {
        None | Some("") => ticket.assigned_to,
        Some("none") | Some("null") => None,
        Some("me") => Some(auth.user.id),
        Some(value) => {
            let id = Uuid::parse_str(value)
                .map_err(|_| ApiError::validation("assigned_to is not a valid UUID"))?;
            let exists: bool =
                sqlx::query_scalar("select exists (select 1 from users where id = $1)")
                    .bind(id)
                    .fetch_one(&state.db)
                    .await?;
            if !exists {
                return Err(ApiError::validation("assigned_to user does not exist"));
            }
            Some(id)
        }
    };

    sqlx::query(
        "update tickets set status = coalesce($2, status), priority = coalesce($3, priority),
                assigned_to = $4, updated_at = now()
         where id = $1",
    )
    .bind(ticket.id)
    .bind(status.as_deref())
    .bind(priority.as_deref())
    .bind(assigned_to)
    .execute(&state.db)
    .await?;

    if status.as_deref() == Some("resolved") && ticket.status != "resolved" {
        push_notification(
            &state.db,
            ticket.user_id,
            "ticket",
            &format!("Ticket resolved: {}", ticket.subject),
            "Support marked your ticket as resolved. Reply to reopen it.",
            Some("/support"),
        )
        .await;
    }

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "ticket.updated",
        "ticket",
        ticket.uuid,
        json!({ "status": status, "priority": priority, "assigned_to": assigned_to }),
        &ip,
    )
    .await;

    let ticket = load_ticket_by_id(&state.db, ticket.id).await?;
    Ok(Json(helpers::ok(ticket)))
}

async fn delete_ticket(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    auth.require_admin()?;
    let ticket = load_ticket_by_uuid(&state.db, &uuid).await?;
    sqlx::query("delete from tickets where id = $1")
        .bind(ticket.id)
        .execute(&state.db)
        .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "ticket.deleted",
        "ticket",
        ticket.uuid,
        json!({ "subject": ticket.subject }),
        &ip,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

async fn admin_list_announcements(
    State(state): State<AppState>,
    auth: AuthedUser,
    Query(query): Query<PageQuery>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let (page, per_page, offset) = helpers::page_params(query.page, query.per_page);

    let total: i64 = sqlx::query_scalar("select count(*) from announcements")
        .fetch_one(&state.db)
        .await?;

    let items = sqlx::query_as::<_, Announcement>(
        "select a.id, a.title, a.body, a.level, a.active, a.starts_at, a.ends_at,
                a.created_at, u.username as creator_name
         from announcements a left join users u on u.id = a.created_by
         order by a.active desc, a.created_at desc limit $1 offset $2",
    )
    .bind(per_page)
    .bind(offset)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(helpers::collection(items, total, page, per_page)))
}

async fn create_announcement(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<AnnouncementRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    auth.require_admin()?;
    let title = helpers::validate_name(&request.title, "title", 4, 140)?;
    let body = helpers::validate_name(&request.body, "body", 5, 4000)?;
    let level = optional_one_of(request.level.as_ref(), &ANNOUNCEMENT_LEVELS, "level")?
        .unwrap_or_else(|| "info".to_string());
    let active = request.active.unwrap_or(true);

    if let Some(ends_at) = request.ends_at {
        if ends_at <= Utc::now() {
            return Err(ApiError::validation("ends_at must be in the future"));
        }
    }

    let id: Uuid = sqlx::query_scalar(
        "insert into announcements (title, body, level, active, ends_at, created_by)
         values ($1, $2, $3, $4, $5, $6) returning id",
    )
    .bind(&title)
    .bind(&body)
    .bind(&level)
    .bind(active)
    .bind(request.ends_at)
    .bind(auth.user.id)
    .fetch_one(&state.db)
    .await?;

    if active {
        notify_all_users(&state.db, &title, &body, Some("/")).await;
    }

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "announcement.created",
        "announcement",
        id,
        json!({ "title": title, "level": level, "active": active }),
        &ip,
    )
    .await;

    let announcement = load_announcement(&state.db, id).await?;
    Ok((StatusCode::CREATED, Json(helpers::ok(announcement))))
}

async fn load_announcement(db: &PgPool, id: Uuid) -> ApiResult<Announcement> {
    sqlx::query_as::<_, Announcement>(
        "select a.id, a.title, a.body, a.level, a.active, a.starts_at, a.ends_at,
                a.created_at, u.username as creator_name
         from announcements a left join users u on u.id = a.created_by
         where a.id = $1",
    )
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| ApiError::not_found("announcement not found"))
}

async fn update_announcement(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(request): Json<AnnouncementUpdate>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let id = Uuid::parse_str(&id).map_err(|_| ApiError::not_found("announcement not found"))?;
    let existing = load_announcement(&state.db, id).await?;

    let title = match request.title {
        Some(value) => Some(helpers::validate_name(&value, "title", 4, 140)?),
        None => None,
    };
    let body = match request.body {
        Some(value) => Some(helpers::validate_name(&value, "body", 5, 4000)?),
        None => None,
    };
    let level = optional_one_of(request.level.as_ref(), &ANNOUNCEMENT_LEVELS, "level")?;
    let activating = request.active == Some(true) && !existing.active;
    let clear_ends_at = request.clear_ends_at.unwrap_or(false);

    sqlx::query(
        "update announcements set
             title = coalesce($2, title),
             body = coalesce($3, body),
             level = coalesce($4, level),
             active = coalesce($5, active),
             ends_at = case when $6 then null else coalesce($7, ends_at) end,
             updated_at = now()
         where id = $1",
    )
    .bind(id)
    .bind(title.as_deref())
    .bind(body.as_deref())
    .bind(level.as_deref())
    .bind(request.active)
    .bind(clear_ends_at)
    .bind(request.ends_at)
    .execute(&state.db)
    .await?;

    let announcement = load_announcement(&state.db, id).await?;
    if activating {
        notify_all_users(
            &state.db,
            &announcement.title,
            &announcement.body,
            Some("/"),
        )
        .await;
    }

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "announcement.updated",
        "announcement",
        id,
        json!({ "title": announcement.title, "active": announcement.active, "level": announcement.level }),
        &ip,
    )
    .await;

    Ok(Json(helpers::ok(announcement)))
}

async fn delete_announcement(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    auth.require_admin()?;
    let id = Uuid::parse_str(&id).map_err(|_| ApiError::not_found("announcement not found"))?;
    let result = sqlx::query("delete from announcements where id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found("announcement not found"));
    }

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "announcement.deleted",
        "announcement",
        id,
        json!({}),
        &ip,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Canned ticket replies
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct CannedResponse {
    pub id: Uuid,
    pub title: String,
    pub body: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Deserialize)]
struct CannedResponseRequest {
    title: String,
    body: String,
}

fn validate_canned_request(request: &CannedResponseRequest) -> ApiResult<(String, String)> {
    let title = helpers::validate_name(&request.title, "title", 1, 80)?;
    let body = helpers::validate_name(&request.body, "body", 1, 8000)?;
    Ok((title, body))
}

async fn canned_title_taken(
    state: &AppState,
    title: &str,
    exclude: Option<Uuid>,
) -> ApiResult<bool> {
    let taken: bool = sqlx::query_scalar(
        "select exists (
            select 1 from ticket_canned_responses
            where lower(title) = lower($1) and ($2::uuid is null or id <> $2)
         )",
    )
    .bind(title)
    .bind(exclude)
    .fetch_one(&state.db)
    .await?;
    Ok(taken)
}

async fn load_canned_response(state: &AppState, id: &str) -> ApiResult<CannedResponse> {
    let id = Uuid::parse_str(id).map_err(|_| ApiError::not_found("canned response not found"))?;
    sqlx::query_as::<_, CannedResponse>(
        "select id, title, body, created_at, updated_at
         from ticket_canned_responses where id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("canned response not found"))
}

async fn list_canned_responses(
    State(state): State<AppState>,
    auth: AuthedUser,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let rows = sqlx::query_as::<_, CannedResponse>(
        "select id, title, body, created_at, updated_at
         from ticket_canned_responses order by lower(title)",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(helpers::ok(rows)))
}

async fn create_canned_response(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<CannedResponseRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    auth.require_admin()?;
    let (title, body) = validate_canned_request(&request)?;
    if canned_title_taken(&state, &title, None).await? {
        return Err(ApiError::conflict(
            "a canned response with that title already exists",
        ));
    }
    let response = sqlx::query_as::<_, CannedResponse>(
        "insert into ticket_canned_responses (title, body, created_by)
         values ($1, $2, $3)
         returning id, title, body, created_at, updated_at",
    )
    .bind(&title)
    .bind(&body)
    .bind(auth.user.id)
    .fetch_one(&state.db)
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "ticket_canned_response.created",
        "ticket_canned_response",
        response.id,
        json!({ "title": response.title }),
        &ip,
    )
    .await;
    Ok((StatusCode::CREATED, Json(helpers::ok(response))))
}

async fn update_canned_response(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(request): Json<CannedResponseRequest>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let existing = load_canned_response(&state, &id).await?;
    let (title, body) = validate_canned_request(&request)?;
    if canned_title_taken(&state, &title, Some(existing.id)).await? {
        return Err(ApiError::conflict(
            "a canned response with that title already exists",
        ));
    }
    let response = sqlx::query_as::<_, CannedResponse>(
        "update ticket_canned_responses
         set title = $1, body = $2, updated_at = now()
         where id = $3
         returning id, title, body, created_at, updated_at",
    )
    .bind(&title)
    .bind(&body)
    .bind(existing.id)
    .fetch_one(&state.db)
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "ticket_canned_response.updated",
        "ticket_canned_response",
        response.id,
        json!({ "title": response.title }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(response)))
}

async fn delete_canned_response(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    auth.require_admin()?;
    let existing = load_canned_response(&state, &id).await?;
    sqlx::query("delete from ticket_canned_responses where id = $1")
        .bind(existing.id)
        .execute(&state.db)
        .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "ticket_canned_response.deleted",
        "ticket_canned_response",
        existing.id,
        json!({ "title": existing.title }),
        &ip,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

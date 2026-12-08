use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::FromRow;
use std::str::FromStr;
use uuid::Uuid;

use crate::access::require_server;
use crate::auth::AuthedUser;
use crate::error::{ApiError, ApiResult};
use crate::helpers;
use crate::models::{Schedule, ScheduleTask};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/client/servers/{uuid}/schedules", get(list).post(create))
        .route(
            "/client/servers/{uuid}/schedules/{schedule}",
            get(detail).patch(update).delete(remove),
        )
        .route(
            "/client/servers/{uuid}/schedules/{schedule}/tasks",
            post(create_task),
        )
        .route(
            "/client/servers/{uuid}/schedules/{schedule}/tasks/{task}",
            delete(delete_task),
        )
        .route(
            "/client/servers/{uuid}/schedules/{schedule}/run",
            post(run_now),
        )
}

pub fn build_expression(
    minute: &str,
    hour: &str,
    day: &str,
    month: &str,
    weekday: &str,
) -> Result<String, String> {
    let fields = [minute, hour, day, month, weekday];
    for (index, field) in fields.iter().enumerate() {
        let name = ["minute", "hour", "day of month", "month", "day of week"][index];
        if field.trim().is_empty() || field.len() > 64 {
            return Err(format!("{name} cron field is required"));
        }
        if !field
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '*' | '/' | '-' | ',' | ' '))
        {
            return Err(format!("{name} contains invalid characters"));
        }
    }
    let expression = format!(
        "{} {} {} {} {}",
        minute.trim(),
        hour.trim(),
        day.trim(),
        month.trim(),
        weekday.trim()
    );
    // The cron crate expects a seconds field first, while the panel's
    // user-facing expressions are the classic five fields. Parse and return
    // the six-field form (second 0); callers re-parse the returned string.
    let with_seconds = format!("0 {expression}");
    cron::Schedule::from_str(&with_seconds)
        .map(|_| with_seconds)
        .map_err(|err| format!("invalid cron expression: {err}"))
}

pub fn next_run_at(schedule: &Schedule) -> Option<DateTime<Utc>> {
    let expression = build_expression(
        &schedule.cron_minute,
        &schedule.cron_hour,
        &schedule.cron_day,
        &schedule.cron_month,
        &schedule.cron_weekday,
    )
    .ok()?;
    let parsed = cron::Schedule::from_str(&expression).ok()?;
    parsed.after(&Utc::now()).next()
}

async fn load_schedule(state: &AppState, server_id: Uuid, id: &str) -> ApiResult<Schedule> {
    let id = Uuid::parse_str(id).map_err(|_| ApiError::not_found("schedule not found"))?;
    sqlx::query_as::<_, Schedule>(
        "select id, server_id, name, cron_minute, cron_hour, cron_day, cron_month,
                cron_weekday, active, only_online, next_run_at, last_run_at, created_at, updated_at
         from schedules where id = $1 and server_id = $2",
    )
    .bind(id)
    .bind(server_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("schedule not found"))
}

async fn tasks_for(state: &AppState, schedule_id: Uuid) -> ApiResult<Vec<ScheduleTask>> {
    Ok(sqlx::query_as::<_, ScheduleTask>(
        "select id, schedule_id, action, payload, time_offset, sequence
         from schedule_tasks where schedule_id = $1 order by sequence, time_offset",
    )
    .bind(schedule_id)
    .fetch_all(&state.db)
    .await?)
}

fn schedule_json(schedule: Schedule, tasks: Vec<ScheduleTask>) -> Value {
    json!({
        "id": schedule.id,
        "name": schedule.name,
        "cron": {
            "minute": schedule.cron_minute,
            "hour": schedule.cron_hour,
            "day_of_month": schedule.cron_day,
            "month": schedule.cron_month,
            "day_of_week": schedule.cron_weekday,
        },
        "active": schedule.active,
        "only_online": schedule.only_online,
        "next_run_at": schedule.next_run_at,
        "last_run_at": schedule.last_run_at,
        "created_at": schedule.created_at,
        "tasks": tasks.iter().map(|task| json!({
            "id": task.id,
            "action": task.action,
            "payload": task.payload,
            "time_offset": task.time_offset,
            "sequence": task.sequence,
        })).collect::<Vec<_>>(),
    })
}

async fn list(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("schedule.read")).await?;
    let schedules = sqlx::query_as::<_, Schedule>(
        "select id, server_id, name, cron_minute, cron_hour, cron_day, cron_month,
                cron_weekday, active, only_online, next_run_at, last_run_at, created_at, updated_at
         from schedules where server_id = $1 order by created_at",
    )
    .bind(access.server.id)
    .fetch_all(&state.db)
    .await?;
    let mut data = Vec::with_capacity(schedules.len());
    for schedule in schedules {
        let tasks = tasks_for(&state, schedule.id).await?;
        data.push(schedule_json(schedule, tasks));
    }
    Ok(Json(helpers::ok(data)))
}

async fn detail(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, schedule)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("schedule.read")).await?;
    let schedule = load_schedule(&state, access.server.id, &schedule).await?;
    let tasks = tasks_for(&state, schedule.id).await?;
    Ok(Json(helpers::ok(schedule_json(schedule, tasks))))
}

#[derive(Deserialize, Default)]
pub struct TaskInput {
    pub action: String,
    #[serde(default)]
    pub payload: String,
    #[serde(default)]
    pub time_offset: i32,
}

#[derive(Deserialize)]
pub struct CreateSchedule {
    pub name: String,
    #[serde(default = "default_minute")]
    pub minute: String,
    #[serde(default = "default_hour")]
    pub hour: String,
    #[serde(default = "default_star")]
    pub day: String,
    #[serde(default = "default_star")]
    pub month: String,
    #[serde(default = "default_star")]
    pub weekday: String,
    #[serde(default = "default_true")]
    pub active: bool,
    #[serde(default)]
    pub only_online: bool,
    #[serde(default)]
    pub tasks: Vec<TaskInput>,
}

fn default_minute() -> String {
    "0".into()
}
fn default_hour() -> String {
    "0".into()
}
fn default_star() -> String {
    "*".into()
}
fn default_true() -> bool {
    true
}

fn validate_action(action: &str) -> ApiResult<()> {
    if matches!(
        action,
        "start" | "stop" | "restart" | "kill" | "command" | "backup"
    ) {
        Ok(())
    } else {
        Err(ApiError::validation(
            "action must be start, stop, restart, kill, command or backup",
        ))
    }
}

async fn insert_task(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    schedule_id: Uuid,
    input: &TaskInput,
    sequence: i32,
) -> ApiResult<()> {
    validate_action(&input.action)?;
    if !(0..=86400).contains(&input.time_offset) {
        return Err(ApiError::validation("time_offset must be 0-86400 seconds"));
    }
    if input.action == "command" && input.payload.trim().is_empty() {
        return Err(ApiError::validation(
            "command tasks require a command payload",
        ));
    }
    if input.payload.len() > 2000 {
        return Err(ApiError::validation(
            "task payload must be 2000 characters or fewer",
        ));
    }
    sqlx::query(
        "insert into schedule_tasks (schedule_id, action, payload, time_offset, sequence)
         values ($1, $2, $3, $4, $5)",
    )
    .bind(schedule_id)
    .bind(&input.action)
    .bind(input.payload.trim())
    .bind(input.time_offset)
    .bind(sequence)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn create(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<CreateSchedule>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let access = require_server(&state, &auth.user, &uuid, Some("schedule.create")).await?;
    let name = helpers::validate_name(&request.name, "name", 1, 120)?;
    build_expression(
        &request.minute,
        &request.hour,
        &request.day,
        &request.month,
        &request.weekday,
    )
    .map_err(ApiError::validation)?;
    if request.tasks.len() > 20 {
        return Err(ApiError::validation(
            "a schedule may contain at most 20 tasks",
        ));
    }
    let count: i64 = sqlx::query_scalar("select count(*) from schedules where server_id = $1")
        .bind(access.server.id)
        .fetch_one(&state.db)
        .await?;
    if count >= 10 {
        return Err(ApiError::conflict("a server may have at most 10 schedules"));
    }

    let mut tx = state.db.begin().await?;
    let mut schedule = sqlx::query_as::<_, Schedule>(
        "insert into schedules (server_id, name, cron_minute, cron_hour, cron_day, cron_month,
                                cron_weekday, active, only_online)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         returning id, server_id, name, cron_minute, cron_hour, cron_day, cron_month,
                   cron_weekday, active, only_online, next_run_at, last_run_at, created_at, updated_at",
    )
    .bind(access.server.id)
    .bind(&name)
    .bind(request.minute.trim())
    .bind(request.hour.trim())
    .bind(request.day.trim())
    .bind(request.month.trim())
    .bind(request.weekday.trim())
    .bind(request.active)
    .bind(request.only_online)
    .fetch_one(&mut *tx)
    .await?;

    for (index, input) in request.tasks.iter().enumerate() {
        insert_task(&mut tx, schedule.id, input, index as i32).await?;
    }
    tx.commit().await?;

    if schedule.active {
        schedule.next_run_at = next_run_at(&schedule);
        sqlx::query("update schedules set next_run_at = $1 where id = $2")
            .bind(schedule.next_run_at)
            .bind(schedule.id)
            .execute(&state.db)
            .await?;
    }

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "schedule:created",
        json!({ "schedule": schedule.id, "name": schedule.name }),
        &ip,
    )
    .await;

    let tasks = tasks_for(&state, schedule.id).await?;
    Ok((
        StatusCode::CREATED,
        Json(helpers::ok(schedule_json(schedule, tasks))),
    ))
}

#[derive(Deserialize)]
pub struct UpdateSchedule {
    pub name: Option<String>,
    pub minute: Option<String>,
    pub hour: Option<String>,
    pub day: Option<String>,
    pub month: Option<String>,
    pub weekday: Option<String>,
    pub active: Option<bool>,
    pub only_online: Option<bool>,
    pub tasks: Option<Vec<TaskInput>>,
}

async fn update(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, schedule_id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(request): Json<UpdateSchedule>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("schedule.update")).await?;
    let schedule = load_schedule(&state, access.server.id, &schedule_id).await?;

    let name = match request.name {
        Some(name) => helpers::validate_name(&name, "name", 1, 120)?,
        None => schedule.name.clone(),
    };
    let minute = request
        .minute
        .unwrap_or_else(|| schedule.cron_minute.clone());
    let hour = request.hour.unwrap_or_else(|| schedule.cron_hour.clone());
    let day = request.day.unwrap_or_else(|| schedule.cron_day.clone());
    let month = request.month.unwrap_or_else(|| schedule.cron_month.clone());
    let weekday = request
        .weekday
        .unwrap_or_else(|| schedule.cron_weekday.clone());
    let active = request.active.unwrap_or(schedule.active);
    let only_online = request.only_online.unwrap_or(schedule.only_online);
    build_expression(&minute, &hour, &day, &month, &weekday).map_err(ApiError::validation)?;

    let mut tx = state.db.begin().await?;
    let mut updated = sqlx::query_as::<_, Schedule>(
        "update schedules set name = $1, cron_minute = $2, cron_hour = $3, cron_day = $4,
                cron_month = $5, cron_weekday = $6, active = $7, only_online = $8, updated_at = now()
         where id = $9
         returning id, server_id, name, cron_minute, cron_hour, cron_day, cron_month,
                   cron_weekday, active, only_online, next_run_at, last_run_at, created_at, updated_at",
    )
    .bind(&name)
    .bind(minute.trim())
    .bind(hour.trim())
    .bind(day.trim())
    .bind(month.trim())
    .bind(weekday.trim())
    .bind(active)
    .bind(only_online)
    .bind(schedule.id)
    .fetch_one(&mut *tx)
    .await?;

    if let Some(tasks) = request.tasks {
        if tasks.len() > 20 {
            return Err(ApiError::validation(
                "a schedule may contain at most 20 tasks",
            ));
        }
        sqlx::query("delete from schedule_tasks where schedule_id = $1")
            .bind(schedule.id)
            .execute(&mut *tx)
            .await?;
        for (index, input) in tasks.iter().enumerate() {
            insert_task(&mut tx, schedule.id, input, index as i32).await?;
        }
    }
    tx.commit().await?;

    updated.next_run_at = if updated.active {
        next_run_at(&updated)
    } else {
        None
    };
    sqlx::query("update schedules set next_run_at = $1 where id = $2")
        .bind(updated.next_run_at)
        .bind(updated.id)
        .execute(&state.db)
        .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "schedule:updated",
        json!({ "schedule": updated.id }),
        &ip,
    )
    .await;

    let tasks = tasks_for(&state, updated.id).await?;
    Ok(Json(helpers::ok(schedule_json(updated, tasks))))
}

async fn remove(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, schedule_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("schedule.delete")).await?;
    let schedule = load_schedule(&state, access.server.id, &schedule_id).await?;
    sqlx::query("delete from schedules where id = $1")
        .bind(schedule.id)
        .execute(&state.db)
        .await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "schedule:deleted",
        json!({ "schedule": schedule.id, "name": schedule.name }),
        &ip,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

async fn create_task(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, schedule_id)): Path<(String, String)>,
    Json(input): Json<TaskInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let access = require_server(&state, &auth.user, &uuid, Some("schedule.update")).await?;
    let schedule = load_schedule(&state, access.server.id, &schedule_id).await?;
    let count: i64 =
        sqlx::query_scalar("select count(*) from schedule_tasks where schedule_id = $1")
            .bind(schedule.id)
            .fetch_one(&state.db)
            .await?;
    if count >= 20 {
        return Err(ApiError::conflict(
            "a schedule may contain at most 20 tasks",
        ));
    }
    let mut tx = state.db.begin().await?;
    insert_task(&mut tx, schedule.id, &input, count as i32).await?;
    tx.commit().await?;
    let tasks = tasks_for(&state, schedule.id).await?;
    Ok((
        StatusCode::CREATED,
        Json(helpers::ok(
            tasks
                .into_iter()
                .map(|task| {
                    json!({
                        "id": task.id,
                        "action": task.action,
                        "payload": task.payload,
                        "time_offset": task.time_offset,
                        "sequence": task.sequence,
                    })
                })
                .collect::<Vec<_>>(),
        )),
    ))
}

async fn delete_task(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, schedule_id, task_id)): Path<(String, String, String)>,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("schedule.update")).await?;
    let schedule = load_schedule(&state, access.server.id, &schedule_id).await?;
    let task_id = Uuid::parse_str(&task_id).map_err(|_| ApiError::not_found("task not found"))?;
    let result = sqlx::query("delete from schedule_tasks where id = $1 and schedule_id = $2")
        .bind(task_id)
        .bind(schedule.id)
        .execute(&state.db)
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found("task not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[allow(dead_code)]
#[derive(Debug, FromRow)]
struct ScheduleWithServer {
    id: Uuid,
    server_id: Uuid,
    name: String,
}

/// Run a schedule immediately, regardless of its cron expression or active
/// flag. The same executor the scheduler loop uses runs the tasks; guard
/// rails (suspended servers, install state, only-online) still apply.
async fn run_now(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, schedule_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("schedule.update")).await?;
    let schedule_uuid = helpers::parse_uuid(&schedule_id, "schedule id")?;
    let schedule = sqlx::query_as::<_, Schedule>(
        "select id, server_id, name, cron_minute, cron_hour, cron_day, cron_month,
                cron_weekday, active, only_online, next_run_at, last_run_at,
                created_at, updated_at
         from schedules where id = $1 and server_id = $2",
    )
    .bind(schedule_uuid)
    .bind(access.server.id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("schedule not found"))?;

    sqlx::query("update schedules set last_run_at = now(), updated_at = now() where id = $1")
        .bind(schedule.id)
        .execute(&state.db)
        .await?;

    let schedule_name = schedule.name.clone();
    let run_state = state.clone();
    tokio::spawn(async move {
        if let Err(err) = crate::scheduler::execute(&run_state, &schedule).await {
            tracing::warn!(error = %err, "manual schedule run failed");
        }
    });

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "schedule:run_now",
        json!({ "schedule": schedule_uuid, "name": schedule_name }),
        &ip,
    )
    .await;
    Ok(Json(helpers::ok(json!({ "queued": true }))))
}

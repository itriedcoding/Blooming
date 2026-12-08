use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::FromRow;
use uuid::Uuid;

use crate::auth::AuthedUser;
use crate::daemon;
use crate::error::{ApiError, ApiResult};
use crate::helpers::{self, page_params};
use crate::models::Node;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/system", get(system_status))
        .route("/admin/jobs", get(list_jobs))
        .route("/admin/jobs/{id}/retry", post(retry_job))
        .route("/admin/jobs/purge", post(purge_jobs))
        .route("/admin/audit/purge", post(purge_audit))
        .route(
            "/admin/users/{id}/sessions/revoke",
            post(revoke_user_sessions),
        )
        .route("/admin/plans", get(list_plans).post(create_plan))
        .route("/admin/plans/{id}", axum::routing::patch(update_plan).delete(delete_plan))
        .route("/admin/plans/{id}/apply", post(apply_plan))
}

/// Fleet row joined with the server counts an administrator needs to judge
/// whether a node is healthy.
#[derive(FromRow)]
struct FleetRow {
    id: Uuid,
    name: String,
    fqdn: String,
    maintenance: bool,
    last_seen_at: Option<DateTime<Utc>>,
    daemon_version: Option<String>,
    servers: i64,
    online_servers: i64,
}

async fn system_status(
    State(state): State<AppState>,
    auth: AuthedUser,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;

    let started = Instant::now();
    let database_ok = sqlx::query_scalar::<_, i32>("select 1")
        .fetch_one(&state.db)
        .await
        .is_ok();
    let database_latency_ms = started.elapsed().as_millis() as i64;

    let counts = sqlx::query_as::<_, (i64, i64, i64, i64)>(
        "select
            (select count(*) from users)::bigint,
            (select count(*) from servers)::bigint,
            (select count(*) from nodes)::bigint,
            (select count(*) from sessions where expires_at > now())::bigint",
    )
    .fetch_one(&state.db)
    .await?;

    let job_counts = sqlx::query_as::<_, (String, i64)>(
        "select status, count(*) from jobs group by status",
    )
    .fetch_all(&state.db)
    .await?;
    let mut jobs = std::collections::HashMap::new();
    for (status, count) in job_counts {
        jobs.insert(status, count);
    }
    let completed_24h: i64 = sqlx::query_scalar(
        "select count(*) from jobs where status = 'completed' and updated_at > now() - interval '24 hours'",
    )
    .fetch_one(&state.db)
    .await?;

    let fleet = sqlx::query_as::<_, FleetRow>(
        "select n.id, n.name, n.fqdn, n.maintenance, n.last_seen_at, n.daemon_version,
                count(s.id)::bigint as servers,
                count(s.id) filter (where s.status = 'running')::bigint as online_servers
         from nodes n left join servers s on s.node_id = n.id
         group by n.id
         order by n.name",
    )
    .fetch_all(&state.db)
    .await?;

    // Probe at most 25 nodes so a large fleet cannot stall the status page.
    let probes: Vec<_> = fleet
        .iter()
        .take(25)
        .map(|row| {
            let state = state.clone();
            let id = row.id;
            async move {
                let node = sqlx::query_as::<_, Node>(
                    "select id, name, description, location, fqdn, scheme, port,
                            daemon_token_enc, daemon_token_hash, fingerprint, verify_tls,
                            memory_mb, disk_mb, cpu_cores, maintenance, daemon_version,
                            last_seen_at, created_at, updated_at
                     from nodes where id = $1",
                )
                .bind(id)
                .fetch_one(&state.db)
                .await;
                let node = match node {
                    Ok(node) => node,
                    Err(_) => return (id, false, None),
                };
                let started = Instant::now();
                match tokio::time::timeout(
                    Duration::from_secs(3),
                    daemon::node_stats(&state, &node),
                )
                .await
                {
                    Ok(Ok(_)) => (id, true, Some(started.elapsed().as_millis() as i64)),
                    _ => (id, false, None),
                }
            }
        })
        .collect();
    let probes: std::collections::HashMap<Uuid, (bool, Option<i64>)> = join_all(probes)
        .await
        .into_iter()
        .map(|(id, reachable, latency)| (id, (reachable, latency)))
        .collect();

    let nodes: Vec<Value> = fleet
        .into_iter()
        .map(|row| {
            let (reachable, latency_ms) = probes
                .get(&row.id)
                .copied()
                .unwrap_or((false, None));
            json!({
                "id": row.id,
                "name": row.name,
                "fqdn": row.fqdn,
                "maintenance": row.maintenance,
                "last_seen_at": row.last_seen_at,
                "daemon_version": row.daemon_version,
                "reachable": reachable,
                "probed": probes.contains_key(&row.id),
                "latency_ms": latency_ms,
                "servers": row.servers,
                "online_servers": row.online_servers,
            })
        })
        .collect();

    let maintenance_mode = super::auth::setting_bool(&state, "maintenance_mode").await;

    Ok(Json(helpers::ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "panel_url": state.cfg.app_url,
        "uptime_seconds": state.started_at.elapsed().as_secs(),
        "database": {
            "ok": database_ok,
            "latency_ms": database_latency_ms,
        },
        "cache": {
            "redis_connected": state.cache.redis_connected(),
            "driver": if state.cache.redis_connected() { "redis" } else { "memory" },
        },
        "jobs": {
            "pending": jobs.get("pending").copied().unwrap_or(0),
            "running": jobs.get("running").copied().unwrap_or(0),
            "failed": jobs.get("failed").copied().unwrap_or(0),
            "completed": jobs.get("completed").copied().unwrap_or(0),
            "completed_24h": completed_24h,
        },
        "counts": {
            "users": counts.0,
            "servers": counts.1,
            "nodes": counts.2,
            "active_sessions": counts.3,
        },
        "maintenance_mode": maintenance_mode,
        "nodes": nodes,
    }))))
}

#[derive(FromRow, Serialize)]
struct JobRow {
    id: i64,
    kind: String,
    status: String,
    attempts: i32,
    error: Option<String>,
    available_at: DateTime<Utc>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Deserialize)]
pub struct JobQuery {
    pub status: Option<String>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

const JOB_STATUSES: [&str; 4] = ["pending", "running", "completed", "failed"];

async fn list_jobs(
    State(state): State<AppState>,
    auth: AuthedUser,
    Query(query): Query<JobQuery>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let (page, per_page, offset) = page_params(query.page, query.per_page);
    let status = query.status.unwrap_or_default().trim().to_lowercase();
    if !status.is_empty() && !JOB_STATUSES.contains(&status.as_str()) {
        return Err(ApiError::validation(format!(
            "status must be one of {}",
            JOB_STATUSES.join(", ")
        )));
    }

    let filter = if status.is_empty() { None } else { Some(status) };
    let total: i64 = sqlx::query_scalar(
        "select count(*) from jobs where ($1::text is null or status = $1)",
    )
    .bind(&filter)
    .fetch_one(&state.db)
    .await?;

    let jobs = sqlx::query_as::<_, JobRow>(
        "select id, kind, status, attempts, error, available_at, created_at, updated_at
         from jobs
         where ($1::text is null or status = $1)
         order by created_at desc
         limit $2 offset $3",
    )
    .bind(&filter)
    .bind(per_page)
    .bind(offset)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(helpers::collection(jobs, total, page, per_page)))
}

async fn retry_job(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    auth.require_root()?;
    let updated = sqlx::query(
        "update jobs set status = 'pending', attempts = 0, error = null,
                available_at = now(), locked_at = null, updated_at = now()
         where id = $1 and status = 'failed'",
    )
    .bind(id)
    .execute(&state.db)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::conflict(
            "only a failed job can be retried",
        ));
    }
    state.job_notify.notify_one();

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "job.retried",
        "job",
        id,
        json!({}),
        &ip,
    )
    .await;

    Ok(Json(helpers::ok(json!({ "retried": true }))))
}

#[derive(Deserialize)]
pub struct PurgeJobsRequest {
    pub status: String,
}

async fn purge_jobs(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<PurgeJobsRequest>,
) -> ApiResult<Json<Value>> {
    auth.require_root()?;
    let status = request.status.trim().to_lowercase();
    if !matches!(status.as_str(), "completed" | "failed") {
        return Err(ApiError::validation(
            "only completed or failed jobs can be purged",
        ));
    }
    let removed = sqlx::query(
        "delete from jobs where status = $1 and updated_at < now() - interval '7 days'",
    )
    .bind(&status)
    .execute(&state.db)
    .await?
    .rows_affected();

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "jobs.purged",
        "job",
        status.clone(),
        json!({ "removed": removed }),
        &ip,
    )
    .await;

    Ok(Json(helpers::ok(json!({ "removed": removed }))))
}

#[derive(Deserialize)]
pub struct PurgeAuditRequest {
    pub days: i64,
}

async fn purge_audit(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<PurgeAuditRequest>,
) -> ApiResult<Json<Value>> {
    auth.require_root()?;
    if !(7..=3650).contains(&request.days) {
        return Err(ApiError::validation(
            "retention must be between 7 and 3650 days",
        ));
    }
    let removed = sqlx::query("delete from audit_logs where created_at < now() - make_interval(days => $1::int)")
        .bind(request.days as i32)
        .execute(&state.db)
        .await?
        .rows_affected();

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "audit.purged",
        "audit",
        "retention",
        json!({ "days": request.days, "removed": removed }),
        &ip,
    )
    .await;

    Ok(Json(helpers::ok(json!({ "removed": removed }))))
}

async fn revoke_user_sessions(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    auth.require_root()?;
    let target = Uuid::parse_str(&id).map_err(|_| ApiError::not_found("user not found"))?;
    let username: Option<String> = sqlx::query_scalar("select username from users where id = $1")
        .bind(target)
        .fetch_optional(&state.db)
        .await?;
    let username = username.ok_or_else(|| ApiError::not_found("user not found"))?;

    let revoked = sqlx::query("delete from sessions where user_id = $1")
        .bind(target)
        .execute(&state.db)
        .await?
        .rows_affected();

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "user.sessions_revoked",
        "user",
        target,
        json!({ "username": username, "revoked": revoked }),
        &ip,
    )
    .await;

    Ok(Json(helpers::ok(json!({ "revoked": revoked }))))
}

#[derive(FromRow, Serialize)]
struct PlanRow {
    id: Uuid,
    name: String,
    description: String,
    memory_mb: i32,
    disk_mb: i32,
    cpu_percent: i32,
    server_limit: i32,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    assigned: i64,
}

const PLAN_COLUMNS: &str = "
    p.id, p.name, p.description, p.memory_mb, p.disk_mb, p.cpu_percent, p.server_limit,
    p.created_at, p.updated_at,
    (select count(*) from users u where u.plan_id = p.id)::bigint as assigned
";

async fn list_plans(
    State(state): State<AppState>,
    auth: AuthedUser,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let plans = sqlx::query_as::<_, PlanRow>(&format!(
        "select {PLAN_COLUMNS} from resource_plans p order by p.name"
    ))
    .fetch_all(&state.db)
    .await?;
    Ok(Json(helpers::ok(plans)))
}

#[derive(Deserialize)]
pub struct PlanRequest {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub memory_mb: i32,
    pub disk_mb: i32,
    pub cpu_percent: i32,
    pub server_limit: i32,
}

fn validate_plan(request: &PlanRequest) -> ApiResult<String> {
    let name = helpers::validate_name(&request.name, "plan name", 2, 60)?;
    if request.description.len() > 240 {
        return Err(ApiError::validation(
            "description must be at most 240 characters",
        ));
    }
    if !(0..=1_048_576).contains(&request.memory_mb) {
        return Err(ApiError::validation("memory_mb is out of range"));
    }
    if !(0..=8_388_608).contains(&request.disk_mb) {
        return Err(ApiError::validation("disk_mb is out of range"));
    }
    if !(0..=6400).contains(&request.cpu_percent) {
        return Err(ApiError::validation("cpu_percent is out of range"));
    }
    if !(0..=10_000).contains(&request.server_limit) {
        return Err(ApiError::validation("server_limit is out of range"));
    }
    Ok(name)
}

async fn create_plan(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<PlanRequest>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    auth.require_admin()?;
    let name = validate_plan(&request)?;
    let plan = sqlx::query_as::<_, PlanRow>(&format!(
        "with inserted as (
             insert into resource_plans (name, description, memory_mb, disk_mb, cpu_percent, server_limit)
             values ($1, $2, $3, $4, $5, $6)
             returning *
         )
         select {PLAN_COLUMNS} from inserted p"
    ))
    .bind(&name)
    .bind(request.description.trim())
    .bind(request.memory_mb)
    .bind(request.disk_mb)
    .bind(request.cpu_percent)
    .bind(request.server_limit)
    .fetch_one(&state.db)
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "plan.created",
        "resource_plan",
        plan.id,
        json!({ "name": plan.name }),
        &ip,
    )
    .await;

    Ok((axum::http::StatusCode::CREATED, Json(helpers::ok(plan))))
}

async fn update_plan(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(request): Json<PlanRequest>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let target = Uuid::parse_str(&id).map_err(|_| ApiError::not_found("plan not found"))?;
    let name = validate_plan(&request)?;
    let plan = sqlx::query_as::<_, PlanRow>(&format!(
        "with updated as (
             update resource_plans
             set name = $2, description = $3, memory_mb = $4, disk_mb = $5,
                 cpu_percent = $6, server_limit = $7, updated_at = now()
             where id = $1
             returning *
         )
         select {PLAN_COLUMNS} from updated p"
    ))
    .bind(target)
    .bind(&name)
    .bind(request.description.trim())
    .bind(request.memory_mb)
    .bind(request.disk_mb)
    .bind(request.cpu_percent)
    .bind(request.server_limit)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("plan not found"))?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "plan.updated",
        "resource_plan",
        plan.id,
        json!({ "name": plan.name }),
        &ip,
    )
    .await;

    Ok(Json(helpers::ok(plan)))
}

async fn delete_plan(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<axum::http::StatusCode> {
    auth.require_admin()?;
    let target = Uuid::parse_str(&id).map_err(|_| ApiError::not_found("plan not found"))?;
    let assigned: i64 = sqlx::query_scalar("select count(*) from users where plan_id = $1")
        .bind(target)
        .fetch_one(&state.db)
        .await?;
    if assigned > 0 {
        return Err(ApiError::conflict(format!(
            "plan is assigned to {assigned} user(s); reassign them first"
        )));
    }
    let deleted = sqlx::query("delete from resource_plans where id = $1")
        .bind(target)
        .execute(&state.db)
        .await?;
    if deleted.rows_affected() == 0 {
        return Err(ApiError::not_found("plan not found"));
    }

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "plan.deleted",
        "resource_plan",
        target,
        json!({}),
        &ip,
    )
    .await;

    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct ApplyPlanRequest {
    pub user_id: Uuid,
}

async fn apply_plan(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(request): Json<ApplyPlanRequest>,
) -> ApiResult<Json<Value>> {
    auth.require_root()?;
    let plan_id = Uuid::parse_str(&id).map_err(|_| ApiError::not_found("plan not found"))?;
    let plan: Option<(String, i32, i32, i32, i32)> = sqlx::query_as(
        "select name, memory_mb, disk_mb, cpu_percent, server_limit
         from resource_plans where id = $1",
    )
    .bind(plan_id)
    .fetch_optional(&state.db)
    .await?;
    let (name, memory_mb, disk_mb, cpu_percent, server_limit) =
        plan.ok_or_else(|| ApiError::not_found("plan not found"))?;

    let user = sqlx::query_as::<_, (Uuid, String)>(
        "update users
         set plan_id = $1,
             server_limit = $2,
             memory_limit_mb = nullif($3, 0),
             disk_limit_mb = nullif($4, 0),
             cpu_limit = nullif($5, 0),
             updated_at = now()
         where id = $6
         returning id, username",
    )
    .bind(plan_id)
    .bind(server_limit)
    .bind(memory_mb)
    .bind(disk_mb)
    .bind(cpu_percent)
    .bind(request.user_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("user not found"))?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "plan.applied",
        "user",
        user.0,
        json!({ "username": user.1, "plan": name }),
        &ip,
    )
    .await;

    Ok(Json(helpers::ok(json!({
        "user_id": user.0,
        "username": user.1,
        "plan": name,
    }))))
}

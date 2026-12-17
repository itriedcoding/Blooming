use std::collections::HashMap;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::FromRow;
use uuid::Uuid;

use crate::access::require_server;
use crate::auth::AuthedUser;
use crate::daemon::{self, NodeClient};
use crate::error::{ApiError, ApiResult};
use crate::helpers;
use crate::models::Node;
use crate::state::AppState;

const SAMPLE_INTERVAL: Duration = Duration::from_secs(60);
const RETENTION_DAYS: i64 = 7;
const ALERT_COOLDOWN_MINUTES: i64 = 15;
const MAX_POINTS: usize = 120;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/client/servers/{uuid}/insights", get(insights))
        .route(
            "/client/servers/{uuid}/insights/samples/export",
            get(export_samples),
        )
        .route("/client/servers/{uuid}/health", get(health))
        .route("/client/servers/{uuid}/alerts", get(list_alerts))
        .route(
            "/client/servers/{uuid}/alerts/{metric}",
            put(save_alert).delete(delete_alert),
        )
        .route(
            "/client/servers/{uuid}/alerts/events/{id}/acknowledge",
            post(acknowledge_event),
        )
}

// ---------------------------------------------------------------------------
// Background sampler
// ---------------------------------------------------------------------------

/// Samples running servers every minute and evaluates alert rules, so the
/// insights view has history even while nobody has the panel open.
pub fn spawn(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(SAMPLE_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // The first tick completes immediately; sampling is cheap and gives
        // fresh installations an initial data point.
        loop {
            ticker.tick().await;
            match sample_once(&state).await {
                Ok(sampled) => tracing::debug!(sampled, "metric sampling cycle finished"),
                Err(err) => tracing::warn!(error = %err, "metric sampling cycle failed"),
            }
        }
    })
}

#[derive(Debug, Clone, FromRow)]
struct SampledServer {
    id: Uuid,
    uuid: Uuid,
    node_id: Uuid,
    owner_id: Uuid,
    memory_mb: i32,
    disk_mb: i32,
}

async fn sample_once(state: &AppState) -> ApiResult<usize> {
    let servers = sqlx::query_as::<_, SampledServer>(
        "select id, uuid, node_id, owner_id, memory_mb, disk_mb
         from servers
         where install_status = 'success' and not suspended",
    )
    .fetch_all(&state.db)
    .await?;

    if servers.is_empty() {
        return Ok(0);
    }

    let mut by_node: HashMap<Uuid, Vec<SampledServer>> = HashMap::new();
    for server in servers {
        by_node.entry(server.node_id).or_default().push(server);
    }

    let mut sampled = 0usize;
    for (node_id, group) in by_node {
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
            Duration::from_secs(10),
            daemon::node_stats(state, &node),
        )
        .await
        {
            Ok(Ok(stats)) => stats,
            Ok(Err(err)) => {
                tracing::debug!(node = %node.name, error = %err, "skipping metrics for unreachable node");
                continue;
            }
            Err(_) => {
                tracing::debug!(node = %node.name, "node statistics timed out");
                continue;
            }
        };
        let Some(map) = stats.as_object() else {
            continue;
        };

        let mut rules = load_rules(state, &group).await?;

        for server in &group {
            let Some(value) = map.get(&server.uuid.to_string()) else {
                continue;
            };
            let cpu = value
                .get("cpu_percent")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                .clamp(0.0, 100.0);
            let memory = value
                .get("memory_bytes")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let disk = value.get("disk_bytes").and_then(Value::as_i64).unwrap_or(0);

            sqlx::query(
                "insert into server_metric_samples (server_id, cpu_percent, memory_bytes, disk_bytes)
                 values ($1, $2, $3, $4)",
            )
            .bind(server.id)
            .bind(cpu)
            .bind(memory)
            .bind(disk)
            .execute(&state.db)
            .await?;
            sampled += 1;

            let usage = [
                ("cpu", cpu),
                (
                    "memory",
                    if server.memory_mb > 0 {
                        memory as f64 / (server.memory_mb as f64 * 1024.0 * 1024.0) * 100.0
                    } else {
                        0.0
                    },
                ),
                (
                    "disk",
                    if server.disk_mb > 0 {
                        disk as f64 / (server.disk_mb as f64 * 1024.0 * 1024.0) * 100.0
                    } else {
                        0.0
                    },
                ),
            ];

            for (metric, percent) in usage {
                let Some(rule) = rules.get_mut(&(server.id, metric.to_string())) else {
                    continue;
                };
                if percent < rule.threshold as f64 {
                    continue;
                }
                let cooling = rule
                    .last_triggered_at
                    .map(|at| at > Utc::now() - chrono::Duration::minutes(ALERT_COOLDOWN_MINUTES))
                    .unwrap_or(false);
                if cooling {
                    continue;
                }

                let message = format!(
                    "{} usage is {:.0}% (threshold {}%)",
                    metric_label(metric),
                    percent,
                    rule.threshold
                );
                sqlx::query(
                    "insert into server_alert_events
                        (server_id, rule_id, metric, value, threshold, message)
                     values ($1, $2, $3, $4, $5, $6)",
                )
                .bind(server.id)
                .bind(rule.id)
                .bind(metric)
                .bind(percent)
                .bind(rule.threshold)
                .bind(&message)
                .execute(&state.db)
                .await?;
                sqlx::query(
                    "update server_alert_rules set last_triggered_at = now() where id = $1",
                )
                .bind(rule.id)
                .execute(&state.db)
                .await?;
                rule.last_triggered_at = Some(Utc::now());

                let link = format!("/servers/{}/insights", server.uuid);
                sqlx::query(
                    "insert into notifications (user_id, kind, title, body, link)
                     values ($1, 'alert', $2, $3, $4)",
                )
                .bind(server.owner_id)
                .bind(format!(
                    "Alert on {}",
                    server
                        .uuid
                        .to_string()
                        .split('-')
                        .next()
                        .unwrap_or("server")
                ))
                .bind(&message)
                .bind(link)
                .execute(&state.db)
                .await?;
            }
        }
    }

    sqlx::query(
        "delete from server_metric_samples where recorded_at < now() - make_interval(days => $1::int)",
    )
    .bind(RETENTION_DAYS)
        .execute(&state.db)
        .await?;

    Ok(sampled)
}

#[derive(Debug, Clone, FromRow)]
struct RuleForSampling {
    id: Uuid,
    server_id: Uuid,
    metric: String,
    threshold: i32,
    last_triggered_at: Option<DateTime<Utc>>,
}

async fn load_rules(
    state: &AppState,
    servers: &[SampledServer],
) -> ApiResult<HashMap<(Uuid, String), RuleForSampling>> {
    let ids: Vec<Uuid> = servers.iter().map(|server| server.id).collect();
    let rows = sqlx::query_as::<_, RuleForSampling>(
        "select id, server_id, metric, threshold, last_triggered_at
         from server_alert_rules
         where enabled and server_id = any($1)",
    )
    .bind(&ids)
    .fetch_all(&state.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|rule| ((rule.server_id, rule.metric.clone()), rule))
        .collect())
}

fn metric_label(metric: &str) -> &'static str {
    match metric {
        "cpu" => "CPU",
        "memory" => "Memory",
        _ => "Disk",
    }
}

fn validate_metric(metric: &str) -> ApiResult<&'static str> {
    match metric {
        "cpu" => Ok("cpu"),
        "memory" => Ok("memory"),
        "disk" => Ok("disk"),
        _ => Err(ApiError::validation(
            "metric must be one of cpu, memory or disk",
        )),
    }
}

// ---------------------------------------------------------------------------
// History
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
pub struct RangeQuery {
    pub range: Option<String>,
}

#[derive(Debug, Clone, FromRow, serde::Serialize)]
pub struct MetricSample {
    pub cpu_percent: f64,
    pub memory_bytes: i64,
    pub disk_bytes: i64,
    pub recorded_at: DateTime<Utc>,
}

async fn insights(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    Query(query): Query<RangeQuery>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("insight.read")).await?;
    let hours = match query.range.as_deref().unwrap_or("1h") {
        "1h" => 1,
        "6h" => 6,
        "24h" => 24,
        "7d" => 24 * 7,
        other => {
            return Err(ApiError::validation(format!(
                "range must be 1h, 6h, 24h or 7d (received {other})"
            )))
        }
    };

    let rows = sqlx::query_as::<_, MetricSample>(
        "select cpu_percent, memory_bytes, disk_bytes, recorded_at
         from server_metric_samples
         where server_id = $1 and recorded_at >= now() - make_interval(hours => $2::int)
         order by recorded_at asc",
    )
    .bind(access.server.id)
    .bind(hours)
    .fetch_all(&state.db)
    .await?;

    let count = rows.len();
    let samples = downsample(rows);
    let cpu_peak = samples
        .iter()
        .map(|sample| sample.cpu_percent)
        .fold(0.0_f64, f64::max);
    let cpu_avg = if samples.is_empty() {
        0.0
    } else {
        samples.iter().map(|sample| sample.cpu_percent).sum::<f64>() / samples.len() as f64
    };
    let memory_peak_bytes = samples.iter().map(|s| s.memory_bytes).max().unwrap_or(0);
    let disk_peak_bytes = samples.iter().map(|s| s.disk_bytes).max().unwrap_or(0);

    Ok(Json(helpers::ok(json!({
        "samples": samples,
        "summary": {
            "cpu_avg": cpu_avg,
            "cpu_peak": cpu_peak,
            "memory_peak_bytes": memory_peak_bytes,
            "disk_peak_bytes": disk_peak_bytes,
            "sample_count": count,
        },
        "limits": {
            "memory_mb": access.server.memory_mb,
            "disk_mb": access.server.disk_mb,
            "cpu_percent": access.server.cpu_percent,
        },
        "status": access.server.status,
    }))))
}

#[derive(Debug, Default, Deserialize)]
pub struct ExportQuery {
    pub hours: Option<i64>,
}

async fn export_samples(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    Query(query): Query<ExportQuery>,
) -> ApiResult<Response> {
    let access = require_server(&state, &auth.user, &uuid, Some("insight.read")).await?;
    let hours = query.hours.unwrap_or(24).clamp(1, 720);
    let rows = sqlx::query_as::<_, MetricSample>(
        "select cpu_percent, memory_bytes, disk_bytes, recorded_at
         from server_metric_samples
         where server_id = $1 and recorded_at >= now() - make_interval(hours => $2::int)
         order by recorded_at asc
         limit 50000",
    )
    .bind(access.server.id)
    .bind(hours as i32)
    .fetch_all(&state.db)
    .await?;

    let mut csv = String::from("timestamp,cpu_percent,memory_bytes,disk_bytes\n");
    for row in rows {
        let fields = [
            row.recorded_at.to_rfc3339(),
            format!("{:.2}", row.cpu_percent),
            row.memory_bytes.to_string(),
            row.disk_bytes.to_string(),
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

    let filename = format!("server-{}-metrics.csv", access.server.uuid_short);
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

fn downsample(rows: Vec<MetricSample>) -> Vec<MetricSample> {
    if rows.len() <= MAX_POINTS {
        return rows;
    }
    let step = rows.len().div_ceil(MAX_POINTS);
    let mut sampled: Vec<MetricSample> = rows.iter().step_by(step).cloned().collect();
    if let Some(last) = rows.last() {
        if sampled
            .last()
            .map(|sample| sample.recorded_at != last.recorded_at)
            .unwrap_or(true)
        {
            sampled.push(last.clone());
        }
    }
    sampled
}

// ---------------------------------------------------------------------------
// Health diagnostics
// ---------------------------------------------------------------------------

async fn health(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("insight.read")).await?;
    let mut checks: Vec<Value> = Vec::new();

    let (status, detail) = match access.server.install_status.as_str() {
        "success" => ("pass", "Install script completed".to_string()),
        "failed" => ("fail", "The install script failed".to_string()),
        other => ("warn", format!("Installation is {other}")),
    };
    checks.push(check("install", "Installation", status, detail));

    let (status, detail) = if access.server.suspended {
        ("fail", "Server is suspended".to_string())
    } else {
        ("pass", "Server is not suspended".to_string())
    };
    checks.push(check("suspended", "Account standing", status, detail));

    let (status, detail) = match access.server.status.as_str() {
        "running" => ("pass", "Server process is running".to_string()),
        "starting" | "stopping" => ("warn", "Server is changing state".to_string()),
        _ => ("warn", "Server is not running".to_string()),
    };
    checks.push(check("runtime", "Runtime", status, detail));

    match load_node(&state, access.server.node_id).await {
        Ok(node) => {
            let (status, detail) = if node.maintenance {
                ("warn", format!("{} is in maintenance mode", node.name))
            } else {
                ("pass", format!("{} is accepting workloads", node.name))
            };
            checks.push(check(
                "node_maintenance",
                "Node availability",
                status,
                detail,
            ));

            let reachable = tokio::time::timeout(Duration::from_secs(6), async {
                NodeClient::new(&state, node.clone()).await?.system().await
            })
            .await;
            let (status, detail) = match reachable {
                Ok(Ok(system)) => {
                    let version = system
                        .get("version")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown");
                    ("pass", format!("Daemon responded (version {version})"))
                }
                Ok(Err(err)) => ("fail", err.detail),
                Err(_) => ("fail", "Daemon did not respond within 6s".to_string()),
            };
            checks.push(check(
                "node_reachable",
                "Daemon connectivity",
                status,
                detail,
            ));
        }
        Err(_) => checks.push(check(
            "node_reachable",
            "Daemon connectivity",
            "fail",
            "The node record no longer exists".to_string(),
        )),
    }

    let newest_backup: Option<DateTime<Utc>> = sqlx::query_scalar(
        "select max(completed_at) from backups where server_id = $1 and status = 'completed'",
    )
    .bind(access.server.id)
    .fetch_one(&state.db)
    .await?;
    let (status, detail) = match newest_backup {
        Some(at) => {
            let hours = (Utc::now() - at).num_hours();
            if hours > 7 * 24 {
                ("warn", format!("Last backup was {hours} hours ago"))
            } else {
                ("pass", format!("Last backup was {hours} hours ago"))
            }
        }
        None => ("warn", "No completed backup yet".to_string()),
    };
    checks.push(check("backup_recency", "Backups", status, detail));

    let latest: Option<(i64,)> = sqlx::query_as(
        "select disk_bytes from server_metric_samples
         where server_id = $1 order by recorded_at desc limit 1",
    )
    .bind(access.server.id)
    .fetch_optional(&state.db)
    .await?;
    match latest {
        Some((disk_bytes,)) if access.server.disk_mb > 0 => {
            let used = disk_bytes as f64 / (access.server.disk_mb as f64 * 1024.0 * 1024.0) * 100.0;
            let (status, detail) = if used >= 95.0 {
                ("fail", format!("Disk is {used:.0}% full"))
            } else if used >= 80.0 {
                ("warn", format!("Disk is {used:.0}% full"))
            } else {
                ("pass", format!("Disk is {used:.0}% full"))
            };
            checks.push(check("disk_headroom", "Disk headroom", status, detail));
        }
        _ => checks.push(check(
            "disk_headroom",
            "Disk headroom",
            "warn",
            "No disk sample recorded yet".to_string(),
        )),
    }

    let allocation: Option<(String, i32)> = sqlx::query_as(
        "select ip, port from allocations where server_id = $1 order by port limit 1",
    )
    .bind(access.server.id)
    .fetch_optional(&state.db)
    .await?;
    match allocation {
        Some((ip, port)) => checks.push(check(
            "allocation",
            "Network allocation",
            "pass",
            format!("{ip}:{port}"),
        )),
        None => checks.push(check(
            "allocation",
            "Network allocation",
            "fail",
            "No allocation is assigned".to_string(),
        )),
    }

    let last_activity: Option<DateTime<Utc>> =
        sqlx::query_scalar("select max(created_at) from server_activities where server_id = $1")
            .bind(access.server.id)
            .fetch_one(&state.db)
            .await?;
    checks.push(check(
        "activity",
        "Recent activity",
        "pass",
        last_activity
            .map(|at| format!("Last action {} hours ago", (Utc::now() - at).num_hours()))
            .unwrap_or_else(|| "No recorded activity yet".to_string()),
    ));

    let score = score_checks(&checks);
    Ok(Json(helpers::ok(json!({
        "score": score,
        "checks": checks,
        "generated_at": Utc::now(),
    }))))
}

fn check(id: &str, label: &str, status: &str, detail: String) -> Value {
    json!({ "id": id, "label": label, "status": status, "detail": detail })
}

fn score_checks(checks: &[Value]) -> i64 {
    if checks.is_empty() {
        return 0;
    }
    let total: f64 = checks
        .iter()
        .map(|check| match check.get("status").and_then(Value::as_str) {
            Some("pass") => 1.0,
            Some("warn") => 0.5,
            _ => 0.0,
        })
        .sum();
    ((total / checks.len() as f64) * 100.0).round() as i64
}

async fn load_node(state: &AppState, node_id: Uuid) -> ApiResult<Node> {
    sqlx::query_as::<_, Node>(
        "select id, name, description, location, fqdn, scheme, port, daemon_token_enc,
                daemon_token_hash, fingerprint, verify_tls, memory_mb, disk_mb, cpu_cores,
                maintenance, daemon_version, last_seen_at, created_at, updated_at
         from nodes where id = $1",
    )
    .bind(node_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("the node for this server no longer exists"))
}

// ---------------------------------------------------------------------------
// Alerts
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, FromRow, serde::Serialize)]
pub struct AlertRule {
    pub id: Uuid,
    pub server_id: Uuid,
    pub metric: String,
    pub threshold: i32,
    pub enabled: bool,
    pub last_triggered_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow, serde::Serialize)]
pub struct AlertEvent {
    pub id: i64,
    pub metric: String,
    pub value: f64,
    pub threshold: i32,
    pub message: String,
    pub acknowledged_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

async fn list_alerts(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("alert.read")).await?;
    let rules = sqlx::query_as::<_, AlertRule>(
        "select id, server_id, metric, threshold, enabled, last_triggered_at, created_at, updated_at
         from server_alert_rules where server_id = $1 order by metric",
    )
    .bind(access.server.id)
    .fetch_all(&state.db)
    .await?;
    let events = sqlx::query_as::<_, AlertEvent>(
        "select id, metric, value, threshold, message, acknowledged_at, created_at
         from server_alert_events where server_id = $1 order by created_at desc limit 50",
    )
    .bind(access.server.id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(helpers::ok(json!({
        "rules": rules,
        "events": events,
    }))))
}

#[derive(Debug, Deserialize)]
pub struct AlertRequest {
    pub threshold: i32,
    #[serde(default)]
    pub enabled: Option<bool>,
}

async fn save_alert(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, metric)): Path<(String, String)>,
    headers: HeaderMap,
    Json(request): Json<AlertRequest>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("alert.update")).await?;
    let metric = validate_metric(&metric)?;
    if !(1..=100).contains(&request.threshold) {
        return Err(ApiError::validation(
            "threshold must be between 1 and 100 percent",
        ));
    }
    let rule = sqlx::query_as::<_, AlertRule>(
        "insert into server_alert_rules (server_id, metric, threshold, enabled)
         values ($1, $2, $3, $4)
         on conflict (server_id, metric) do update
            set threshold = excluded.threshold,
                enabled = excluded.enabled,
                updated_at = now()
         returning id, server_id, metric, threshold, enabled, last_triggered_at, created_at, updated_at",
    )
    .bind(access.server.id)
    .bind(metric)
    .bind(request.threshold)
    .bind(request.enabled.unwrap_or(true))
    .fetch_one(&state.db)
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "alert:updated",
        json!({ "metric": rule.metric, "threshold": rule.threshold, "enabled": rule.enabled }),
        &ip,
    )
    .await;

    Ok(Json(helpers::ok(rule)))
}

async fn delete_alert(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, metric)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<axum::http::StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("alert.update")).await?;
    let metric = validate_metric(&metric)?;
    let result = sqlx::query("delete from server_alert_rules where server_id = $1 and metric = $2")
        .bind(access.server.id)
        .bind(metric)
        .execute(&state.db)
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found("alert rule not found"));
    }

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "alert:deleted",
        json!({ "metric": metric }),
        &ip,
    )
    .await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

async fn acknowledge_event(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path((uuid, id)): Path<(String, i64)>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("alert.update")).await?;
    let updated = sqlx::query_scalar::<_, i64>(
        "update server_alert_events
         set acknowledged_at = now(), acknowledged_by = $1
         where id = $2 and server_id = $3 and acknowledged_at is null
         returning id",
    )
    .bind(auth.user.id)
    .bind(id)
    .bind(access.server.id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("alert event not found or already acknowledged"))?;
    Ok(Json(helpers::ok(json!({ "id": updated }))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(offset: i64) -> MetricSample {
        MetricSample {
            cpu_percent: offset as f64,
            memory_bytes: offset,
            disk_bytes: offset,
            recorded_at: Utc::now() + chrono::Duration::seconds(offset),
        }
    }

    #[test]
    fn downsample_keeps_small_series_unchanged() {
        let rows: Vec<MetricSample> = (0..10).map(sample).collect();
        assert_eq!(downsample(rows).len(), 10);
    }

    #[test]
    fn downsample_caps_series_and_keeps_the_last_point() {
        let rows: Vec<MetricSample> = (0..1_000).map(sample).collect();
        let last = rows.last().unwrap().recorded_at;
        let sampled = downsample(rows);
        assert!(sampled.len() <= MAX_POINTS + 1);
        assert_eq!(sampled.last().unwrap().recorded_at, last);
    }

    #[test]
    fn score_penalises_failures_and_warnings() {
        let checks = vec![
            check("a", "A", "pass", String::new()),
            check("b", "B", "warn", String::new()),
            check("c", "C", "fail", String::new()),
        ];
        assert_eq!(score_checks(&checks), 50);
    }
}

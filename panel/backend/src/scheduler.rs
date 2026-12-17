use std::time::Duration;

use chrono::Utc;
use serde_json::json;
use uuid::Uuid;

use crate::daemon::NodeClient;
use crate::error::ApiResult;
use crate::models::{Schedule, ScheduleTask, Server};
use crate::routes::schedules::next_run_at;
use crate::state::AppState;

/// Every 20 seconds a single indexed query picks up due schedules. Each
/// schedule runs in its own task so a slow node cannot block others.
pub fn spawn(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(20));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            run_due(&state).await;
        }
    })
}

async fn run_due(state: &AppState) {
    let due = match sqlx::query_as::<_, Schedule>(
        "select id, server_id, name, cron_minute, cron_hour, cron_day, cron_month,
                cron_weekday, active, only_online, next_run_at, last_run_at, created_at, updated_at
         from schedules
         where active and next_run_at is not null and next_run_at <= now()
         order by next_run_at
         limit 25",
    )
    .fetch_all(&state.db)
    .await
    {
        Ok(rows) => rows,
        Err(err) => {
            tracing::warn!(error = %err, "unable to load due schedules");
            return;
        }
    };

    for schedule in due {
        let next = next_run_at(&schedule);
        sqlx::query("update schedules set next_run_at = $1, last_run_at = now() where id = $2")
            .bind(next)
            .bind(schedule.id)
            .execute(&state.db)
            .await
            .ok();

        let state = state.clone();
        tokio::spawn(async move {
            if let Err(err) = execute(&state, &schedule).await {
                tracing::warn!(schedule = %schedule.id, error = %err.detail, "schedule execution failed");
            }
        });
    }
}

async fn execute(state: &AppState, schedule: &Schedule) -> ApiResult<()> {
    let server = sqlx::query_as::<_, Server>(
        "select id, uuid, uuid_short, name, description, owner_id, node_id, egg_id,
                allocation_id, memory_mb, swap_mb, disk_mb, io_weight, cpu_percent,
                cpu_pinning, pids_limit, oom_disabled, image, startup, environment,
                status, suspended, install_status, install_log, container_id, backup_limit,
                transfer_status, last_started_at, created_at, updated_at
         from servers where id = $1",
    )
    .bind(schedule.server_id)
    .fetch_optional(&state.db)
    .await?;
    let Some(server) = server else {
        let _ = sqlx::query("update schedules set active = false where id = $1")
            .bind(schedule.id)
            .execute(&state.db)
            .await;
        return Ok(());
    };
    if server.suspended || server.install_status != "success" {
        return Ok(());
    }
    if schedule.only_online && server.status != "running" {
        tracing::debug!(schedule = %schedule.id, "skipping schedule: server is offline");
        return Ok(());
    }

    let tasks = sqlx::query_as::<_, ScheduleTask>(
        "select id, schedule_id, action, payload, time_offset, sequence
         from schedule_tasks where schedule_id = $1 order by sequence, time_offset",
    )
    .bind(schedule.id)
    .fetch_all(&state.db)
    .await?;
    if tasks.is_empty() {
        return Ok(());
    }

    let run_id: i64 = sqlx::query_scalar(
        "insert into schedule_runs (schedule_id, server_id, status)
         values ($1, $2, 'failed')
         returning id",
    )
    .bind(schedule.id)
    .bind(server.id)
    .fetch_one(&state.db)
    .await?;

    let mut tasks_run = 0i32;
    let outcome: ApiResult<()> = async {
        let node = crate::routes::client::load_node(state, server.node_id).await?;
        let client = NodeClient::new(state, node).await?;
        run_tasks(state, &server, &client, schedule, tasks, &mut tasks_run).await
    }
    .await;
    let (status, error) = match &outcome {
        Ok(()) => ("success", String::new()),
        Err(err) => ("failed", err.detail.chars().take(500).collect::<String>()),
    };
    let _ = sqlx::query(
        "update schedule_runs
         set status = $1, error = $2, tasks_run = $3, finished_at = now()
         where id = $4",
    )
    .bind(status)
    .bind(&error)
    .bind(tasks_run)
    .bind(run_id)
    .execute(&state.db)
    .await;
    let _ = sqlx::query(
        "delete from schedule_runs
         where schedule_id = $1 and id not in (
             select id from schedule_runs where schedule_id = $1
             order by started_at desc, id desc limit 50
         )",
    )
    .bind(schedule.id)
    .execute(&state.db)
    .await;

    outcome
}

async fn run_tasks(
    state: &AppState,
    server: &Server,
    client: &NodeClient,
    schedule: &Schedule,
    tasks: Vec<ScheduleTask>,
    tasks_run: &mut i32,
) -> ApiResult<()> {
    let mut elapsed = 0i32;
    for task in tasks {
        let wait = (task.time_offset - elapsed).max(0);
        if wait > 0 {
            tokio::time::sleep(Duration::from_secs(wait as u64)).await;
            elapsed += wait;
        }

        match task.action.as_str() {
            "start" => {
                if server.status == "offline" {
                    client.power(server.uuid, "start").await?;
                    update_status(state, server.id, "starting").await;
                }
            }
            "stop" => {
                if server.status == "running" || server.status == "starting" {
                    client.power(server.uuid, "stop").await?;
                    update_status(state, server.id, "stopping").await;
                }
            }
            "restart" => {
                client.power(server.uuid, "restart").await?;
                update_status(state, server.id, "starting").await;
            }
            "kill" => {
                client.power(server.uuid, "kill").await?;
                update_status(state, server.id, "offline").await;
            }
            "command" => {
                if server.status == "running" && !task.payload.trim().is_empty() {
                    client.command(server.uuid, task.payload.trim()).await?;
                }
            }
            "backup" => {
                let name = if task.payload.trim().is_empty() {
                    format!("Scheduled backup {}", Utc::now().format("%Y-%m-%d %H:%M"))
                } else {
                    task.payload.chars().take(120).collect()
                };
                let count: i64 = sqlx::query_scalar(
                    "select count(*) from backups where server_id = $1 and status in ('pending','running','restoring')",
                )
                .bind(server.id)
                .fetch_one(&state.db)
                .await?;
                if count < server.backup_limit as i64 {
                    let backup_id: Uuid = sqlx::query_scalar(
                        "insert into backups (server_id, name, status) values ($1, $2, 'pending')
                         returning id",
                    )
                    .bind(server.id)
                    .bind(&name)
                    .fetch_one(&state.db)
                    .await?;
                    crate::jobs::enqueue(
                        state,
                        "server:backup",
                        json!({ "backup_id": backup_id, "ignored_files": [] }),
                    )
                    .await?;
                }
            }
            other => tracing::warn!(action = other, "unknown schedule action"),
        }

        *tasks_run += 1;
        crate::helpers::activity(
            &state.db,
            server.id,
            None,
            "schedule:executed",
            json!({ "schedule": schedule.name, "action": task.action }),
            "",
        )
        .await;
    }

    Ok(())
}

async fn update_status(state: &AppState, server_id: Uuid, status: &str) {
    let _ = sqlx::query("update servers set status = $1, updated_at = now() where id = $2")
        .bind(status)
        .bind(server_id)
        .execute(&state.db)
        .await;
}

use std::time::Duration;

use chrono::Utc;
use reqwest::Method;
use serde_json::{json, Value};
use sqlx::PgPool;
use uuid::Uuid;

use crate::daemon::{self, NodeClient};
use crate::error::{ApiError, ApiResult};
use crate::models::{Backup, Job};
use crate::state::AppState;

pub const MAX_ATTEMPTS: i32 = 5;
const INSTALL_LOG_LIMIT: i64 = 131_072;

/// Queues a job and wakes the worker. Delivery is durable: the row exists
/// before the notification, so a lost wakeup is recovered by the periodic poll.
pub async fn enqueue(state: &AppState, kind: &str, payload: Value) -> ApiResult<i64> {
    let id: i64 =
        sqlx::query_scalar("insert into jobs (kind, payload) values ($1, $2) returning id")
            .bind(kind)
            .bind(payload)
            .fetch_one(&state.db)
            .await?;
    state.job_notify.notify_one();
    Ok(id)
}

pub fn spawn(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(20));
        loop {
            tokio::select! {
                _ = state.job_notify.notified() => {}
                _ = ticker.tick() => {
                    reap(&state.db).await;
                }
            }

            loop {
                match claim(&state.db).await {
                    Ok(Some(job)) => {
                        let result = process(&state, &job).await;
                        match result {
                            Ok(()) => complete(&state.db, job.id).await,
                            Err(err) => fail(&state, &job, &err).await,
                        }
                    }
                    Ok(None) => break,
                    Err(err) => {
                        tracing::error!(error = %err, "job worker could not claim work");
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        break;
                    }
                }
            }
        }
    })
}

async fn claim(db: &PgPool) -> Result<Option<Job>, sqlx::Error> {
    sqlx::query_as::<_, Job>(
        "update jobs set status = 'running', attempts = attempts + 1,
                        locked_at = now(), updated_at = now()
         where id = (
             select id from jobs
             where status = 'pending' and available_at <= now()
             order by available_at, id
             limit 1
             for update skip locked
         )
         returning id, kind, payload, attempts",
    )
    .fetch_optional(db)
    .await
}

async fn reap(db: &PgPool) {
    let result = sqlx::query(
        "update jobs set status = 'pending', locked_at = null, updated_at = now()
         where status = 'running' and locked_at < now() - interval '15 minutes'",
    )
    .execute(db)
    .await;
    if let Ok(result) = result {
        if result.rows_affected() > 0 {
            tracing::warn!(count = result.rows_affected(), "requeued stuck jobs");
        }
    }
}

async fn complete(db: &PgPool, id: i64) {
    let _ = sqlx::query("update jobs set status = 'completed', updated_at = now() where id = $1")
        .bind(id)
        .execute(db)
        .await;
}

async fn fail(state: &AppState, job: &Job, err: &ApiError) {
    let retryable = !matches!(job.kind.as_str(), "server:transfer");
    let retry = retryable && job.attempts < MAX_ATTEMPTS;
    let delay = chrono::Duration::seconds((job.attempts as i64 * 15).min(300));

    let _ = sqlx::query(
        "update jobs set status = $1, error = $2, locked_at = null,
                available_at = $3, updated_at = now()
         where id = $4",
    )
    .bind(if retry { "pending" } else { "failed" })
    .bind(&err.detail)
    .bind(Utc::now() + delay)
    .bind(job.id)
    .execute(&state.db)
    .await;

    match job.kind.as_str() {
        "server:install" | "server:reinstall" => {
            if let Some(server_id) = job.payload.get("server_id").and_then(Value::as_str) {
                if retry {
                    let _ = append_install_log(
                        &state.db,
                        server_id,
                        &format!(
                            "\n[blooming] attempt {} failed: {}\n",
                            job.attempts, err.detail
                        ),
                    )
                    .await;
                } else {
                    if let Err(flip_err) = sqlx::query(
                        "update servers set install_status = 'failed', status = 'offline',
                                install_log = left(coalesce(install_log, '') || $2, $3),
                                updated_at = now()
                         where id::text = $1",
                    )
                    .bind(server_id)
                    .bind(format!(
                        "\n[blooming] installation failed: {}\n",
                        err.detail
                    ))
                    .bind(INSTALL_LOG_LIMIT)
                    .execute(&state.db)
                    .await
                    {
                        tracing::warn!(server_id, error = %flip_err, "unable to mark server installation as failed");
                    }
                }
            }
        }
        "server:backup" => {
            if let Some(backup_id) = job.payload.get("backup_id").and_then(Value::as_str) {
                if let Ok(backup_id) = Uuid::parse_str(backup_id) {
                    let status = if retry { "pending" } else { "failed" };
                    let _ = sqlx::query("update backups set status = $1, error = $2 where id = $3")
                        .bind(status)
                        .bind(&err.detail)
                        .bind(backup_id)
                        .execute(&state.db)
                        .await;
                }
            }
        }
        "server:backup.restore" => {
            if let Some(backup_id) = job.payload.get("backup_id").and_then(Value::as_str) {
                if let Ok(backup_id) = Uuid::parse_str(backup_id) {
                    let _ = sqlx::query(
                        "update backups set status = 'completed', error = $1 where id = $2",
                    )
                    .bind(&err.detail)
                    .bind(backup_id)
                    .execute(&state.db)
                    .await;
                }
            }
        }
        "server:transfer" => {
            if let Some(server_id) = job.payload.get("server_id").and_then(Value::as_str) {
                let _ = sqlx::query(
                    "update servers set transfer_status = $1, updated_at = now() where id::text = $2",
                )
                .bind(format!("failed: {}", err.detail))
                .bind(server_id)
                .execute(&state.db)
                .await;
            }
        }
        _ => {}
    }

    tracing::warn!(job = job.id, kind = %job.kind, attempts = job.attempts, retry, error = %err.detail, "job failed");
}

async fn append_install_log(
    db: &PgPool,
    server_id: &str,
    message: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update servers set install_log = left(coalesce(install_log, '') || $2, $3), updated_at = now()
         where id::text = $1",
    )
    .bind(server_id)
    .bind(message)
    .bind(INSTALL_LOG_LIMIT)
    .execute(db)
    .await?;
    Ok(())
}

async fn process(state: &AppState, job: &Job) -> ApiResult<()> {
    match job.kind.as_str() {
        "server:install" | "server:reinstall" => run_install(state, &job.payload).await,
        "server:backup" => run_backup(state, &job.payload).await,
        "server:backup.restore" => run_restore(state, &job.payload).await,
        "server:transfer" => run_transfer(state, &job.payload).await,
        other => Err(ApiError::internal(format!("unknown job kind: {other}"))),
    }
}

async fn run_install(state: &AppState, payload: &Value) -> ApiResult<()> {
    let server_id = payload
        .get("server_id")
        .and_then(Value::as_str)
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or_else(|| ApiError::internal("install job is missing server_id"))?;

    let server = match super::routes::client::load_server_full(state, server_id).await {
        Ok(server) => server,
        Err(err) if err.status == axum::http::StatusCode::NOT_FOUND => return Ok(()),
        Err(err) => return Err(err),
    };

    sqlx::query(
        "update servers set status = 'installing', install_status = 'installing',
                install_log = '', updated_at = now()
         where id = $1",
    )
    .bind(server.id)
    .execute(&state.db)
    .await?;

    let node = super::routes::client::load_node(state, server.node_id).await?;
    let client = NodeClient::new(state, node).await?;
    let config = daemon::server_config(state, &server).await?;
    client.put_server_deferred(&config).await?;
    client.install(server.uuid).await?;

    let _ = sqlx::query(
        "update servers set install_status = 'installing', updated_at = now() where id = $1",
    )
    .bind(server.id)
    .execute(&state.db)
    .await;
    Ok(())
}

async fn run_backup(state: &AppState, payload: &Value) -> ApiResult<()> {
    let backup_id = payload
        .get("backup_id")
        .and_then(Value::as_str)
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or_else(|| ApiError::internal("backup job is missing backup_id"))?;
    let ignored: Vec<String> = payload
        .get("ignored_files")
        .and_then(|value| serde_json::from_value(value.clone()).ok())
        .unwrap_or_default();

    let backup = sqlx::query_as::<_, Backup>(
        "select id, uuid, server_id, name, bytes, checksum, status, error, created_at, completed_at
         from backups where id = $1",
    )
    .bind(backup_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("backup no longer exists"))?;
    if backup.status == "deleted" {
        return Ok(());
    }
    let server = super::routes::client::load_server_full(state, backup.server_id).await?;
    let node = super::routes::client::load_node(state, server.node_id).await?;
    let client = NodeClient::new(state, node).await?;
    sqlx::query("update backups set status = 'running', error = '' where id = $1")
        .bind(backup.id)
        .execute(&state.db)
        .await?;
    client
        .create_backup(server.uuid, backup.uuid, &backup.name, &ignored)
        .await?;
    Ok(())
}

async fn run_restore(state: &AppState, payload: &Value) -> ApiResult<()> {
    let backup_id = payload
        .get("backup_id")
        .and_then(Value::as_str)
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or_else(|| ApiError::internal("restore job is missing backup_id"))?;
    let backup = sqlx::query_as::<_, Backup>(
        "select id, uuid, server_id, name, bytes, checksum, status, error, created_at, completed_at
         from backups where id = $1",
    )
    .bind(backup_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("backup no longer exists"))?;
    let server = super::routes::client::load_server_full(state, backup.server_id).await?;
    let node = super::routes::client::load_node(state, server.node_id).await?;
    let client = NodeClient::new(state, node).await?;
    client.restore_backup(server.uuid, backup.uuid).await?;
    sqlx::query("update backups set status = 'completed', error = '' where id = $1")
        .bind(backup.id)
        .execute(&state.db)
        .await?;
    Ok(())
}

async fn run_transfer(state: &AppState, payload: &Value) -> ApiResult<()> {
    let server_id = payload
        .get("server_id")
        .and_then(Value::as_str)
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or_else(|| ApiError::internal("transfer job is missing server_id"))?;
    let target_node_id = payload
        .get("node_id")
        .and_then(Value::as_str)
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or_else(|| ApiError::internal("transfer job is missing node_id"))?;
    let target_allocation_id = payload
        .get("allocation_id")
        .and_then(Value::as_str)
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or_else(|| ApiError::internal("transfer job is missing allocation_id"))?;

    let server = super::routes::client::load_server_full(state, server_id).await?;
    if server.node_id == target_node_id {
        return Err(ApiError::validation("server is already on that node"));
    }
    sqlx::query("update servers set transfer_status = 'running', updated_at = now() where id = $1")
        .bind(server.id)
        .execute(&state.db)
        .await?;

    let source_node = super::routes::client::load_node(state, server.node_id).await?;
    let target_node = super::routes::client::load_node(state, target_node_id).await?;
    let (allocation_ip, allocation_port): (String, i32) = sqlx::query_as(
        "select ip, port from allocations where id = $1 and node_id = $2 and server_id is null",
    )
    .bind(target_allocation_id)
    .bind(target_node_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::validation("target allocation is not free"))?;

    let source = NodeClient::new(state, source_node).await?;
    let target = NodeClient::new(state, target_node).await?;

    let was_running = server.status == "running" || server.status == "starting";
    if was_running {
        let _ = source.power(server.uuid, "stop").await;
        tokio::time::sleep(Duration::from_secs(3)).await;
    }

    let mut config = daemon::server_config(state, &server).await?;
    config["allocations"] = json!([{ "ip": allocation_ip, "port": allocation_port }]);
    if let Some(environment) = config.get_mut("environment").and_then(Value::as_object_mut) {
        environment.insert("SERVER_PORT".into(), json!(allocation_port));
        environment.insert("SERVER_IP".into(), json!(allocation_ip));
    }
    target.put_server(&config).await?;

    let export = source
        .send(
            Method::GET,
            &format!("/servers/{}/transfer/export", server.uuid),
            None,
        )
        .await?;
    let body = reqwest::Body::wrap_stream(export.bytes_stream());
    target
        .send_streaming(
            Method::POST,
            &format!("/servers/{}/transfer/import", server.uuid),
            body,
        )
        .await?;

    let mut tx = state.db.begin().await?;
    sqlx::query("update allocations set server_id = null where server_id = $1")
        .bind(server.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("update allocations set server_id = $1 where id = $2")
        .bind(server.id)
        .bind(target_allocation_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "update servers set node_id = $1, allocation_id = $2, status = 'offline',
                transfer_status = null, container_id = null, updated_at = now()
         where id = $3",
    )
    .bind(target_node_id)
    .bind(target_allocation_id)
    .bind(server.id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    if let Err(err) = source.delete_server(server.uuid, true).await {
        tracing::warn!(server = %server.uuid, error = %err, "unable to remove source container after transfer");
    }

    let updated = super::routes::client::load_server_full(state, server.id).await?;
    if let Ok(config) = daemon::server_config(state, &updated).await {
        let _ = target.put_server(&config).await;
    }
    if was_running {
        let _ = target.power(updated.uuid, "start").await;
        let _ = sqlx::query("update servers set status = 'starting' where id = $1")
            .bind(updated.id)
            .execute(&state.db)
            .await;
    }

    tracing::info!(server = %updated.uuid, node = %target.node.name, "server transferred");
    Ok(())
}

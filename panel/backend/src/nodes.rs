use std::time::Duration;

use chrono::Utc;
use serde_json::Value;
use uuid::Uuid;

use crate::daemon::{self, NodeClient};
use crate::models::{Node, Server};
use crate::state::AppState;

/// Periodically verifies every node, records its daemon version and
/// reconciles container states. A node that comes back after being offline is
/// re-synchronised once, so no manual action is needed.
pub fn spawn(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(60));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            check_all(&state).await;
        }
    })
}

async fn check_all(state: &AppState) {
    let nodes = match sqlx::query_as::<_, Node>(
        "select id, name, description, location, fqdn, scheme, port, daemon_token_enc,
                daemon_token_hash, fingerprint, verify_tls, memory_mb, disk_mb, cpu_cores,
                maintenance, daemon_version, last_seen_at, created_at, updated_at
         from nodes order by name",
    )
    .fetch_all(&state.db)
    .await
    {
        Ok(nodes) => nodes,
        Err(err) => {
            tracing::warn!(error = %err, "unable to load nodes for health check");
            return;
        }
    };

    for node in nodes {
        let was_offline = node
            .last_seen_at
            .map(|seen| Utc::now().signed_duration_since(seen).num_seconds() > 180)
            .unwrap_or(true);
        match tokio::time::timeout(Duration::from_secs(10), probe(state, &node)).await {
            Ok(Ok(())) => {
                if was_offline {
                    tracing::info!(node = %node.name, "node recovered, synchronising servers");
                    if let Err(err) = daemon::sync_node(state, &node).await {
                        tracing::warn!(node = %node.name, error = %err, "recovery sync failed");
                    }
                }
            }
            Ok(Err(err)) => {
                tracing::debug!(node = %node.name, error = %err.detail, "node unreachable");
            }
            Err(_) => {
                tracing::debug!(node = %node.name, "node health check timed out");
            }
        }
    }
}

async fn probe(state: &AppState, node: &Node) -> Result<(), crate::error::ApiError> {
    let client = NodeClient::new(state, node.clone()).await?;
    let system = client.system().await?;
    let version = system
        .get("version")
        .and_then(Value::as_str)
        .map(str::to_string);
    sqlx::query(
        "update nodes set last_seen_at = now(), daemon_version = coalesce($1, daemon_version)
         where id = $2",
    )
    .bind(version)
    .bind(node.id)
    .execute(&state.db)
    .await?;

    let stats = match client.get("/servers/stats").await {
        Ok(stats) => stats,
        Err(err) => {
            tracing::debug!(node = %node.name, error = %err, "stats unavailable during health check");
            return Ok(());
        }
    };
    reconcile_states(state, node.id, stats).await;
    Ok(())
}

async fn reconcile_states(state: &AppState, node_id: Uuid, stats: Value) {
    let Some(map) = stats.as_object() else {
        return;
    };
    {
        // Sample fleet aggregates for the admin node history (1.1.0). One row
        // per successful poll; samples older than a week are pruned here so
        // the table stays small without a separate maintenance job.
        let mut running = 0i32;
        let mut cpu_total = 0f64;
        let mut memory_total = 0i64;
        let mut disk_total = 0i64;
        for value in map.values() {
            if value.get("state").and_then(Value::as_str) == Some("running") {
                running += 1;
            }
            cpu_total += value
                .get("cpu_percent")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            memory_total += value
                .get("memory_bytes")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            disk_total += value
                .get("disk_bytes")
                .and_then(Value::as_i64)
                .unwrap_or(0);
        }
        let _ = sqlx::query(
            "insert into node_metric_samples
                (node_id, servers_total, servers_running, cpu_percent, memory_bytes, disk_bytes)
             values ($1, $2, $3, $4, $5, $6)",
        )
        .bind(node_id)
        .bind(map.len() as i32)
        .bind(running)
        .bind(cpu_total)
        .bind(memory_total)
        .bind(disk_total)
        .execute(&state.db)
        .await;
        let _ = sqlx::query(
            "delete from node_metric_samples where recorded_at < now() - interval '7 days'",
        )
        .execute(&state.db)
        .await;
    }
    let servers = match sqlx::query_as::<_, Server>(
        "select id, uuid, uuid_short, name, description, owner_id, node_id, egg_id,
                allocation_id, memory_mb, swap_mb, disk_mb, io_weight, cpu_percent,
                cpu_pinning, pids_limit, oom_disabled, image, startup, environment,
                status, suspended, install_status, install_log, container_id, backup_limit,
                transfer_status, last_started_at, created_at, updated_at
         from servers where node_id = $1",
    )
    .bind(node_id)
    .fetch_all(&state.db)
    .await
    {
        Ok(servers) => servers,
        Err(_) => return,
    };

    for server in servers {
        if server.suspended || server.install_status != "success" {
            continue;
        }
        let Some(entry) = map.get(&server.uuid.to_string()) else {
            if server.status == "running" || server.status == "starting" {
                let _ = sqlx::query("update servers set status = 'offline' where id = $1")
                    .bind(server.id)
                    .execute(&state.db)
                    .await;
            }
            continue;
        };
        let state_name = entry
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let mapped = match state_name {
            "running" => "running",
            "starting" => "starting",
            "stopping" => "stopping",
            "offline" | "stopped" | "exited" => "offline",
            _ => continue,
        };
        if mapped != server.status {
            let _ = sqlx::query("update servers set status = $1, updated_at = now() where id = $2")
                .bind(mapped)
                .bind(server.id)
                .execute(&state.db)
                .await;
        }
        if let Some(container) = entry.get("container_id").and_then(Value::as_str) {
            if server.container_id.as_deref() != Some(container) {
                let _ = sqlx::query("update servers set container_id = $1 where id = $2")
                    .bind(container)
                    .bind(server.id)
                    .execute(&state.db)
                    .await;
            }
        }
    }
}

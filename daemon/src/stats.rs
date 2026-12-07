use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;

use crate::docker;
use crate::state::{AppState, ServerEntry};

#[derive(Clone, Debug, Default, Serialize)]
pub struct ServerStats {
    pub state: String,
    pub cpu_percent: f64,
    pub memory_bytes: u64,
    pub memory_limit_bytes: u64,
    pub disk_bytes: u64,
    pub network_rx_bytes: u64,
    pub network_tx_bytes: u64,
    pub uptime_seconds: u64,
    pub container_id: String,
}

pub fn offline(disk_bytes: u64) -> ServerStats {
    ServerStats {
        state: "offline".into(),
        disk_bytes,
        ..Default::default()
    }
}

/// Collect one server's statistics. Docker calls are bounded so a hung
/// daemon never blocks the panel dashboard.
pub async fn collect(state: &AppState, entry: &Arc<ServerEntry>) -> ServerStats {
    let config = entry.config();
    let name = config.container_name();

    let disk = {
        let entry = entry.clone();
        let dir = state.server_dir(&config.uuid);
        tokio::task::spawn_blocking(move || entry.disk_usage(&dir))
            .await
            .unwrap_or(0)
    };

    let info = match tokio::time::timeout(
        Duration::from_millis(1000),
        docker::inspect(&state.docker, &name),
    )
    .await
    {
        Ok(Ok(info)) => info,
        _ => return offline(disk),
    };

    let running = info.state.as_ref().and_then(|s| s.running).unwrap_or(false);
    let container_id = info.id.clone().unwrap_or_default();
    let started_at = info
        .state
        .as_ref()
        .and_then(|s| s.started_at.clone())
        .filter(|s| !s.is_empty() && !s.starts_with("0001-"));

    if !running {
        let mut stats = offline(disk);
        stats.container_id = container_id;
        return stats;
    }

    let mut stats = ServerStats {
        state: if entry.starting.load(std::sync::atomic::Ordering::Relaxed) {
            "starting".into()
        } else {
            "running".into()
        },
        disk_bytes: disk,
        container_id,
        memory_limit_bytes: (config.limits.memory_mb.max(0) as u64) * 1024 * 1024,
        uptime_seconds: started_at
            .as_deref()
            .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
            .map(|started| {
                (chrono::Utc::now() - started.with_timezone(&chrono::Utc))
                    .num_seconds()
                    .max(0) as u64
            })
            .unwrap_or(0),
        ..Default::default()
    };

    let options = bollard::container::StatsOptions {
        stream: false,
        one_shot: true,
    };
    if let Ok(Some(raw)) = tokio::time::timeout(
        Duration::from_millis(1200),
        first_stat(&state.docker, &name, options),
    )
    .await
    {
        let cpu_delta = raw
            .cpu_stats
            .cpu_usage
            .total_usage
            .saturating_sub(raw.precpu_stats.cpu_usage.total_usage) as f64;
        let system_delta = raw
            .cpu_stats
            .system_cpu_usage
            .unwrap_or_default()
            .saturating_sub(raw.precpu_stats.system_cpu_usage.unwrap_or_default())
            as f64;
        let online_cpus = raw
            .cpu_stats
            .online_cpus
            .or_else(|| {
                raw.cpu_stats
                    .cpu_usage
                    .percpu_usage
                    .as_ref()
                    .map(|v| v.len() as u64)
            })
            .unwrap_or(1)
            .max(1) as f64;
        if system_delta > 0.0 && cpu_delta > 0.0 {
            stats.cpu_percent = (cpu_delta / system_delta) * online_cpus * 100.0;
        }

        let usage = raw.memory_stats.usage.unwrap_or(0);
        let cache = match raw.memory_stats.stats.as_ref() {
            Some(bollard::container::MemoryStatsStats::V2(v2)) => v2.inactive_file,
            Some(bollard::container::MemoryStatsStats::V1(v1)) => v1.total_inactive_file,
            None => 0,
        };
        stats.memory_bytes = usage.saturating_sub(cache);
        if let Some(limit) = raw.memory_stats.limit {
            if limit > 0 {
                stats.memory_limit_bytes = limit;
            }
        }
        if let Some(networks) = raw.networks {
            for network in networks.values() {
                stats.network_rx_bytes += network.rx_bytes;
                stats.network_tx_bytes += network.tx_bytes;
            }
        } else if let Some(network) = raw.network {
            stats.network_rx_bytes = network.rx_bytes;
            stats.network_tx_bytes = network.tx_bytes;
        }
    }

    stats
}

async fn first_stat(
    docker: &bollard::Docker,
    name: &str,
    options: bollard::container::StatsOptions,
) -> Option<bollard::container::Stats> {
    use futures_util::StreamExt;
    let mut stream = docker.stats(name, Some(options));
    stream.next().await.and_then(Result::ok)
}

/// One call per node for the dashboard: every configured server, bounded
/// concurrency, each with a short timeout.
pub async fn collect_all(state: &AppState) -> std::collections::HashMap<String, ServerStats> {
    use futures_util::stream::{self, StreamExt};

    let entries = state.store.list();
    stream::iter(entries.into_iter().map(|entry| {
        let state = state.clone();
        async move {
            let uuid = entry.config().uuid;
            let stats = collect(&state, &entry).await;
            (uuid, stats)
        }
    }))
    .buffer_unordered(8)
    .collect::<Vec<_>>()
    .await
    .into_iter()
    .collect()
}

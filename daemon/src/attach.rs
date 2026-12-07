use std::sync::Arc;
use std::time::Duration;

use bollard::container::{AttachContainerOptions, LogsOptions};
use futures_util::StreamExt;

use crate::docker;
use crate::state::{AppState, ServerEntry};

/// Start the Docker attach task if one is not already running.
pub fn ensure(state: &AppState, entry: &Arc<ServerEntry>) {
    if !entry.console.begin_attach() {
        return;
    }
    let state = state.clone();
    let entry = entry.clone();
    tokio::spawn(async move {
        if let Err(err) = attach_loop(state, entry.clone()).await {
            tracing::debug!(uuid = %entry.config().uuid, error = %err, "console attach ended");
        }
        entry.console.end_attach();
    });
}

async fn attach_loop(state: AppState, entry: Arc<ServerEntry>) -> anyhow::Result<()> {
    let config = entry.config();
    let name = config.container_name();
    if !docker::is_running(&state.docker, &name).await {
        return Ok(());
    }

    entry.console.clear();

    // Replay the last lines of the container log so a fresh console is useful.
    let log_options = LogsOptions::<String> {
        follow: false,
        stdout: true,
        stderr: true,
        since: 0,
        until: 0,
        timestamps: false,
        tail: "120".to_string(),
    };
    let mut partial = String::new();
    let mut log_stream = state.docker.logs(&name, Some(log_options));
    while let Some(item) = log_stream.next().await {
        match item {
            Ok(chunk) => feed(chunk.into_bytes().as_ref(), &mut partial, &entry),
            Err(_) => break,
        }
    }
    flush(&mut partial, &entry);

    let attach = state
        .docker
        .attach_container(
            &name,
            Some(AttachContainerOptions::<String> {
                stdin: Some(false),
                stdout: Some(true),
                stderr: Some(true),
                stream: Some(true),
                logs: Some(false),
                detach_keys: None,
            }),
        )
        .await;

    let mut output = match attach {
        Ok(results) => results.output,
        Err(err) => {
            tracing::debug!(uuid = %config.uuid, error = %err, "unable to attach console");
            return Ok(());
        }
    };

    let mut ticker = tokio::time::interval(Duration::from_secs(2));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            _ = entry.console.stop_future() => break,
            _ = ticker.tick() => {
                if entry.console.subscribers() == 0 {
                    break;
                }
            }
            item = output.next() => {
                match item {
                    Some(Ok(chunk)) => feed(chunk.into_bytes().as_ref(), &mut partial, &entry),
                    Some(Err(_)) | None => break,
                }
            }
        }
    }
    flush(&mut partial, &entry);
    Ok(())
}

fn feed(bytes: &[u8], partial: &mut String, entry: &Arc<ServerEntry>) {
    partial.push_str(&String::from_utf8_lossy(bytes));
    while let Some(index) = partial.find('\n') {
        let line: String = partial.drain(..=index).collect();
        let line = line.trim_end_matches(['\n', '\r']).to_string();
        if !line.is_empty() {
            entry.console.push(line);
        }
    }
    if partial.len() > 64 * 1024 {
        let line = partial.clone();
        partial.clear();
        entry.console.push(line);
    }
}

fn flush(partial: &mut String, entry: &Arc<ServerEntry>) {
    let remaining = partial.trim_end_matches(['\n', '\r']).to_string();
    partial.clear();
    if !remaining.is_empty() {
        entry.console.push(remaining);
    }
}

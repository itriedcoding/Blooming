use std::time::{Duration, Instant};

use bollard::container::{AttachContainerOptions, KillContainerOptions, StopContainerOptions};
use bollard::exec::{CreateExecOptions, StartExecResults};
use bollard::models::ContainerInspectResponse;
use tokio::io::AsyncWriteExt;

use crate::docker;
use crate::egg;
use crate::error::{ApiError, ApiResult};
use crate::state::{AppState, ServerEntry};

pub async fn power(state: &AppState, uuid: &str, action: &str) -> ApiResult<()> {
    let entry = state.entry(uuid)?;
    let config = entry.config();
    if config.suspended && !matches!(action, "stop" | "kill") {
        return Err(ApiError::conflict("server is suspended"));
    }
    match action {
        "start" => start(state, &entry).await,
        "stop" => stop(state, &entry).await,
        "restart" => {
            stop(state, &entry).await?;
            start(state, &entry).await
        }
        "kill" => kill(state, &entry).await,
        other => Err(ApiError::bad_request(format!(
            "unknown power action {other}"
        ))),
    }
}

pub async fn start(state: &AppState, entry: &ServerEntry) -> ApiResult<()> {
    let config = entry.config();
    let name = config.container_name();

    if docker::is_running(&state.docker, &name).await {
        return Ok(());
    }

    let volume = state.server_dir(&config.uuid);
    docker::ensure_container(&state.docker, &volume, &config).await?;

    let apply_config = config.clone();
    let apply_dir = volume.clone();
    match tokio::task::spawn_blocking(move || egg::apply_config_files(&apply_config, &apply_dir))
        .await
    {
        Ok(lines) => {
            for line in lines {
                entry.console.push(format!("[blooming] {line}"));
            }
        }
        Err(err) => tracing::warn!(error = %err, "config file task failed"),
    }

    state
        .docker
        .start_container(
            &name,
            None::<bollard::container::StartContainerOptions<String>>,
        )
        .await?;

    let markers = config.startup_done_markers();
    entry
        .starting
        .store(!markers.is_empty(), std::sync::atomic::Ordering::SeqCst);
    entry.console.push_status(if markers.is_empty() {
        "running"
    } else {
        "starting"
    });

    if !markers.is_empty() {
        let state = state.clone();
        let uuid = config.uuid.clone();
        tokio::spawn(async move {
            watch_startup(state, uuid, markers).await;
        });
    }
    Ok(())
}

async fn watch_startup(state: AppState, uuid: String, markers: Vec<String>) {
    use futures_util::StreamExt;

    let Some(entry) = state.store.get(&uuid) else {
        return;
    };
    let config = entry.config();
    let name = config.container_name();
    let options = bollard::container::LogsOptions::<String> {
        follow: true,
        stdout: true,
        stderr: true,
        since: 0,
        until: 0,
        timestamps: false,
        tail: "0".to_string(),
    };

    let finished = tokio::time::timeout(Duration::from_secs(120), async {
        let mut stream = state.docker.logs(&name, Some(options));
        while let Some(item) = stream.next().await {
            let Ok(chunk) = item else { break };
            let text = String::from_utf8_lossy(chunk.into_bytes().as_ref()).to_string();
            if markers.iter().any(|marker| text.contains(marker)) {
                return;
            }
            if !docker::is_running(&state.docker, &name).await {
                return;
            }
        }
    })
    .await;

    if finished.is_err() {
        tracing::debug!(uuid = %uuid, "startup done marker not seen within 120s");
    }
    entry
        .starting
        .store(false, std::sync::atomic::Ordering::SeqCst);
    if docker::is_running(&state.docker, &name).await {
        entry.console.push_status("running");
    }
}

pub async fn stop(state: &AppState, entry: &ServerEntry) -> ApiResult<()> {
    let config = entry.config();
    let name = config.container_name();
    if !docker::is_running(&state.docker, &name).await {
        entry
            .starting
            .store(false, std::sync::atomic::Ordering::SeqCst);
        return Ok(());
    }

    entry.console.push_status("stopping");
    if let Some(command) = config.stop_command() {
        let _ = send_command_inner(state, &name, &command).await;
    }

    let timeout = Duration::from_secs(config.stop_timeout().max(5));
    let started = Instant::now();
    while started.elapsed() < timeout {
        if !docker::is_running(&state.docker, &name).await {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    if docker::is_running(&state.docker, &name).await {
        let _ = state
            .docker
            .stop_container(&name, Some(StopContainerOptions { t: 10 }))
            .await;
    }
    if docker::is_running(&state.docker, &name).await {
        let _ = state
            .docker
            .kill_container(&name, Some(KillContainerOptions { signal: "SIGKILL" }))
            .await;
    }

    entry
        .starting
        .store(false, std::sync::atomic::Ordering::SeqCst);
    entry.console.push_status("offline");
    Ok(())
}

pub async fn kill(state: &AppState, entry: &ServerEntry) -> ApiResult<()> {
    let config = entry.config();
    let name = config.container_name();
    entry
        .starting
        .store(false, std::sync::atomic::Ordering::SeqCst);
    if docker::is_running(&state.docker, &name).await {
        let _ = state
            .docker
            .kill_container(&name, Some(KillContainerOptions { signal: "SIGKILL" }))
            .await;
    }
    entry.console.push_status("offline");
    Ok(())
}

pub async fn send_command(state: &AppState, entry: &ServerEntry, command: &str) -> ApiResult<()> {
    if command.trim().is_empty() {
        return Err(ApiError::bad_request("command is empty"));
    }
    if command.len() > 4096 {
        return Err(ApiError::bad_request("command is too long"));
    }
    let config = entry.config();
    if config.suspended {
        return Err(ApiError::conflict("server is suspended"));
    }
    let name = config.container_name();
    if !docker::is_running(&state.docker, &name).await {
        return Err(ApiError::conflict("server is not running"));
    }
    send_command_inner(state, &name, command).await
}

async fn send_command_inner(state: &AppState, name: &str, command: &str) -> ApiResult<()> {
    let mut attach = state
        .docker
        .attach_container(
            name,
            Some(AttachContainerOptions::<String> {
                stdin: Some(true),
                stdout: Some(false),
                stderr: Some(false),
                stream: Some(true),
                logs: Some(false),
                detach_keys: None,
            }),
        )
        .await?;

    let payload = format!("{command}\n");
    let write = async {
        attach.input.write_all(payload.as_bytes()).await?;
        attach.input.flush().await?;
        anyhow::Ok(())
    };
    tokio::time::timeout(Duration::from_secs(5), write)
        .await
        .map_err(|_| ApiError::unavailable("timed out writing to the server console"))?
        .map_err(|err| ApiError::internal(err.to_string()))?;
    Ok(())
}

/// Execute a short command inside the container (used for diagnostics and
/// installs). Returns combined stdout and stderr.
pub async fn exec_capture(state: &AppState, name: &str, command: &[String]) -> ApiResult<String> {
    let exec = state
        .docker
        .create_exec(
            name,
            CreateExecOptions::<String> {
                attach_stdout: Some(true),
                attach_stderr: Some(true),
                attach_stdin: Some(false),
                tty: Some(false),
                cmd: Some(command.to_vec()),
                ..Default::default()
            },
        )
        .await?;
    let started = state.docker.start_exec(&exec.id, None).await?;
    let mut captured = String::new();
    if let StartExecResults::Attached { mut output, .. } = started {
        use futures_util::StreamExt;
        while let Some(item) = output.next().await {
            if let Ok(chunk) = item {
                captured.push_str(&String::from_utf8_lossy(chunk.into_bytes().as_ref()));
            }
        }
    }
    Ok(captured)
}

pub fn state_label(info: &ContainerInspectResponse, starting: bool) -> String {
    let running = info.state.as_ref().and_then(|s| s.running).unwrap_or(false);
    if !running {
        return "offline".into();
    }
    if starting {
        return "starting".into();
    }
    match info.state.as_ref().and_then(|s| s.status.as_ref()) {
        Some(bollard::models::ContainerStateStatusEnum::RESTARTING) => "starting".into(),
        _ => "running".into(),
    }
}

pub async fn server_state(state: &AppState, entry: &ServerEntry) -> String {
    let config = entry.config();
    let name = config.container_name();
    match docker::inspect(&state.docker, &name).await {
        Ok(info) => state_label(
            &info,
            entry.starting.load(std::sync::atomic::Ordering::Relaxed),
        ),
        Err(_) => "offline".into(),
    }
}

/// Remove the container and optionally the volume. Refuses to remove paths
/// outside the daemon's server root.
pub async fn destroy(state: &AppState, uuid: &str, purge: bool) -> ApiResult<()> {
    if uuid::Uuid::parse_str(uuid).is_err() {
        return Err(ApiError::bad_request("invalid server UUID"));
    }
    let entry = state.store.remove(uuid);
    let Some(entry) = entry else {
        if purge {
            let dir = state.config.server_dir(uuid);
            if dir.exists() {
                let root = state
                    .config
                    .servers_root()
                    .canonicalize()
                    .unwrap_or_default();
                if dir
                    .canonicalize()
                    .map(|d| d.starts_with(&root))
                    .unwrap_or(false)
                {
                    let _ = std::fs::remove_dir_all(&dir);
                }
            }
        }
        return Ok(());
    };
    let config = entry.config();
    let name = config.container_name();
    entry.console.reset();
    let _ = state
        .docker
        .kill_container(&name, Some(KillContainerOptions { signal: "SIGKILL" }))
        .await;
    let _ = docker::remove(&state.docker, &name).await;

    if purge {
        let dir = state.config.server_dir(uuid);
        let root = state
            .config
            .servers_root()
            .canonicalize()
            .unwrap_or_default();
        if dir.exists()
            && dir
                .canonicalize()
                .map(|canonical| canonical.starts_with(&root))
                .unwrap_or(false)
        {
            std::fs::remove_dir_all(&dir).map_err(|err| {
                ApiError::internal(format!("unable to delete server volume: {err}"))
            })?;
        }
        let backup_dir = state.config.backups_root().join(uuid);
        if backup_dir.exists() {
            let _ = std::fs::remove_dir_all(backup_dir);
        }
    }
    Ok(())
}

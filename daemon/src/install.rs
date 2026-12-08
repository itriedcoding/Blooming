use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bollard::container::{
    Config, CreateContainerOptions, LogsOptions, RemoveContainerOptions, StartContainerOptions,
};
use bollard::models::{HostConfig, HostConfigLogConfig, RestartPolicy, RestartPolicyNameEnum};
use futures_util::StreamExt;

use crate::docker;
use crate::egg;
use crate::error::{ApiError, ApiResult};
use crate::state::{AppState, ServerEntry, MIB};

const INSTALL_LOG_LIMIT: usize = 4 * 1024 * 1024;

/// Start an installation in the background. The panel receives status and log
/// updates through callbacks; this handler returns immediately.
pub async fn start(state: AppState, uuid: &str) -> ApiResult<()> {
    let entry = state.entry(uuid)?;
    let config = entry.config();
    if config.suspended {
        return Err(ApiError::conflict("server is suspended"));
    }
    if entry.installing.swap(true, Ordering::SeqCst) {
        return Err(ApiError::conflict("an installation is already running"));
    }

    let uuid = uuid.to_string();
    tokio::spawn(async move {
        let result = run_install(&state, &uuid, &entry).await;
        entry.installing.store(false, Ordering::SeqCst);
        if let Err(err) = result {
            tracing::error!(uuid = %uuid, error = %err, "installation failed");
        }
    });
    Ok(())
}

async fn run_install(state: &AppState, uuid: &str, entry: &Arc<ServerEntry>) -> ApiResult<()> {
    let config = entry.config();
    let container_image = config
        .egg
        .scripts
        .get("installation")
        .and_then(|v| v.get("container"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&config.image)
        .to_string();
    let entrypoint = config
        .egg
        .scripts
        .get("installation")
        .and_then(|v| v.get("entrypoint"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("/bin/sh")
        .to_string();
    let script = config
        .egg
        .scripts
        .get("installation")
        .and_then(|v| v.get("script"))
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let script = normalize_script(&script);

    if script.trim().is_empty() {
        let message = "egg does not define an installation script";
        entry.set_install_status("failed");
        state.panel.install(uuid, "failed", "", Some(message));
        return Err(ApiError::bad_request(message));
    }

    let volume = state.server_dir(uuid);
    let meta_dir = volume.join(".blooming");
    std::fs::create_dir_all(&meta_dir)
        .map_err(|err| ApiError::internal(format!("unable to create server volume: {err}")))?;
    crate::files::set_private_dir(&volume);
    let script_path = meta_dir.join("install.sh");
    std::fs::write(&script_path, &script)
        .map_err(|err| ApiError::internal(format!("unable to write install script: {err}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o700));
    }
    let log_path = meta_dir.join("install.log");
    let _ = std::fs::File::create(&log_path);

    // Installation always runs against a stopped runtime container.
    let runtime_name = config.container_name();
    if docker::is_running(&state.docker, &runtime_name).await {
        let _ = state
            .docker
            .stop_container(
                &runtime_name,
                Some(bollard::container::StopContainerOptions { t: 10 }),
            )
            .await;
    }

    state.panel.install(
        uuid,
        "installing",
        &format!("pulling installation image {container_image}\n"),
        None,
    );
    if let Err(err) = docker::ensure_image(&state.docker, &container_image).await {
        let message = format!("unable to pull installation image {container_image}: {err}");
        entry.set_install_status("failed");
        state.panel.install(uuid, "failed", "", Some(&message));
        return Err(ApiError::internal(message));
    }

    let install_name = format!("blooming-install-{}", config.uuid_short);
    let _ = state
        .docker
        .remove_container(
            &install_name,
            Some(RemoveContainerOptions {
                v: false,
                force: true,
                link: false,
            }),
        )
        .await;

    let mut env = config.container_env();
    env.push(format!("SERVER_UUID={uuid}"));
    env.push("BLOOMING_INSTALL=1".into());

    let memory = (config.limits.memory_mb.max(0) * MIB).max(1024 * MIB);
    let host_config = HostConfig {
        binds: Some(vec![format!("{}:/mnt/server:rw", volume.display())]),
        memory: Some(memory),
        memory_swap: Some(memory),
        pids_limit: Some(512),
        security_opt: Some(vec!["no-new-privileges".into()]),
        tmpfs: Some(HashMap::from([("/tmp".to_string(), "size=1g".to_string())])),
        network_mode: Some("bridge".into()),
        privileged: Some(false),
        restart_policy: Some(RestartPolicy {
            name: Some(RestartPolicyNameEnum::NO),
            maximum_retry_count: None,
        }),
        log_config: Some(HostConfigLogConfig {
            typ: Some("json-file".into()),
            config: Some(HashMap::from([
                ("max-size".into(), "10m".into()),
                ("max-file".into(), "1".into()),
            ])),
        }),
        ..Default::default()
    };

    let entrypoint_parts: Vec<String> = entrypoint.split_whitespace().map(str::to_string).collect();
    let create_config = Config::<String> {
        image: Some(container_image),
        entrypoint: Some(entrypoint_parts),
        cmd: Some(vec!["/mnt/server/.blooming/install.sh".into()]),
        working_dir: Some("/mnt/server".into()),
        env: Some(env),
        labels: Some(HashMap::from([
            (docker::MANAGED_LABEL.to_string(), "true".to_string()),
            (docker::SERVER_LABEL.to_string(), uuid.to_string()),
        ])),
        host_config: Some(host_config),
        ..Default::default()
    };

    state
        .docker
        .create_container(
            Some(CreateContainerOptions {
                name: install_name.clone(),
                platform: None,
            }),
            create_config,
        )
        .await
        .map_err(|err| {
            state.panel.install(
                uuid,
                "failed",
                "",
                Some(&format!("unable to create install container: {err}")),
            );
            ApiError::internal(format!("unable to create install container: {err}"))
        })?;

    entry.console.push("[blooming] running installation".into());
    entry.console.push_status("installing");
    entry.set_install_status("installing");
    state
        .panel
        .install(uuid, "installing", "installation started\n", None);

    state
        .docker
        .start_container(&install_name, None::<StartContainerOptions<String>>)
        .await?;

    let log_file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .ok();
    let mut log_file = log_file;
    let mut log_tail: Vec<String> = Vec::new();
    let mut written: usize = 0;
    let mut last_report = Instant::now();
    let mut total_tail: Vec<u8> = Vec::new();

    let options = LogsOptions::<String> {
        follow: true,
        stdout: true,
        stderr: true,
        since: 0,
        until: 0,
        timestamps: false,
        tail: "all".to_string(),
    };

    let deadline = Duration::from_secs(60 * 60);
    let started = Instant::now();
    let mut stream = state.docker.logs(&install_name, Some(options));
    loop {
        let next = tokio::time::timeout(Duration::from_secs(30), stream.next()).await;
        match next {
            Ok(Some(Ok(chunk))) => {
                let bytes = chunk.into_bytes();
                if let Some(file) = log_file.as_mut() {
                    use std::io::Write;
                    if written < INSTALL_LOG_LIMIT {
                        let _ = file.write_all(bytes.as_ref());
                        written += bytes.len();
                    }
                }
                let text = String::from_utf8_lossy(bytes.as_ref()).to_string();
                for line in text.lines() {
                    if !line.trim().is_empty() {
                        entry.console.push(format!("[install] {line}"));
                        log_tail.push(line.to_string());
                        if log_tail.len() > 500 {
                            log_tail.remove(0);
                        }
                    }
                }
                total_tail.extend_from_slice(bytes.as_ref());
                if total_tail.len() > 64 * 1024 {
                    let excess = total_tail.len() - 64 * 1024;
                    total_tail.drain(..excess);
                }
                if last_report.elapsed() >= Duration::from_secs(3) {
                    let tail = String::from_utf8_lossy(&total_tail).to_string();
                    state.panel.install(uuid, "installing", &tail, None);
                    last_report = Instant::now();
                }
            }
            Ok(Some(Err(err))) => {
                tracing::warn!(uuid = %uuid, error = %err, "install log stream error");
                break;
            }
            Ok(None) => break,
            Err(_) => {
                if started.elapsed() > deadline {
                    break;
                }
                // Keep waiting: a silent install (large download) is normal.
            }
        }
    }

    let exit_code = match docker::inspect(&state.docker, &install_name).await {
        Ok(info) => info.state.and_then(|state| state.exit_code).unwrap_or(-1),
        Err(_) => -1,
    };

    let _ = state
        .docker
        .remove_container(
            &install_name,
            Some(RemoveContainerOptions {
                v: true,
                force: true,
                link: false,
            }),
        )
        .await;

    let tail = read_tail(&log_path, 64 * 1024);
    if exit_code != 0 {
        let error = format!("installation exited with code {exit_code}");
        entry.console.push(format!("[blooming] {error}"));
        entry.console.push_status("offline");
        entry.set_install_status("failed");
        state.panel.install(uuid, "failed", &tail, Some(&error));
        return Ok(());
    }

    // Apply egg config edits and prepare the runtime container.
    let apply_config = config.clone();
    let apply_dir = volume.clone();
    if let Ok(lines) =
        tokio::task::spawn_blocking(move || egg::apply_config_files(&apply_config, &apply_dir))
            .await
    {
        for line in lines {
            entry.console.push(format!("[blooming] {line}"));
        }
    }
    state.panel.install(
        uuid,
        "installing",
        &format!("{tail}\n[blooming] preparing runtime container\n"),
        None,
    );
    if let Err(err) = docker::ensure_container(&state.docker, &volume, &config).await {
        let message = format!("installation finished but container creation failed: {err}");
        entry.console.push(format!("[blooming] {message}"));
        entry.set_install_status("failed");
        state.panel.install(uuid, "failed", &tail, Some(&message));
        return Ok(());
    }

    entry
        .console
        .push("[blooming] installation complete".into());
    entry.console.push_status("offline");
    entry.set_install_status("success");
    state.panel.install(uuid, "success", &tail, None);
    Ok(())
}

fn normalize_script(script: &str) -> String {
    script.replace("\r\n", "\n").replace('\r', "\n")
}

fn read_tail(path: &Path, max: usize) -> String {
    let Ok(bytes) = std::fs::read(path) else {
        return String::new();
    };
    let start = bytes.len().saturating_sub(max);
    String::from_utf8_lossy(&bytes[start..]).to_string()
}

#[cfg(test)]
mod tests {
    use super::normalize_script;

    #[test]
    fn install_scripts_are_normalized_to_lf() {
        assert_eq!(
            normalize_script("#!/bin/bash\r\necho hi\r\n"),
            "#!/bin/bash\necho hi\n"
        );
        assert_eq!(normalize_script("a\rb"), "a\nb");
    }
}

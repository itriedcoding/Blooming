use std::collections::HashMap;

use anyhow::{Context, Result};
use bollard::container::{
    Config, CreateContainerOptions, InspectContainerOptions, ListContainersOptions,
    RemoveContainerOptions,
};
use bollard::image::CreateImageOptions;
use bollard::models::{
    ContainerInspectResponse, HostConfig, HostConfigLogConfig, PortBinding, RestartPolicy,
    RestartPolicyNameEnum,
};
use bollard::Docker;
use futures_util::StreamExt;
use sha2::{Digest, Sha256};

use crate::state::{ServerConfig, MIB};

pub const MANAGED_LABEL: &str = "blooming.managed";
pub const SERVER_LABEL: &str = "blooming.server";
pub const SPEC_LABEL: &str = "blooming.spec";

pub fn connect(socket: &str) -> Result<Docker> {
    Docker::connect_with_unix(socket, 120, bollard::API_DEFAULT_VERSION)
        .with_context(|| format!("unable to connect to the Docker socket at {socket}"))
}

/// Stable hash of every input that requires recreating the container.
pub fn spec_hash(config: &ServerConfig) -> String {
    let mut hasher = Sha256::new();
    hasher.update(config.image.as_bytes());
    hasher.update(b"\0");
    hasher.update(config.startup.as_bytes());
    hasher.update(b"\0");
    hasher.update(config.container_env().join("\0").as_bytes());
    hasher.update(b"\0");
    hasher.update(format!("{:?}", config.limits).as_bytes());
    hasher.update(b"\0");
    hasher.update(format!("{:?}", config.allocations).as_bytes());
    hasher.update(b"\0");
    hasher.update(if config.suspended { b"1" } else { b"0" });
    hex::encode(hasher.finalize())
}

pub async fn inspect(docker: &Docker, name: &str) -> Result<ContainerInspectResponse> {
    docker
        .inspect_container(name, None::<InspectContainerOptions>)
        .await
        .map_err(anyhow::Error::from)
}

/// Pull an image when it is not present locally. Docker's create-container API
/// does not pull images implicitly, so an egg image that has never been used
/// on this node would otherwise fail before the install script could start.
pub async fn ensure_image(docker: &Docker, image: &str) -> Result<()> {
    if docker.inspect_image(image).await.is_ok() {
        return Ok(());
    }

    let options = CreateImageOptions {
        from_image: image,
        ..Default::default()
    };
    let mut stream = docker.create_image(Some(options), None, None);
    while let Some(item) = stream.next().await {
        item.with_context(|| format!("unable to pull image {image}"))?;
    }
    Ok(())
}

pub async fn is_running(docker: &Docker, name: &str) -> bool {
    match inspect(docker, name).await {
        Ok(info) => info.state.and_then(|state| state.running).unwrap_or(false),
        Err(_) => false,
    }
}

pub async fn remove(docker: &Docker, name: &str) -> Result<()> {
    docker
        .remove_container(
            name,
            Some(RemoveContainerOptions {
                v: false,
                force: true,
                link: false,
            }),
        )
        .await?;
    Ok(())
}

fn host_config(config: &ServerConfig) -> HostConfig {
    let limits = &config.limits;
    let memory = if limits.memory_mb > 0 {
        Some(limits.memory_mb * MIB)
    } else {
        None
    };
    let memory_swap = if limits.memory_mb > 0 && limits.swap_mb >= 0 {
        Some((limits.memory_mb + limits.swap_mb) * MIB)
    } else if limits.swap_mb < 0 {
        Some(-1)
    } else {
        None
    };

    let mut bindings: HashMap<String, Option<Vec<PortBinding>>> = HashMap::new();
    for allocation in &config.allocations {
        for protocol in ["tcp", "udp"] {
            let key = format!("{}/{}", allocation.port, protocol);
            bindings.insert(
                key,
                Some(vec![PortBinding {
                    host_ip: Some(allocation.ip.clone()),
                    host_port: Some(allocation.port.to_string()),
                }]),
            );
        }
    }

    HostConfig {
        memory,
        memory_swap,
        nano_cpus: if limits.cpu_percent > 0 {
            Some(limits.cpu_percent * 10_000_000)
        } else {
            None
        },
        blkio_weight: Some(limits.io_weight.clamp(10, 1000) as u16),
        cpuset_cpus: limits
            .cpu_pinning
            .clone()
            .filter(|value| !value.trim().is_empty()),
        pids_limit: if limits.pids_limit > 0 {
            Some(limits.pids_limit)
        } else {
            None
        },
        oom_kill_disable: Some(limits.oom_disabled),
        privileged: Some(false),
        readonly_rootfs: Some(false),
        security_opt: Some(vec!["no-new-privileges".into()]),
        cap_drop: Some(vec!["ALL".into()]),
        port_bindings: Some(bindings),
        restart_policy: Some(RestartPolicy {
            name: Some(if config.suspended {
                RestartPolicyNameEnum::NO
            } else {
                RestartPolicyNameEnum::UNLESS_STOPPED
            }),
            maximum_retry_count: None,
        }),
        network_mode: Some("bridge".into()),
        log_config: Some(HostConfigLogConfig {
            typ: Some("json-file".into()),
            config: Some(HashMap::from([
                ("max-size".to_string(), "10m".to_string()),
                ("max-file".to_string(), "3".to_string()),
            ])),
        }),
        ..Default::default()
    }
}

fn build_config(config: &ServerConfig) -> Config<String> {
    let mut exposed_ports = HashMap::new();
    for allocation in &config.allocations {
        for protocol in ["tcp", "udp"] {
            exposed_ports.insert(format!("{}/{}", allocation.port, protocol), HashMap::new());
        }
    }

    let mut labels = HashMap::new();
    labels.insert(MANAGED_LABEL.to_string(), "true".to_string());
    labels.insert(SERVER_LABEL.to_string(), config.uuid.clone());
    labels.insert(SPEC_LABEL.to_string(), spec_hash(config));

    Config {
        hostname: Some(config.uuid_short.clone()),
        image: Some(config.image.clone()),
        cmd: Some(vec![
            "/bin/sh".to_string(),
            "-c".to_string(),
            config.startup.clone(),
        ]),
        env: Some(config.container_env()),
        working_dir: Some("/home/container".into()),
        open_stdin: Some(true),
        stdin_once: Some(false),
        tty: Some(false),
        attach_stdout: Some(false),
        attach_stderr: Some(false),
        attach_stdin: Some(false),
        labels: Some(labels),
        exposed_ports: Some(exposed_ports),
        host_config: Some(host_config(config)),
        ..Default::default()
    }
}

/// Create the runtime container, recreating it when the desired spec changed.
/// Containers are never started here; the panel controls power state.
pub async fn ensure_container(
    docker: &Docker,
    volume: &std::path::Path,
    config: &ServerConfig,
) -> Result<bool> {
    std::fs::create_dir_all(volume)?;
    crate::files::set_private_dir(volume);
    let name = config.container_name();
    let desired = spec_hash(config);

    if let Ok(info) = inspect(docker, &name).await {
        let current = info
            .config
            .as_ref()
            .and_then(|c| c.labels.clone())
            .and_then(|labels| labels.get(SPEC_LABEL).cloned());
        if current.as_deref() == Some(desired.as_str()) {
            return Ok(false);
        }
        // Pull before removing the old container so a failed pull cannot leave
        // the server without a usable container.
        ensure_image(docker, &config.image).await?;
        let was_running = info.state.as_ref().and_then(|s| s.running).unwrap_or(false);
        remove(docker, &name).await?;
        create(docker, volume, config).await?;
        if was_running && !config.suspended {
            docker
                .start_container(
                    &name,
                    None::<bollard::container::StartContainerOptions<String>>,
                )
                .await?;
        }
        return Ok(true);
    }

    ensure_image(docker, &config.image).await?;
    create(docker, volume, config).await?;
    Ok(true)
}

async fn create(docker: &Docker, volume: &std::path::Path, config: &ServerConfig) -> Result<()> {
    let name = config.container_name();
    let mut built = build_config(config);
    if let Some(host_config) = built.host_config.as_mut() {
        host_config.binds = Some(vec![format!("{}:/home/container:rw", volume.display())]);
    }
    docker
        .create_container(
            Some(CreateContainerOptions {
                name: name.clone(),
                platform: None,
            }),
            built,
        )
        .await
        .with_context(|| format!("unable to create container {name}"))?;
    Ok(())
}

pub async fn list_managed(docker: &Docker) -> Result<Vec<String>> {
    let mut filters = HashMap::new();
    filters.insert("label".to_string(), vec![format!("{MANAGED_LABEL}=true")]);
    let containers = docker
        .list_containers(Some(ListContainersOptions::<String> {
            all: true,
            limit: None,
            size: false,
            filters,
        }))
        .await?;
    Ok(containers.into_iter().filter_map(|c| c.id).collect())
}

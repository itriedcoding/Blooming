use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use axum_server::tls_rustls::RustlsConfig;
use tracing_subscriber::EnvFilter;

use blooming_daemon::config::Config;
use blooming_daemon::panel::PanelReporter;
use blooming_daemon::state::{AppState, ServerStore};
use blooming_daemon::{docker, routes, sftp};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    #[allow(deprecated)]
    // ring is the deliberate crypto backend; rustls flags it for lacking post-quantum support.
    let _ = rustls::crypto::ring::default_provider().install_default();

    if std::env::args().any(|arg| arg == "--version" || arg == "-V") {
        println!("blooming-daemon {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("blooming_daemon=info,tower_http=warn")),
        )
        .with_target(false)
        .init();

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        "starting blooming daemon"
    );

    let config = Arc::new(Config::load().context("unable to load /etc/blooming/config.toml")?);
    config.ensure_directories()?;
    ensure_tls(&config)?;

    let docker = Arc::new(docker::connect(&config.docker_socket)?);
    match tokio::time::timeout(Duration::from_secs(5), docker.version()).await {
        Ok(Ok(version)) => tracing::info!(
            docker = version.version.unwrap_or_default(),
            api = version.api_version.unwrap_or_default(),
            "connected to Docker"
        ),
        Ok(Err(err)) => anyhow::bail!("Docker is not reachable: {err}"),
        Err(_) => anyhow::bail!("timed out connecting to Docker"),
    }

    let store = Arc::new(ServerStore::load(config.servers_root()));
    let panel = PanelReporter::new(&config)?;
    let state = AppState {
        config: config.clone(),
        docker: docker.clone(),
        store,
        panel,
        started: std::time::Instant::now(),
    };

    if config.sftp_enabled {
        let sftp_state = state.clone();
        tokio::spawn(async move {
            if let Err(err) = sftp::serve(sftp_state).await {
                tracing::error!(error = %err, "SFTP server stopped");
            }
        });
    } else {
        tracing::info!("SFTP server disabled by configuration");
    }

    let app = routes::router(state);
    let address: SocketAddr = config
        .bind
        .parse()
        .with_context(|| format!("invalid bind address {}", config.bind))?;
    let tls = RustlsConfig::from_pem_file(&config.tls_cert, &config.tls_key)
        .await
        .with_context(|| {
            format!(
                "unable to load TLS certificate {} / key {}",
                config.tls_cert.display(),
                config.tls_key.display()
            )
        })?;

    let handle = axum_server::Handle::new();
    let shutdown_handle = handle.clone();
    tokio::spawn(async move {
        shutdown_signal().await;
        tracing::info!("shutting down daemon");
        shutdown_handle.graceful_shutdown(Some(Duration::from_secs(15)));
    });

    tracing::info!(bind = %config.bind, uuid = %config.uuid, "API listening");
    axum_server::bind_rustls(address, tls)
        .handle(handle)
        .serve(app.into_make_service_with_connect_info::<SocketAddr>())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

/// Generate a self-signed certificate on first boot. Administrators can replace
/// it with a CA-issued certificate at any time; the panel pins the fingerprint.
fn ensure_tls(config: &Config) -> anyhow::Result<()> {
    if config.tls_cert.exists() && config.tls_key.exists() {
        return Ok(());
    }
    if let Some(parent) = config.tls_cert.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let hostname = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|value| value.trim().to_string())
        .unwrap_or_else(|_| "localhost".into());
    let names = vec![
        "localhost".to_string(),
        hostname,
        config.uuid.clone(),
        "127.0.0.1".to_string(),
    ];
    let generated = rcgen::generate_simple_self_signed(names)
        .map_err(|err| anyhow::anyhow!("unable to generate TLS certificate: {err}"))?;
    std::fs::write(&config.tls_cert, generated.cert.pem())?;
    std::fs::write(&config.tls_key, generated.key_pair.serialize_pem())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&config.tls_key, std::fs::Permissions::from_mode(0o600));
    }
    tracing::info!(
        cert = %config.tls_cert.display(),
        "generated self-signed TLS certificate"
    );
    Ok(())
}

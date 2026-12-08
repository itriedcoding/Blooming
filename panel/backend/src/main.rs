use std::sync::Arc;

use anyhow::{Context, Result};
use blooming_panel::cache::Cache;
use blooming_panel::config::Config;
use blooming_panel::helpers;
use blooming_panel::{jobs, nodes, routes, scheduler, seed, state::AppState};
use sqlx::postgres::PgPoolOptions;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();

    let args: Vec<String> = std::env::args().collect();
    let command = args.get(1).map(String::as_str).unwrap_or("serve");

    let config = Arc::new(Config::from_env().context("invalid panel configuration")?);

    match command {
        "serve" => serve(config).await,
        "migrate" => {
            init_tracing();
            let pool = connect(&config).await?;
            run_migrations(&pool).await?;
            println!("migrations applied");
            Ok(())
        }
        "create-admin" => {
            init_tracing();
            let (email, username, password) = match (args.get(2), args.get(3), args.get(4)) {
                (Some(email), Some(username), Some(password)) => (email, username, password),
                _ => {
                    anyhow::bail!(
                        "usage: blooming-panel create-admin <email> <username> <password>"
                    )
                }
            };
            let email =
                helpers::validate_email(email).map_err(|err| anyhow::anyhow!(err.detail))?;
            let username =
                helpers::validate_username(username).map_err(|err| anyhow::anyhow!(err.detail))?;
            let pool = connect(&config).await?;
            run_migrations(&pool).await?;
            seed::create_admin(&pool, &email, &username, password).await?;
            println!("administrator {username} <{email}> is ready");
            Ok(())
        }
        "seed-demo" => {
            init_tracing();
            let pool = connect(&config).await?;
            run_migrations(&pool).await?;
            let cache = Cache::connect(config.redis_url.as_deref()).await;
            let state = AppState::new(pool, config.clone(), cache);
            let fixtures = args
                .get(2)
                .map(std::path::PathBuf::from)
                .or_else(|| {
                    std::env::var("BLOOMING_FIXTURES")
                        .ok()
                        .map(std::path::PathBuf::from)
                })
                .unwrap_or_else(|| std::path::PathBuf::from("tests/fixtures/eggs"));
            seed::demo(&state, &fixtures).await?;
            Ok(())
        }
        "version" | "--version" | "-V" => {
            println!("blooming-panel {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "help" | "--help" | "-h" => {
            print_help();
            Ok(())
        }
        other => {
            print_help();
            anyhow::bail!("unknown command: {other}")
        }
    }
}

fn print_help() {
    println!(
        "Blooming Panel {}\n\nUSAGE:\n    blooming-panel [COMMAND]\n\nCOMMANDS:\n    serve (default)   Run migrations, bootstrap the administrator and serve the API/UI\n    migrate           Apply database migrations and exit\n    create-admin      Create or reset a root administrator: <email> <username> <password>\n    seed-demo         Load demo data from tests/fixtures/eggs (development only)\n    version           Print the version\n",
        env!("CARGO_PKG_VERSION")
    );
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("blooming_panel=info,tower_http=warn"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .compact()
        .init();
}

async fn connect(config: &Config) -> Result<sqlx::PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(20)
        .min_connections(2)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .connect(&config.database_url)
        .await
        .context("unable to connect to PostgreSQL; check DATABASE_URL")?;
    Ok(pool)
}

async fn run_migrations(pool: &sqlx::PgPool) -> Result<()> {
    sqlx::migrate!("./migrations")
        .run(pool)
        .await
        .context("database migrations failed")?;
    Ok(())
}

async fn serve(config: Arc<Config>) -> Result<()> {
    init_tracing();

    let pool = connect(&config).await?;
    run_migrations(&pool).await?;

    let cache = Cache::connect(config.redis_url.as_deref()).await;
    if !cache.redis_connected() {
        tracing::warn!("redis is not available; using in-process caching and rate limits");
    }

    let state = AppState::new(pool, config.clone(), cache);
    seed::bootstrap_admin(&state).await?;

    jobs::spawn(state.clone());
    scheduler::spawn(state.clone());
    nodes::spawn(state.clone());
    routes::insights::spawn(state.clone());

    let app = routes::router(state.clone());
    let listener = tokio::net::TcpListener::bind(config.bind_addr)
        .await
        .with_context(|| format!("unable to bind {}", config.bind_addr))?;
    let local = listener.local_addr()?;

    tracing::info!(
        address = %local,
        panel = %config.app_url,
        frontend = config.frontend_dir.as_ref().map(|dir| dir.display().to_string()).unwrap_or_else(|| "not configured".into()),
        version = env!("CARGO_PKG_VERSION"),
        "blooming panel ready"
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("http server failed")?;
    tracing::info!("blooming panel stopped");
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutdown signal received");
}

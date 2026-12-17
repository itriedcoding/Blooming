pub mod admin;
pub mod admin_servers;
pub mod auth;
pub mod automation;
pub mod backups;
pub mod client;
pub mod console;
pub mod databases;
pub mod eggs;
pub mod files;
pub mod insights;
pub mod nodes;
pub mod remote;
pub mod schedules;
pub mod search;
pub mod security;
pub mod snapshot;
pub mod support;
pub mod system;
pub mod update;

use std::time::Duration;

use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderValue, Method};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

use crate::error::ApiResult;
use crate::helpers;
use crate::state::AppState;

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .merge(auth::routes())
        .merge(client::routes())
        .merge(files::routes())
        .merge(backups::routes())
        .merge(schedules::routes())
        .merge(console::routes())
        .merge(admin::routes())
        .merge(nodes::routes())
        .merge(eggs::routes())
        .merge(admin_servers::routes())
        .merge(databases::routes())
        .merge(insights::routes())
        .merge(automation::routes())
        .merge(support::routes())
        .merge(system::routes())
        .merge(security::routes())
        .merge(search::routes())
        .merge(snapshot::routes())
        .merge(remote::routes())
        .merge(update::routes());

    let mut app = Router::new().nest("/api", api);

    if let Some(dir) = state.cfg.frontend_dir.clone() {
        let index = dir.join("index.html");
        // `fallback` preserves the fallback response status (200), unlike
        // `not_found_service`, which would turn client-side routes into 404s.
        app = app.fallback_service(ServeDir::new(dir).fallback(ServeFile::new(index)));
    } else {
        app = app.route(
            "/",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
                    "Blooming Panel API is running. Build the frontend or set FRONTEND_DIR.\n",
                )
            }),
        );
    }

    app.layer(DefaultBodyLimit::max(16 * 1024 * 1024))
        .layer(TimeoutLayer::with_status_code(
            axum::http::StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(600),
        ))
        .layer(middleware::from_fn_with_state(state.clone(), csrf_guard))
        .layer(middleware::from_fn(security_headers))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn health(State(state): State<AppState>) -> impl IntoResponse {
    let database = sqlx::query_scalar::<_, i32>("select 1")
        .fetch_one(&state.db)
        .await
        .is_ok();
    let status = if database { "ok" } else { "degraded" };
    let code = if database {
        axum::http::StatusCode::OK
    } else {
        axum::http::StatusCode::SERVICE_UNAVAILABLE
    };
    (
        code,
        Json(json!({
            "status": status,
            "version": env!("CARGO_PKG_VERSION"),
            "uptime_seconds": state.started_at.elapsed().as_secs(),
            "database": database,
            "redis": state.cache.redis_connected(),
        })),
    )
}

/// Rejects browser requests whose Origin does not match APP_URL. Non-browser
/// clients do not send Origin and are unaffected; session cookies are
/// SameSite=Strict on top of this.
async fn csrf_guard(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_string();
    if matches!(method, Method::GET | Method::HEAD | Method::OPTIONS)
        || path.starts_with("/api/remote/")
        || path == "/api/auth/login"
    {
        return next.run(request).await;
    }
    if let Err(err) = helpers::enforce_same_origin(&state.cfg, request.headers()) {
        return err.into_response();
    }
    next.run(request).await
}

async fn security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
             img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self' ws: wss:; \
             object-src 'none'; frame-ancestors 'none'; base-uri 'self'",
        ),
    );
    headers.insert(
        "permissions-policy",
        HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
    );
    response
}

pub fn not_found() -> ApiResult<()> {
    Err(crate::error::ApiError::not_found("endpoint not found"))
}

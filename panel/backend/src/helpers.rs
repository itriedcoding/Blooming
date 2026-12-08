use axum::http::{header, HeaderMap};
use reqwest::Url;
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::PgPool;
use uuid::Uuid;

use crate::config::Config;
use crate::error::{ApiError, ApiResult};
use crate::models::User;

pub const PER_PAGE_DEFAULT: i64 = 25;
pub const PER_PAGE_MAX: i64 = 100;

pub fn ok<T: Serialize>(data: T) -> Value {
    json!({ "data": data })
}

pub fn collection<T: Serialize>(data: T, total: i64, page: i64, per_page: i64) -> Value {
    let pages = if per_page > 0 {
        (total + per_page - 1) / per_page
    } else {
        0
    };
    json!({
        "data": data,
        "meta": { "total": total, "page": page, "per_page": per_page, "pages": pages }
    })
}

pub fn page_params(page: Option<i64>, per_page: Option<i64>) -> (i64, i64, i64) {
    let page = page.unwrap_or(1).max(1);
    let per_page = per_page.unwrap_or(PER_PAGE_DEFAULT).clamp(1, PER_PAGE_MAX);
    (page, per_page, (page - 1) * per_page)
}

/// Best-effort client address. Only trusts forwarding headers when the panel
/// is explicitly configured behind a proxy.
pub fn client_ip(headers: &HeaderMap, trust_proxy: bool) -> String {
    if trust_proxy {
        if let Some(value) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            if let Some(first) = value.split(',').next() {
                let trimmed = first.trim();
                if !trimmed.is_empty() {
                    return trimmed.to_string();
                }
            }
        }
        if let Some(value) = headers.get("x-real-ip").and_then(|v| v.to_str().ok()) {
            return value.trim().to_string();
        }
    }
    "unknown".into()
}

pub fn user_agent(headers: &HeaderMap) -> String {
    headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("unknown")
        .chars()
        .take(200)
        .collect()
}

/// Rejects cross-origin state changing requests. Browsers always send Origin
/// for fetch/XHR; requests without an Origin (curl, API clients) are allowed
/// because they cannot be forged by a website.
///
/// The public `APP_URL` is the primary allowlist entry, but deployments can be
/// reached through a preview hostname or a direct bind address. The request's
/// own Host (or a trusted X-Forwarded-Host) is therefore also same-origin:
/// a foreign page cannot make the browser send our Host with its Origin.
pub fn enforce_same_origin(cfg: &Config, headers: &HeaderMap) -> ApiResult<()> {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return Ok(());
    };
    let origin = origin
        .to_str()
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ApiError::forbidden("cross-origin request rejected"))?;
    let origin_url =
        Url::parse(origin).map_err(|_| ApiError::forbidden("cross-origin request rejected"))?;
    if !matches!(origin_url.scheme(), "http" | "https") {
        return Err(ApiError::forbidden("cross-origin request rejected"));
    }
    let origin_host = origin_url
        .host_str()
        .ok_or_else(|| ApiError::forbidden("cross-origin request rejected"))?;
    let origin_port = origin_url.port_or_known_default();

    let mut candidates = vec![cfg.app_url.clone()];
    if let Some(host) = request_host(cfg, headers) {
        candidates.push(format!("{}://{host}", origin_url.scheme()));
    }
    for candidate in candidates {
        let Ok(candidate) = Url::parse(&candidate) else {
            continue;
        };
        if candidate
            .host_str()
            .map(|host| host.eq_ignore_ascii_case(origin_host))
            .unwrap_or(false)
            && candidate.port_or_known_default() == origin_port
        {
            return Ok(());
        }
    }
    Err(ApiError::forbidden("cross-origin request rejected"))
}

fn request_host(cfg: &Config, headers: &HeaderMap) -> Option<String> {
    let forwarded = cfg
        .trust_proxy
        .then(|| headers.get("x-forwarded-host"))
        .flatten()
        .filter(|value| !value.is_empty());
    let value = forwarded.or_else(|| headers.get(header::HOST))?;
    let host = value.to_str().ok()?.split(',').next()?.trim();
    (!host.is_empty()).then(|| host.to_string())
}

pub fn validate_name(name: &str, field: &str, min: usize, max: usize) -> ApiResult<String> {
    let trimmed = name.trim();
    if trimmed.len() < min || trimmed.len() > max {
        return Err(ApiError::validation(format!(
            "{field} must be between {min} and {max} characters"
        )));
    }
    Ok(trimmed.to_string())
}

pub fn validate_email(email: &str) -> ApiResult<String> {
    let trimmed = email.trim().to_lowercase();
    let valid = trimmed.len() <= 254
        && trimmed.matches('@').count() == 1
        && trimmed
            .split('@')
            .next()
            .map(|local| !local.is_empty())
            .unwrap_or(false)
        && trimmed
            .split('@')
            .nth(1)
            .map(|domain| {
                domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.')
            })
            .unwrap_or(false);
    if valid {
        Ok(trimmed)
    } else {
        Err(ApiError::validation("a valid email address is required"))
    }
}

pub fn validate_username(username: &str) -> ApiResult<String> {
    let trimmed = username.trim().to_string();
    let valid = (3..=32).contains(&trimmed.len())
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if !valid {
        return Err(ApiError::validation(
            "username must be 3-32 characters of letters, numbers, dot, dash or underscore",
        ));
    }
    Ok(trimmed)
}

pub fn validate_env_name(name: &str) -> ApiResult<()> {
    if name.is_empty()
        || name.len() > 64
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(ApiError::validation(format!(
            "invalid environment variable name: {name}"
        )));
    }
    Ok(())
}

pub fn validate_limits(
    memory_mb: i32,
    disk_mb: i32,
    cpu_percent: i32,
    swap_mb: i32,
) -> ApiResult<()> {
    if !(64..=1_048_576).contains(&memory_mb) {
        return Err(ApiError::validation(
            "memory must be between 64 and 1048576 MB",
        ));
    }
    if !(-1..=1_048_576).contains(&swap_mb) {
        return Err(ApiError::validation(
            "swap must be -1 (unlimited) or between 0 and 1048576 MB",
        ));
    }
    if !(256..=8_388_608).contains(&disk_mb) {
        return Err(ApiError::validation(
            "disk must be between 256 and 8388608 MB",
        ));
    }
    if !(0..=6400).contains(&cpu_percent) {
        return Err(ApiError::validation(
            "cpu must be 0 (unlimited) or between 1 and 6400 percent",
        ));
    }
    Ok(())
}

pub async fn audit(
    db: &PgPool,
    actor: Option<&User>,
    event: &str,
    target_type: &str,
    target_id: impl ToString,
    metadata: Value,
    ip: &str,
) {
    let result = sqlx::query(
        "insert into audit_logs (actor_id, actor_name, event, target_type, target_id, metadata, ip)
         values ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(actor.map(|user| user.id))
    .bind(
        actor
            .map(|user| user.username.clone())
            .unwrap_or_else(|| "system".into()),
    )
    .bind(event)
    .bind(target_type)
    .bind(target_id.to_string())
    .bind(metadata)
    .bind(ip)
    .execute(db)
    .await;
    if let Err(err) = result {
        tracing::warn!(error = %err, event, "unable to write audit log");
    }
}

pub async fn activity(
    db: &PgPool,
    server_id: Uuid,
    user_id: Option<Uuid>,
    event: &str,
    metadata: Value,
    ip: &str,
) {
    let result = sqlx::query(
        "insert into server_activities (server_id, user_id, event, metadata, ip)
         values ($1, $2, $3, $4, $5)",
    )
    .bind(server_id)
    .bind(user_id)
    .bind(event)
    .bind(metadata)
    .bind(ip)
    .execute(db)
    .await;
    if let Err(err) = result {
        tracing::warn!(error = %err, event, "unable to write server activity");
    }
}

pub fn parse_uuid(value: &str, field: &str) -> ApiResult<Uuid> {
    Uuid::parse_str(value).map_err(|_| ApiError::validation(format!("{field} is not a valid UUID")))
}

/// Unwraps a `{ "data": ... }` style request payload used by several endpoints
/// where clients send the object directly.
pub fn extract_data(value: Value) -> Value {
    match value {
        Value::Object(mut map) => map.remove("data").unwrap_or(Value::Object(map)),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::enforce_same_origin;
    use crate::config::Config;
    use axum::http::{header, HeaderMap, HeaderValue};
    use std::net::{Ipv4Addr, SocketAddr};
    use std::path::PathBuf;

    fn config() -> Config {
        Config {
            app_url: "https://panel.example.com".into(),
            database_url: "postgres://localhost/blooming".into(),
            redis_url: None,
            app_key: [0; 32],
            bind_addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 3000)),
            frontend_dir: None,
            update_status_path: PathBuf::from("/tmp/status.json"),
            update_request_path: PathBuf::from("/tmp/update.request"),
            session_lifetime_hours: 720,
            trust_proxy: true,
            bootstrap: None,
        }
    }

    fn headers(origin: &str, host: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::ORIGIN, HeaderValue::from_str(origin).unwrap());
        headers.insert(header::HOST, HeaderValue::from_str(host).unwrap());
        headers
    }

    #[test]
    fn accepts_the_configured_public_origin() {
        assert!(enforce_same_origin(
            &config(),
            &headers("https://panel.example.com", "127.0.0.1:3000")
        )
        .is_ok());
    }

    #[test]
    fn accepts_a_preview_or_direct_bind_host() {
        assert!(enforce_same_origin(
            &config(),
            &headers("http://127.0.0.1:3000", "127.0.0.1:3000")
        )
        .is_ok());
    }

    #[test]
    fn accepts_a_trusted_forwarded_host() {
        let mut headers = headers("https://preview.example.test", "127.0.0.1:3000");
        headers.insert(
            "x-forwarded-host",
            HeaderValue::from_static("preview.example.test"),
        );
        assert!(enforce_same_origin(&config(), &headers).is_ok());
    }

    #[test]
    fn rejects_a_foreign_origin() {
        assert!(enforce_same_origin(
            &config(),
            &headers("https://evil.example", "panel.example.com")
        )
        .is_err());
    }

    #[test]
    fn rejects_null_and_empty_origins() {
        assert!(enforce_same_origin(&config(), &headers("null", "panel.example.com")).is_err());
        assert!(enforce_same_origin(&config(), &headers("", "panel.example.com")).is_err());
    }
}

use axum::http::{header, HeaderMap};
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
pub fn enforce_same_origin(cfg: &Config, headers: &HeaderMap) -> ApiResult<()> {
    let Some(origin) = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty() && *value != "null")
    else {
        return Ok(());
    };
    let origin_host = origin
        .split("://")
        .nth(1)
        .unwrap_or(origin)
        .split('/')
        .next()
        .unwrap_or_default();
    if origin_host.eq_ignore_ascii_case(&cfg.app_host()) {
        Ok(())
    } else {
        Err(ApiError::forbidden("cross-origin request rejected"))
    }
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

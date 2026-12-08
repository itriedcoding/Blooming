use axum::extract::{Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha1::Sha1;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::auth::{verify_password, AuthedUser};
use crate::crypto::{constant_time_eq, random_hex, sha256_hex, Encryptor};
use crate::error::{ApiError, ApiResult};
use crate::helpers;
use crate::state::AppState;

const TOTP_STEP: u64 = 30;
const TOTP_DIGITS: u32 = 6;
const RECOVERY_CODE_COUNT: usize = 8;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/client/account/2fa", get(status))
        .route("/client/account/2fa/start", post(start))
        .route("/client/account/2fa/confirm", post(confirm))
        .route("/client/account/2fa/disable", post(disable))
        .route("/client/account/2fa/recovery-codes", post(regenerate))
        .route("/client/account/activity", get(activity))
        .route(
            "/client/notification-preferences",
            get(preferences).put(update_preferences),
        )
}

// ---------------------------------------------------------------------------
// TOTP primitives (RFC 6238, SHA-1, 6 digits, 30 second step)
// ---------------------------------------------------------------------------

const BASE32_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

fn base32_encode(data: &[u8]) -> String {
    let mut out = String::new();
    let mut buffer: u32 = 0;
    let mut bits = 0u32;
    for byte in data {
        buffer = (buffer << 8) | *byte as u32;
        bits += 8;
        while bits >= 5 {
            let index = ((buffer >> (bits - 5)) & 31) as usize;
            out.push(BASE32_ALPHABET[index] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        let index = ((buffer << (5 - bits)) & 31) as usize;
        out.push(BASE32_ALPHABET[index] as char);
    }
    out
}

fn base32_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buffer: u32 = 0;
    let mut bits = 0u32;
    for ch in input.chars() {
        if ch == '=' || ch.is_ascii_whitespace() {
            continue;
        }
        let value = match ch.to_ascii_uppercase() {
            letter @ 'A'..='Z' => letter as u32 - 'A' as u32,
            digit @ '2'..='7' => digit as u32 - '2' as u32 + 26,
            _ => return None,
        };
        buffer = (buffer << 5) | value;
        bits += 5;
        if bits >= 8 {
            out.push(((buffer >> (bits - 8)) & 0xff) as u8);
            bits -= 8;
        }
    }
    Some(out)
}

fn hotp(secret: &[u8], counter: u64) -> String {
    let mut mac = Hmac::<Sha1>::new_from_slice(secret).expect("HMAC accepts keys of any length");
    mac.update(&counter.to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = (digest[19] & 0x0f) as usize;
    let binary = ((digest[offset] as u32 & 0x7f) << 24)
        | ((digest[offset + 1] as u32) << 16)
        | ((digest[offset + 2] as u32) << 8)
        | digest[offset + 3] as u32;
    format!(
        "{:0width$}",
        binary % 10u32.pow(TOTP_DIGITS),
        width = TOTP_DIGITS as usize
    )
}

fn totp_code(secret: &[u8], unix_time: i64) -> String {
    hotp(secret, (unix_time.max(0) as u64) / TOTP_STEP)
}

fn verify_totp(secret: &[u8], code: &str, now: DateTime<Utc>) -> bool {
    if code.len() != TOTP_DIGITS as usize || !code.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let timestamp = now.timestamp();
    (-1i64..=1).any(|offset| {
        let candidate = totp_code(secret, timestamp + offset * TOTP_STEP as i64);
        constant_time_eq(candidate.as_bytes(), code.as_bytes())
    })
}

fn normalize_totp(code: &str) -> String {
    code.chars()
        .filter(|ch| !ch.is_ascii_whitespace() && *ch != '-')
        .collect()
}

fn normalize_recovery(code: &str) -> String {
    code.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_uppercase()
}

fn generate_recovery_codes() -> (Vec<String>, Vec<String>) {
    let mut plain = Vec::with_capacity(RECOVERY_CODE_COUNT);
    let mut hashed = Vec::with_capacity(RECOVERY_CODE_COUNT);
    for _ in 0..RECOVERY_CODE_COUNT {
        let raw = random_hex(4).to_ascii_uppercase();
        let code = format!("{}-{}", &raw[..4], &raw[4..]);
        hashed.push(sha256_hex(code.replace('-', "").as_bytes()));
        plain.push(code);
    }
    (plain, hashed)
}

fn percent_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Stored state
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, FromRow)]
struct TwoFactorRow {
    secret_enc: String,
    enabled: bool,
    recovery_codes: Value,
    confirmed_at: Option<DateTime<Utc>>,
}

async fn load_two_factor(db: &PgPool, user_id: Uuid) -> ApiResult<Option<TwoFactorRow>> {
    Ok(sqlx::query_as::<_, TwoFactorRow>(
        "select secret_enc, enabled, recovery_codes, confirmed_at
         from user_two_factor where user_id = $1",
    )
    .bind(user_id)
    .fetch_optional(db)
    .await?)
}

pub async fn two_factor_enabled(db: &PgPool, user_id: Uuid) -> ApiResult<bool> {
    let enabled: Option<bool> =
        sqlx::query_scalar("select enabled from user_two_factor where user_id = $1")
            .bind(user_id)
            .fetch_optional(db)
            .await?;
    Ok(enabled.unwrap_or(false))
}

fn recovery_codes(row: &TwoFactorRow) -> Vec<String> {
    serde_json::from_value(row.recovery_codes.clone()).unwrap_or_default()
}

fn secret_bytes(encryptor: &Encryptor, row: &TwoFactorRow) -> ApiResult<Vec<u8>> {
    let secret = encryptor.decrypt(&row.secret_enc)?;
    base32_decode(&secret)
        .ok_or_else(|| ApiError::internal("stored two factor secret is corrupted"))
}

/// Verifies a login second factor: either a live TOTP code or a recovery code
/// (which is consumed). Returns `true` when the factor does not apply.
pub async fn verify_login(
    db: &PgPool,
    encryptor: &Encryptor,
    user_id: Uuid,
    code: &str,
) -> ApiResult<bool> {
    let Some(row) = load_two_factor(db, user_id)
        .await?
        .filter(|row| row.enabled)
    else {
        return Ok(true);
    };

    let normalized = normalize_totp(code);
    if normalized.len() == TOTP_DIGITS as usize
        && normalized.chars().all(|ch| ch.is_ascii_digit())
        && verify_totp(&secret_bytes(encryptor, &row)?, &normalized, Utc::now())
    {
        sqlx::query("update user_two_factor set last_used_at = now() where user_id = $1")
            .bind(user_id)
            .execute(db)
            .await?;
        return Ok(true);
    }

    let recovery = normalize_recovery(code);
    if recovery.len() >= 8 {
        let hash = sha256_hex(recovery.as_bytes());
        let mut codes = recovery_codes(&row);
        if let Some(index) = codes
            .iter()
            .position(|stored| constant_time_eq(stored.as_bytes(), hash.as_bytes()))
        {
            codes.remove(index);
            let value = Value::Array(codes.into_iter().map(Value::String).collect());
            sqlx::query(
                "update user_two_factor set recovery_codes = $1, last_used_at = now(),
                        updated_at = now() where user_id = $2",
            )
            .bind(value)
            .bind(user_id)
            .execute(db)
            .await?;
            return Ok(true);
        }
    }

    Ok(false)
}

// ---------------------------------------------------------------------------
// Two factor endpoints
// ---------------------------------------------------------------------------

async fn status(State(state): State<AppState>, auth: AuthedUser) -> ApiResult<Json<Value>> {
    let row = load_two_factor(&state.db, auth.user.id).await?;
    let remaining = row
        .as_ref()
        .filter(|row| row.enabled)
        .map(|row| recovery_codes(row).len())
        .unwrap_or(0);
    Ok(Json(helpers::ok(json!({
        "enabled": row.as_ref().map(|row| row.enabled).unwrap_or(false),
        "confirmed_at": row.as_ref().and_then(|row| row.confirmed_at),
        "recovery_codes_remaining": remaining,
    }))))
}

async fn start(State(state): State<AppState>, auth: AuthedUser) -> ApiResult<Json<Value>> {
    if two_factor_enabled(&state.db, auth.user.id).await? {
        return Err(ApiError::conflict(
            "two factor authentication is already enabled",
        ));
    }

    let raw = hex::decode(random_hex(20))
        .map_err(|_| ApiError::internal("unable to generate a two factor secret"))?;
    let secret = base32_encode(&raw);
    let (codes, hashes) = generate_recovery_codes();
    let encrypted = state.encryptor.encrypt(&secret)?;

    sqlx::query(
        "insert into user_two_factor (user_id, secret_enc, enabled, recovery_codes)
         values ($1, $2, false, $3)
         on conflict (user_id) do update set secret_enc = excluded.secret_enc,
             enabled = false, recovery_codes = excluded.recovery_codes,
             confirmed_at = null, updated_at = now()",
    )
    .bind(auth.user.id)
    .bind(encrypted)
    .bind(Value::Array(
        hashes.into_iter().map(Value::String).collect(),
    ))
    .execute(&state.db)
    .await?;

    let label = percent_encode(&format!("Blooming:{}", auth.user.username));
    let otpauth_uri = format!(
        "otpauth://totp/{label}?secret={secret}&issuer=Blooming&algorithm=SHA1&digits=6&period=30"
    );

    Ok(Json(helpers::ok(json!({
        "secret": secret,
        "otpauth_uri": otpauth_uri,
        "recovery_codes": codes,
    }))))
}

#[derive(Deserialize)]
pub struct CodeRequest {
    #[serde(default)]
    pub code: String,
}

async fn confirm(
    State(state): State<AppState>,
    auth: AuthedUser,
    Json(request): Json<CodeRequest>,
) -> ApiResult<Json<Value>> {
    let row = load_two_factor(&state.db, auth.user.id)
        .await?
        .ok_or_else(|| ApiError::conflict("start two factor setup before confirming it"))?;
    if row.enabled {
        return Err(ApiError::conflict(
            "two factor authentication is already enabled",
        ));
    }
    let code = normalize_totp(&request.code);
    if !verify_totp(&secret_bytes(&state.encryptor, &row)?, &code, Utc::now()) {
        return Err(ApiError::validation(
            "the code is not valid; check your authenticator",
        ));
    }

    sqlx::query(
        "update user_two_factor set enabled = true, confirmed_at = now(),
                last_used_at = now(), updated_at = now() where user_id = $1",
    )
    .bind(auth.user.id)
    .execute(&state.db)
    .await?;

    helpers::audit(
        &state.db,
        Some(&auth.user),
        "account.2fa_enabled",
        "user",
        auth.user.id,
        json!({}),
        "unknown",
    )
    .await;

    Ok(Json(helpers::ok(json!({ "enabled": true }))))
}

#[derive(Deserialize)]
pub struct DisableRequest {
    #[serde(default)]
    pub password: String,
}

async fn disable(
    State(state): State<AppState>,
    auth: AuthedUser,
    Json(request): Json<DisableRequest>,
) -> ApiResult<Json<Value>> {
    if !verify_password(auth.user.password_hash.clone(), request.password).await {
        return Err(ApiError::forbidden("current password is incorrect"));
    }
    let result = sqlx::query("delete from user_two_factor where user_id = $1")
        .bind(auth.user.id)
        .execute(&state.db)
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::conflict(
            "two factor authentication is not enabled",
        ));
    }

    helpers::audit(
        &state.db,
        Some(&auth.user),
        "account.2fa_disabled",
        "user",
        auth.user.id,
        json!({}),
        "unknown",
    )
    .await;

    Ok(Json(helpers::ok(json!({ "enabled": false }))))
}

#[derive(Deserialize)]
pub struct RegenerateRequest {
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
}

async fn regenerate(
    State(state): State<AppState>,
    auth: AuthedUser,
    Json(request): Json<RegenerateRequest>,
) -> ApiResult<Json<Value>> {
    let enabled = load_two_factor(&state.db, auth.user.id)
        .await?
        .filter(|row| row.enabled)
        .is_some();
    if !enabled {
        return Err(ApiError::conflict(
            "two factor authentication is not enabled",
        ));
    }

    let authorized = if let Some(code) = request.code.as_deref() {
        verify_login(&state.db, &state.encryptor, auth.user.id, code).await?
    } else if let Some(password) = request.password {
        verify_password(auth.user.password_hash.clone(), password).await
    } else {
        false
    };
    if !authorized {
        return Err(ApiError::forbidden(
            "provide a valid two factor code or your password",
        ));
    }

    let (codes, hashes) = generate_recovery_codes();
    sqlx::query(
        "update user_two_factor set recovery_codes = $1, updated_at = now() where user_id = $2",
    )
    .bind(Value::Array(
        hashes.into_iter().map(Value::String).collect(),
    ))
    .bind(auth.user.id)
    .execute(&state.db)
    .await?;

    Ok(Json(helpers::ok(json!({ "recovery_codes": codes }))))
}

// ---------------------------------------------------------------------------
// Personal activity and notification preferences
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct ActivityQuery {
    page: Option<i64>,
    per_page: Option<i64>,
    kind: Option<String>,
}

#[derive(Debug, FromRow, serde::Serialize)]
struct ActivityRow {
    kind: String,
    event: String,
    detail: String,
    ip: String,
    created_at: DateTime<Utc>,
    server_name: Option<String>,
}

async fn activity(
    State(state): State<AppState>,
    auth: AuthedUser,
    Query(query): Query<ActivityQuery>,
) -> ApiResult<Json<Value>> {
    let (page, per_page, offset) = helpers::page_params(query.page, query.per_page);
    let kind = match query.kind.as_deref() {
        Some("account") | Some("server") => query.kind.clone(),
        Some("") | None => None,
        Some(_) => return Err(ApiError::validation("kind must be account or server")),
    };

    let total: i64 = sqlx::query_scalar(
        "select count(*) from (
            select 'account'::text as kind, created_at from audit_logs where actor_id = $1
            union all
            select 'server'::text as kind, created_at from server_activities where user_id = $1
         ) feed where ($2::text is null or kind = $2)",
    )
    .bind(auth.user.id)
    .bind(&kind)
    .fetch_one(&state.db)
    .await?;

    let rows = sqlx::query_as::<_, ActivityRow>(
        "select * from (
            select 'account'::text as kind, event, target_type as detail, ip, created_at,
                   null::text as server_name
            from audit_logs where actor_id = $1
            union all
            select 'server'::text as kind, sa.event, coalesce(s.name, '') as detail, sa.ip,
                   sa.created_at, s.name as server_name
            from server_activities sa join servers s on s.id = sa.server_id
            where sa.user_id = $1
         ) feed
         where ($2::text is null or kind = $2)
         order by created_at desc
         limit $3 offset $4",
    )
    .bind(auth.user.id)
    .bind(&kind)
    .bind(per_page)
    .bind(offset)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(helpers::collection(rows, total, page, per_page)))
}

const PREFERENCE_KEYS: [&str; 6] = [
    "ticket_reply",
    "alert",
    "announcement",
    "backup",
    "install",
    "login",
];

fn default_preferences() -> Map<String, Value> {
    PREFERENCE_KEYS
        .iter()
        .map(|key| (key.to_string(), Value::Bool(true)))
        .collect()
}

async fn preferences(State(state): State<AppState>, auth: AuthedUser) -> ApiResult<Json<Value>> {
    let stored: Option<Value> =
        sqlx::query_scalar("select events from notification_preferences where user_id = $1")
            .bind(auth.user.id)
            .fetch_optional(&state.db)
            .await?;

    let mut merged = default_preferences();
    if let Some(Value::Object(map)) = stored {
        for (key, value) in map {
            if PREFERENCE_KEYS.contains(&key.as_str()) {
                merged.insert(key, value);
            }
        }
    }
    Ok(Json(helpers::ok(Value::Object(merged))))
}

async fn update_preferences(
    State(state): State<AppState>,
    auth: AuthedUser,
    Json(request): Json<Map<String, Value>>,
) -> ApiResult<Json<Value>> {
    if request.is_empty() {
        return Err(ApiError::validation("at least one preference is required"));
    }
    for (key, value) in &request {
        if !PREFERENCE_KEYS.contains(&key.as_str()) {
            return Err(ApiError::validation(format!(
                "unknown notification preference: {key}"
            )));
        }
        if !value.is_boolean() {
            return Err(ApiError::validation(format!(
                "notification preference {key} must be a boolean"
            )));
        }
    }

    let mut merged = default_preferences();
    let stored: Option<Value> =
        sqlx::query_scalar("select events from notification_preferences where user_id = $1")
            .bind(auth.user.id)
            .fetch_optional(&state.db)
            .await?;
    if let Some(Value::Object(existing)) = stored {
        for (key, value) in existing {
            if PREFERENCE_KEYS.contains(&key.as_str()) {
                merged.insert(key, value);
            }
        }
    }
    for (key, value) in &request {
        merged.insert(key.clone(), value.clone());
    }

    sqlx::query(
        "insert into notification_preferences (user_id, events) values ($1, $2)
         on conflict (user_id) do update set events = excluded.events, updated_at = now()",
    )
    .bind(auth.user.id)
    .bind(Value::Object(merged.clone()))
    .execute(&state.db)
    .await?;

    Ok(Json(helpers::ok(Value::Object(merged))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn base32_matches_rfc4648() {
        assert_eq!(
            base32_encode(b"12345678901234567890"),
            "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"
        );
        assert_eq!(
            base32_decode("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ").unwrap(),
            b"12345678901234567890".to_vec()
        );
    }

    #[test]
    fn totp_matches_rfc6238_vector() {
        // RFC 6238 appendix B, SHA-1, T = 59 seconds.
        assert_eq!(totp_code(b"12345678901234567890", 59), "287082");
        assert_eq!(hotp(b"12345678901234567890", 1), "287082");
    }

    #[test]
    fn totp_accepts_adjacent_steps() {
        let secret = b"12345678901234567890";
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let with_drift = totp_code(secret, now.timestamp() - TOTP_STEP as i64);
        assert!(verify_totp(secret, &with_drift, now));
        assert!(!verify_totp(secret, "12345", now));
        assert!(!verify_totp(secret, "abcdef", now));
    }

    #[test]
    fn recovery_codes_are_normalised_hashes() {
        let (plain, hashed) = generate_recovery_codes();
        assert_eq!(plain.len(), RECOVERY_CODE_COUNT);
        assert_eq!(hashed.len(), RECOVERY_CODE_COUNT);
        assert_eq!(hashed[0], sha256_hex(plain[0].replace('-', "").as_bytes()));
    }

    #[test]
    fn percent_encoding_is_safe_for_labels() {
        assert_eq!(percent_encode("Blooming:admin"), "Blooming%3Aadmin");
    }
}

use std::sync::OnceLock;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use axum_extra::extract::cookie::CookieJar;
use chrono::Utc;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::auth::{
    clear_session_cookie, create_session, hash_password, session_cookie, verify_password,
    AuthedUser, SESSION_COOKIE,
};
use crate::crypto::sha256_hex;
use crate::error::{ApiError, ApiResult};
use crate::helpers;
use crate::models::{Session, User};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/auth/login", post(login))
        .route("/auth/register", post(register))
        .route("/auth/site", get(site))
        .route("/auth/logout", post(logout))
        .route("/auth/me", get(me))
        .route("/auth/password", post(change_password))
        .route("/auth/sessions", get(list_sessions))
        .route("/auth/sessions/{id}", delete(delete_session))
}

#[derive(Deserialize)]
pub struct LoginRequest {
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub user: Option<String>,
    pub password: String,
    /// Second factor supplied when the account has TOTP enabled.
    #[serde(default)]
    pub totp: Option<String>,
}

fn dummy_hash() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| {
        crate::crypto::hash_password_blocking("blooming-timing-equaliser")
            .unwrap_or_else(|_| "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHQ$Zm9vYmFy".into())
    })
}

async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    jar: CookieJar,
    Json(request): Json<LoginRequest>,
) -> ApiResult<(CookieJar, Json<serde_json::Value>)> {
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    state
        .limiter
        .check("login", &ip, 8, Duration::from_secs(60))
        .await?;

    let identifier = request
        .username
        .or(request.email)
        .or(request.user)
        .unwrap_or_default()
        .trim()
        .to_string();
    if identifier.is_empty() || request.password.is_empty() {
        return Err(ApiError::validation("username and password are required"));
    }
    if request.password.len() > 512 {
        return Err(ApiError::unauthorized("invalid credentials"));
    }

    let user = sqlx::query_as::<_, User>(
        "select id, uuid, username, email, name_first, name_last, password_hash,
                is_admin, root_admin, suspended, server_limit, memory_limit_mb,
                disk_limit_mb, cpu_limit, created_at, updated_at
         from users
         where lower(email) = lower($1) or username = $1
         limit 1",
    )
    .bind(&identifier)
    .fetch_optional(&state.db)
    .await?;

    let (user, password_valid) = match user {
        Some(user) => {
            let valid = verify_password(user.password_hash.clone(), request.password.clone()).await;
            (Some(user), valid)
        }
        None => {
            // Equalise timing so account enumeration is harder.
            let _ = verify_password(dummy_hash().to_string(), request.password.clone()).await;
            (None, false)
        }
    };

    let Some(user) = user.filter(|_| password_valid) else {
        helpers::audit(
            &state.db,
            None,
            "auth.login_failed",
            "user",
            &identifier,
            json!({}),
            &ip,
        )
        .await;
        return Err(ApiError::unauthorized("invalid credentials"));
    };

    if user.suspended {
        return Err(ApiError::forbidden("this account is suspended"));
    }

    if crate::routes::security::two_factor_enabled(&state.db, user.id).await? {
        let code = request
            .totp
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        if code.is_empty() {
            return Err(ApiError::new(
                StatusCode::UNAUTHORIZED,
                "TwoFactorRequired",
                "two factor code required",
            ));
        }
        if !crate::routes::security::verify_login(&state.db, &state.encryptor, user.id, &code)
            .await?
        {
            helpers::audit(
                &state.db,
                Some(&user),
                "auth.two_factor_failed",
                "user",
                user.id,
                json!({}),
                &ip,
            )
            .await;
            return Err(ApiError::new(
                StatusCode::UNAUTHORIZED,
                "TwoFactorInvalid",
                "invalid two factor code",
            ));
        }
    }

    let (token, session) = create_session(
        &state.db,
        user.id,
        &ip,
        &helpers::user_agent(&headers),
        state.cfg.session_lifetime_hours,
    )
    .await?;

    helpers::audit(
        &state.db,
        Some(&user),
        "auth.login",
        "user",
        user.id,
        json!({ "session": session.id }),
        &ip,
    )
    .await;

    let cookie = session_cookie(&state.cfg, token, state.cfg.session_lifetime_hours);
    Ok((
        jar.add(cookie),
        Json(json!({
            "data": {
                "user": user,
                "permissions": {
                    "admin": user.is_admin || user.root_admin,
                    "root_admin": user.root_admin,
                }
            }
        })),
    ))
}

async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
    jar: CookieJar,
) -> ApiResult<(CookieJar, Json<serde_json::Value>)> {
    if let Some(cookie) = jar.get(SESSION_COOKIE) {
        let hash = sha256_hex(cookie.value().as_bytes());
        sqlx::query("delete from sessions where token_hash = $1")
            .bind(hash)
            .execute(&state.db)
            .await?;
    }
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(&state.db, None, "auth.logout", "user", "", json!({}), &ip).await;
    Ok((
        jar.remove(clear_session_cookie()),
        Json(json!({ "data": true })),
    ))
}

async fn me(State(state): State<AppState>, auth: AuthedUser) -> ApiResult<Json<serde_json::Value>> {
    let server_count: i64 = sqlx::query_scalar(
        "select count(*) from servers s
         where s.owner_id = $1 or $2
            or exists (select 1 from server_subusers su where su.server_id = s.id and su.user_id = $1)",
    )
    .bind(auth.user.id)
    .bind(auth.user.is_admin || auth.user.root_admin)
    .fetch_one(&state.db)
    .await?;
    let maintenance = setting_bool(&state, "maintenance_mode").await;
    let panel_name = setting_string(&state, "panel_name")
        .await
        .unwrap_or_else(|| "Blooming".into());

    Ok(Json(json!({
        "data": {
            "user": auth.user,
            "permissions": {
                "admin": auth.user.is_admin || auth.user.root_admin,
                "root_admin": auth.user.root_admin,
            },
            "servers": server_count,
            "two_factor": crate::routes::security::two_factor_enabled(&state.db, auth.user.id)
                .await
                .unwrap_or(false),
            "panel": {
                "name": panel_name,
                "maintenance": maintenance,
                "version": env!("CARGO_PKG_VERSION"),
            }
        }
    })))
}

#[derive(Deserialize)]
pub struct PasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

pub async fn change_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    auth: AuthedUser,
    Json(request): Json<PasswordRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    if !verify_password(
        auth.user.password_hash.clone(),
        request.current_password.clone(),
    )
    .await
    {
        return Err(ApiError::forbidden("current password is incorrect"));
    }
    if request.new_password.len() < 8 {
        return Err(ApiError::validation(
            "new password must be at least 8 characters",
        ));
    }
    if request.new_password.len() > 512 {
        return Err(ApiError::validation("new password is too long"));
    }
    let hash = hash_password(&request.new_password).await?;
    sqlx::query("update users set password_hash = $1, updated_at = now() where id = $2")
        .bind(hash)
        .bind(auth.user.id)
        .execute(&state.db)
        .await?;

    if let crate::auth::AuthMethod::Session(session_id) = auth.method {
        sqlx::query("delete from sessions where user_id = $1 and id <> $2")
            .bind(auth.user.id)
            .bind(session_id)
            .execute(&state.db)
            .await?;
    } else {
        sqlx::query("delete from sessions where user_id = $1")
            .bind(auth.user.id)
            .execute(&state.db)
            .await?;
    }

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "auth.password_changed",
        "user",
        auth.user.id,
        json!({}),
        &ip,
    )
    .await;

    Ok(Json(json!({ "data": true })))
}

async fn list_sessions(
    State(state): State<AppState>,
    auth: AuthedUser,
) -> ApiResult<Json<serde_json::Value>> {
    let sessions = sqlx::query_as::<_, Session>(
        "select id, user_id, token_hash, ip, user_agent, created_at, expires_at
         from sessions where user_id = $1 and expires_at > now()
         order by created_at desc",
    )
    .bind(auth.user.id)
    .fetch_all(&state.db)
    .await?;

    let current = match auth.method {
        crate::auth::AuthMethod::Session(id) => Some(id),
        _ => None,
    };
    let data: Vec<_> = sessions
        .into_iter()
        .map(|session| {
            json!({
                "id": session.id,
                "ip": session.ip,
                "user_agent": session.user_agent,
                "created_at": session.created_at,
                "expires_at": session.expires_at,
                "current": current == Some(session.id),
            })
        })
        .collect();
    Ok(Json(helpers::ok(data)))
}

async fn delete_session(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let session_id = Uuid::parse_str(&id).map_err(|_| ApiError::not_found("session not found"))?;
    let result = sqlx::query("delete from sessions where id = $1 and user_id = $2")
        .bind(session_id)
        .bind(auth.user.id)
        .execute(&state.db)
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found("session not found"));
    }
    Ok(Json(json!({ "data": true })))
}

pub async fn setting_string(state: &AppState, key: &str) -> Option<String> {
    sqlx::query_scalar::<_, serde_json::Value>("select value from settings where key = $1")
        .bind(key)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten()
        .and_then(|value| value.as_str().map(str::to_string))
}

pub async fn setting_bool(state: &AppState, key: &str) -> bool {
    sqlx::query_scalar::<_, serde_json::Value>("select value from settings where key = $1")
        .bind(key)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten()
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
}

pub async fn settings_map(state: &AppState) -> serde_json::Value {
    let rows = sqlx::query_as::<_, (String, serde_json::Value)>(
        "select key, value from settings order by key",
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();
    let mut map = serde_json::Map::new();
    for (key, value) in rows {
        map.insert(key, value);
    }
    serde_json::Value::Object(map)
}

/// Used by the scheduler and console proxy to avoid serving suspended or
/// maintenance-blocked servers.
pub async fn ensure_server_usable(
    state: &AppState,
    user: &User,
    server: &crate::models::Server,
) -> ApiResult<()> {
    if server.suspended {
        return Err(ApiError::conflict("server is suspended"));
    }
    if server.install_status != "success" {
        return Err(ApiError::conflict("server installation has not completed"));
    }
    if !(user.is_admin || user.root_admin) {
        let maintenance = setting_bool(state, "maintenance_mode").await;
        if maintenance {
            return Err(ApiError::unavailable(
                "the panel is in maintenance mode; server controls are disabled",
            ));
        }
    }
    let node_maintenance: Option<bool> =
        sqlx::query_scalar("select maintenance from nodes where id = $1")
            .bind(server.node_id)
            .fetch_optional(&state.db)
            .await?;
    if node_maintenance.unwrap_or(false) {
        return Err(ApiError::conflict("the node is in maintenance mode"));
    }
    let _ = Utc::now();
    Ok(())
}

// ---------------------------------------------------------------------------
// Public registration + site info (1.1.0)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct RegisterRequest {
    pub username: String,
    pub email: String,
    #[serde(default)]
    pub name_first: Option<String>,
    #[serde(default)]
    pub name_last: Option<String>,
    pub password: String,
    #[serde(default)]
    pub invite_code: Option<String>,
}

async fn register(
    State(state): State<AppState>,
    headers: HeaderMap,
    jar: CookieJar,
    Json(request): Json<RegisterRequest>,
) -> ApiResult<(CookieJar, Json<serde_json::Value>)> {
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    state
        .limiter
        .check("register", &ip, 5, Duration::from_secs(3600))
        .await?;

    if setting_bool(&state, "maintenance_mode").await {
        return Err(ApiError::unavailable(
            "the panel is in maintenance mode; registration is unavailable",
        ));
    }

    let username = helpers::validate_username(&request.username)?;
    let email = helpers::validate_email(&request.email)?;
    if request.password.len() < 8 {
        return Err(ApiError::validation(
            "password must be at least 8 characters",
        ));
    }
    if request.password.len() > 512 {
        return Err(ApiError::validation("password is too long"));
    }
    let name_first = request.name_first.clone().unwrap_or_default();
    let name_last = request.name_last.clone().unwrap_or_default();
    if name_first.len() > 100 || name_last.len() > 100 {
        return Err(ApiError::validation(
            "first and last names must be 100 characters or fewer",
        ));
    }

    // An invite code is validated whenever one is supplied, and it also
    // grants access while open registration is disabled.
    let invite_code = request
        .invite_code
        .as_deref()
        .map(str::trim)
        .filter(|code| !code.is_empty());
    let mut invite_id: Option<Uuid> = None;
    if let Some(code) = invite_code {
        let row = sqlx::query_as::<_, (Uuid, Option<i32>, i32, Option<chrono::DateTime<Utc>>)>(
            "select id, max_uses, uses, expires_at from invite_codes where code = $1",
        )
        .bind(code)
        .fetch_optional(&state.db)
        .await?;
        let (id, max_uses, uses, expires_at) =
            row.ok_or_else(|| ApiError::validation("invalid invite code"))?;
        if expires_at.map(|at| at < Utc::now()).unwrap_or(false) {
            return Err(ApiError::validation("this invite code has expired"));
        }
        if max_uses.map(|max| uses >= max).unwrap_or(false) {
            return Err(ApiError::validation(
                "this invite code has been fully used",
            ));
        }
        invite_id = Some(id);
    }

    if invite_id.is_none() && !setting_bool(&state, "allow_registration").await {
        return Err(ApiError::forbidden(
            "registration is currently disabled; an invite code is required",
        ));
    }

    let taken: bool = sqlx::query_scalar(
        "select exists(select 1 from users where username = $1 or lower(email) = lower($2))",
    )
    .bind(&username)
    .bind(&email)
    .fetch_one(&state.db)
    .await?;
    if taken {
        return Err(ApiError::validation(
            "an account with this username or email already exists",
        ));
    }

    let server_limit: i32 =
        sqlx::query_scalar::<_, serde_json::Value>("select value from settings where key = 'default_server_limit'")
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten()
            .and_then(|value| value.as_i64())
            .unwrap_or(5) as i32;

    let password_hash = hash_password(&request.password).await?;
    let mut tx = state.db.begin().await?;
    let user = sqlx::query_as::<_, User>(
        "insert into users (username, email, password_hash, name_first, name_last,
                            is_admin, root_admin, server_limit)
         values ($1, $2, $3, $4, $5, false, false, $6)
         returning id, uuid, username, email, name_first, name_last, password_hash, is_admin,
                   root_admin, suspended, server_limit, memory_limit_mb, disk_limit_mb,
                   cpu_limit, created_at, updated_at",
    )
    .bind(&username)
    .bind(&email)
    .bind(&password_hash)
    .bind(&name_first)
    .bind(&name_last)
    .bind(server_limit)
    .fetch_one(&mut *tx)
    .await?;
    if let Some(id) = invite_id {
        sqlx::query("update invite_codes set uses = uses + 1 where id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;

    let user_agent = helpers::user_agent(&headers);
    let (token, _session) = create_session(
        &state.db,
        user.id,
        &ip,
        &user_agent,
        state.cfg.session_lifetime_hours,
    )
    .await?;
    helpers::audit(
        &state.db,
        Some(&user),
        "auth.registered",
        "user",
        user.id,
        json!({ "via_invite": invite_id.is_some() }),
        &ip,
    )
    .await;

    let cookie = session_cookie(&state.cfg, token, state.cfg.session_lifetime_hours);
    Ok((
        jar.add(cookie),
        Json(json!({
            "data": {
                "user": user,
                "permissions": { "admin": false, "root_admin": false }
            }
        })),
    ))
}

/// Public, unauthenticated panel information used by the login and
/// registration pages: branding, whether registration is open and any
/// announcement the administrators want shown before sign-in.
async fn site(State(state): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    Ok(Json(json!({
        "data": {
            "panel_name": setting_string(&state, "panel_name")
                .await
                .unwrap_or_else(|| "Blooming".into()),
            "allow_registration": setting_bool(&state, "allow_registration").await,
            "maintenance_mode": setting_bool(&state, "maintenance_mode").await,
            "maintenance_message": setting_string(&state, "maintenance_message").await,
            "login_announcement": setting_string(&state, "login_announcement").await,
            "version": env!("CARGO_PKG_VERSION"),
        }
    })))
}

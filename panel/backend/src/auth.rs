use axum::extract::FromRequestParts;
use axum::http::header;
use axum::http::request::Parts;
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use chrono::{Duration, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use crate::config::Config;
use crate::crypto::{
    constant_time_eq, hash_password_blocking, sha256_hex, verify_password_blocking,
};
use crate::error::{ApiError, ApiResult};
use crate::models::{ApiKey, Session, User};
use crate::state::AppState;

pub const SESSION_COOKIE: &str = "blooming_session";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMethod {
    Session(Uuid),
    ApiKey(Uuid),
}

#[derive(Debug, Clone)]
pub struct AuthedUser {
    pub user: User,
    pub method: AuthMethod,
}

impl AuthedUser {
    pub fn require_admin(&self) -> ApiResult<()> {
        if self.user.is_admin || self.user.root_admin {
            Ok(())
        } else {
            Err(ApiError::forbidden("administrator access required"))
        }
    }

    pub fn require_root(&self) -> ApiResult<()> {
        if self.user.root_admin {
            Ok(())
        } else {
            Err(ApiError::forbidden("root administrator access required"))
        }
    }

    pub fn actor_id(&self) -> Option<Uuid> {
        Some(self.user.id)
    }
}

pub async fn hash_password(password: &str) -> ApiResult<String> {
    let password = password.to_string();
    tokio::task::spawn_blocking(move || hash_password_blocking(&password))
        .await
        .map_err(|err| ApiError::internal(format!("password hashing task failed: {err}")))?
}

pub async fn verify_password(hash: String, password: String) -> bool {
    tokio::task::spawn_blocking(move || verify_password_blocking(&hash, &password))
        .await
        .unwrap_or(false)
}

pub async fn create_session(
    db: &PgPool,
    user_id: Uuid,
    ip: &str,
    user_agent: &str,
    lifetime_hours: i64,
) -> ApiResult<(String, Session)> {
    let token = crate::crypto::random_hex(32);
    let expires_at = Utc::now() + Duration::hours(lifetime_hours);
    let session = sqlx::query_as::<_, Session>(
        "insert into sessions (user_id, token_hash, ip, user_agent, expires_at)
         values ($1, $2, $3, $4, $5)
         returning id, user_id, token_hash, ip, user_agent, created_at, expires_at",
    )
    .bind(user_id)
    .bind(sha256_hex(token.as_bytes()))
    .bind(ip)
    .bind(user_agent)
    .bind(expires_at)
    .fetch_one(db)
    .await?;
    Ok((token, session))
}

pub fn session_cookie(cfg: &Config, token: String, lifetime_hours: i64) -> Cookie<'static> {
    Cookie::build((SESSION_COOKIE, token))
        .path("/")
        .http_only(true)
        .secure(cfg.secure_cookies())
        .same_site(SameSite::Strict)
        .max_age(time::Duration::hours(lifetime_hours))
        .build()
}

pub fn clear_session_cookie() -> Cookie<'static> {
    Cookie::build((SESSION_COOKIE, ""))
        .path("/")
        .http_only(true)
        .same_site(SameSite::Strict)
        .max_age(time::Duration::seconds(0))
        .build()
}

fn bearer_token(parts: &Parts) -> Option<String> {
    let header = parts
        .headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())?;
    let token = header
        .strip_prefix("Bearer ")
        .or_else(|| header.strip_prefix("bearer "))?;
    let token = token.trim();
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

async fn user_by_api_key(state: &AppState, token: &str, ip: &str) -> ApiResult<AuthedUser> {
    let (identifier, secret) = token
        .split_once('.')
        .ok_or_else(|| ApiError::unauthorized("malformed API key"))?;
    if identifier.len() < 4 || secret.len() < 16 {
        return Err(ApiError::unauthorized("malformed API key"));
    }

    let cached = state
        .cache
        .get(&format!("blooming:apikey:{identifier}"))
        .await;
    // A cached entry that fails to deserialize (older format, or one written
    // before token_hash was added back below) must fall back to the database,
    // not fail authentication.
    let mut key = cached
        .as_deref()
        .and_then(|json| serde_json::from_str::<ApiKey>(json).ok());
    if key.is_none() {
        let fetched = sqlx::query_as::<_, ApiKey>(
            "select id, user_id, name, key_type, identifier, token_hash, permissions,
                    last_used_at, expires_at, created_at, allowed_ips
             from api_keys where identifier = $1",
        )
        .bind(identifier)
        .fetch_optional(&state.db)
        .await?;
        if let Some(fetched) = &fetched {
            // token_hash is skip_serializing, so add it back explicitly —
            // without it the cached copy can never be deserialized and every
            // request after the first would fail with "invalid API key".
            let mut value = serde_json::to_value(fetched).unwrap_or_default();
            value["token_hash"] = serde_json::Value::String(fetched.token_hash.clone());
            if let Ok(json) = serde_json::to_string(&value) {
                state
                    .cache
                    .set(
                        &format!("blooming:apikey:{identifier}"),
                        json,
                        std::time::Duration::from_secs(30),
                    )
                    .await;
            }
        }
        key = fetched;
    }

    let key = key.ok_or_else(|| ApiError::unauthorized("invalid API key"))?;
    if let Some(expires_at) = key.expires_at {
        if expires_at < Utc::now() {
            return Err(ApiError::unauthorized("API key has expired"));
        }
    }
    if !constant_time_eq(
        sha256_hex(secret.as_bytes()).as_bytes(),
        key.token_hash.as_bytes(),
    ) {
        return Err(ApiError::unauthorized("invalid API key"));
    }
    if !key.allowed_ips.is_empty() && !key.allowed_ips.iter().any(|allowed| allowed == ip) {
        return Err(ApiError::forbidden(
            "this API key is not allowed from your IP address",
        ));
    }

    let user = sqlx::query_as::<_, User>(
        "select id, uuid, username, email, name_first, name_last, password_hash,
                is_admin, root_admin, suspended, server_limit, memory_limit_mb,
                disk_limit_mb, cpu_limit, created_at, updated_at
         from users where id = $1",
    )
    .bind(key.user_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::unauthorized("account no longer exists"))?;

    if user.suspended {
        return Err(ApiError::forbidden("this account is suspended"));
    }

    let db = state.db.clone();
    let key_id = key.id;
    tokio::spawn(async move {
        let _ = sqlx::query("update api_keys set last_used_at = now() where id = $1")
            .bind(key_id)
            .execute(&db)
            .await;
    });

    Ok(AuthedUser {
        user,
        method: AuthMethod::ApiKey(key.id),
    })
}

async fn user_by_session(state: &AppState, token: &str) -> ApiResult<AuthedUser> {
    let hash = sha256_hex(token.as_bytes());
    let session = sqlx::query_as::<_, Session>(
        "select id, user_id, token_hash, ip, user_agent, created_at, expires_at
         from sessions where token_hash = $1 and expires_at > now()",
    )
    .bind(&hash)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::unauthorized("session expired"))?;

    let user = sqlx::query_as::<_, User>(
        "select id, uuid, username, email, name_first, name_last, password_hash,
                is_admin, root_admin, suspended, server_limit, memory_limit_mb,
                disk_limit_mb, cpu_limit, created_at, updated_at
         from users where id = $1",
    )
    .bind(session.user_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::unauthorized("session expired"))?;

    if user.suspended {
        return Err(ApiError::forbidden("this account is suspended"));
    }

    Ok(AuthedUser {
        user,
        method: AuthMethod::Session(session.id),
    })
}

impl FromRequestParts<AppState> for AuthedUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        if let Some(token) = bearer_token(parts) {
            if token.contains('.') {
                let ip = crate::helpers::client_ip(&parts.headers, state.cfg.trust_proxy);
                return user_by_api_key(state, &token, &ip).await;
            }
        }

        let jar = CookieJar::from_headers(&parts.headers);
        if let Some(cookie) = jar.get(SESSION_COOKIE) {
            if !cookie.value().is_empty() {
                return user_by_session(state, cookie.value()).await;
            }
        }

        Err(ApiError::unauthorized("authentication required"))
    }
}

pub async fn authenticate_node(state: &AppState, token: &str) -> ApiResult<crate::models::Node> {
    if token.len() < 20 {
        return Err(ApiError::unauthorized("invalid node token"));
    }
    let hash = sha256_hex(token.as_bytes());
    let node = sqlx::query_as::<_, crate::models::Node>(
        "select id, name, description, location, fqdn, scheme, port, daemon_token_enc,
                daemon_token_hash, fingerprint, verify_tls, memory_mb, disk_mb, cpu_cores,
                maintenance, daemon_version, last_seen_at, created_at, updated_at
         from nodes where daemon_token_hash = $1",
    )
    .bind(&hash)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::unauthorized("invalid node token"))?;

    if !constant_time_eq(node.daemon_token_hash.as_bytes(), hash.as_bytes()) {
        return Err(ApiError::unauthorized("invalid node token"));
    }
    Ok(node)
}

/// Authenticated panel node, extracted from the daemon bearer token.
#[derive(Debug, Clone)]
pub struct NodeAuth(pub crate::models::Node);

impl FromRequestParts<AppState> for NodeAuth {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token =
            bearer_token(parts).ok_or_else(|| ApiError::unauthorized("missing node token"))?;
        Ok(NodeAuth(authenticate_node(state, &token).await?))
    }
}

/// Session used by the login endpoint to decide whether to rotate an existing
/// session instead of creating a second one.
pub async fn findings_for_user(db: &PgPool, user_id: Uuid) -> ApiResult<Vec<Session>> {
    Ok(sqlx::query_as::<_, Session>(
        "select id, user_id, token_hash, ip, user_agent, created_at, expires_at
         from sessions where user_id = $1 order by created_at desc",
    )
    .bind(user_id)
    .fetch_all(db)
    .await?)
}

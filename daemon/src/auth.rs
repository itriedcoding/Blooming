use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use subtle::ConstantTimeEq;

use crate::error::ApiError;
use crate::state::AppState;

/// Validates the `Authorization: Bearer <node token>` header for every API
/// request. The comparison is constant time to avoid leaking the token.
pub struct NodeAuth;

impl FromRequestParts<AppState> for NodeAuth {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let header = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();

        let token = header.strip_prefix("Bearer ").unwrap_or_default().trim();
        if token.is_empty() {
            return Err(ApiError::unauthorized("missing bearer token"));
        }

        if !secure_eq(token.as_bytes(), state.config.token.as_bytes()) {
            tracing::warn!(
                path = %parts.uri.path(),
                "rejected request with invalid node token"
            );
            return Err(ApiError::unauthorized("invalid node token"));
        }

        Ok(NodeAuth)
    }
}

pub fn secure_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.ct_eq(b).into()
}

#[cfg(test)]
mod tests {
    use super::secure_eq;

    #[test]
    fn compares_tokens() {
        assert!(secure_eq(b"blm_abcdef", b"blm_abcdef"));
        assert!(!secure_eq(b"blm_abcdef", b"blm_abcdeg"));
        assert!(!secure_eq(b"short", b"longer"));
    }
}

use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use uuid::Uuid;

use crate::auth::AuthedUser;
use crate::error::{ApiError, ApiResult};
use crate::helpers;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/admin/update", get(status).post(request))
}

async fn status(State(state): State<AppState>, auth: AuthedUser) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    Ok(Json(helpers::ok(read_status(&state).await)))
}

async fn read_status(state: &AppState) -> Value {
    let running = env!("CARGO_PKG_VERSION");
    let supported = state
        .cfg
        .update_status_path
        .parent()
        .map(|parent| parent.is_dir())
        .unwrap_or(false);

    let stored = tokio::fs::read_to_string(&state.cfg.update_status_path)
        .await
        .ok()
        .and_then(|body| serde_json::from_str::<Value>(&body).ok())
        .filter(Value::is_object);

    let mut value = stored.unwrap_or_else(|| {
        json!({
            "state": "idle",
            "current_version": running,
            "latest_version": null,
            "available": false,
            "message": "The automatic updater checks for releases every six hours.",
            "error": "",
            "auto": true
        })
    });

    if let Value::Object(map) = &mut value {
        map.insert("running_version".into(), json!(running));
        map.insert("supported".into(), json!(supported));
        if !map.contains_key("current_version") {
            map.insert("current_version".into(), json!(running));
        }
        if !map.contains_key("auto") {
            map.insert("auto".into(), json!(true));
        }
        if !map.contains_key("available") {
            map.insert("available".into(), json!(false));
        }
    } else {
        value = json!({
            "state": "unknown",
            "running_version": running,
            "current_version": running,
            "available": false,
            "supported": supported,
            "auto": true,
            "message": "The updater status file could not be read.",
            "error": ""
        });
    }
    value
}

#[derive(Deserialize)]
pub struct UpdateRequest {
    pub action: String,
}

async fn request(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<UpdateRequest>,
) -> ApiResult<Json<Value>> {
    auth.require_root()?;
    let action = request.action.trim().to_lowercase();
    if !matches!(action.as_str(), "check" | "install") {
        return Err(ApiError::validation("action must be check or install"));
    }

    let request_path = &state.cfg.update_request_path;
    let parent = request_path
        .parent()
        .filter(|parent| parent.is_dir())
        .ok_or_else(|| {
            ApiError::unavailable("the automatic updater is not installed on this host")
        })?;

    let body = json!({
        "action": action,
        "requested_by": auth.user.username,
        "requested_at": Utc::now().to_rfc3339(),
    });
    let temp = parent.join(format!(".update-{}.tmp", Uuid::new_v4()));
    tokio::fs::write(
        &temp,
        serde_json::to_vec(&body).map_err(|err| {
            ApiError::internal(format!("could not encode the update request: {err}"))
        })?,
    )
    .await
    .map_err(|err| {
        ApiError::unavailable(format!("the update request could not be queued: {err}"))
    })?;
    tokio::fs::rename(&temp, request_path)
        .await
        .map_err(|err| {
            ApiError::unavailable(format!("the update request could not be saved: {err}"))
        })?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "panel.update_requested",
        "panel",
        "panel",
        json!({ "action": action }),
        &ip,
    )
    .await;

    let mut payload = Map::new();
    payload.insert("queued".into(), json!(action));
    payload.insert(
        "message".into(),
        json!(if action == "check" {
            "Update check queued."
        } else {
            "Update queued. The panel restarts when installation finishes."
        }),
    );
    Ok(Json(helpers::ok(Value::Object(payload))))
}

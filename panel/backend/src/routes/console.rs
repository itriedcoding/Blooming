use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message as NodeMessage;

use crate::access::require_server;
use crate::auth::AuthedUser;
use crate::daemon;
use crate::error::{ApiError, ApiResult};
use crate::helpers;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/client/servers/{uuid}/console", get(console))
        .route("/client/servers/{uuid}/console/ws", get(console))
}

async fn console(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> ApiResult<axum::response::Response> {
    helpers::enforce_same_origin(&state.cfg, &headers)?;
    let access = require_server(&state, &auth.user, &uuid, Some("control.console")).await?;
    if access.server.suspended {
        return Err(ApiError::conflict("server is suspended"));
    }
    if access.server.install_status != "success" {
        return Err(ApiError::conflict("server installation has not completed"));
    }

    let node = super::client::load_node(&state, access.server.node_id).await?;
    let (_, token, _) = daemon::NodeClient::new(&state, node.clone())
        .await?
        .ws_url("")
        .await;
    let upstream = daemon::connect_ws(
        &node,
        &format!("/servers/{}/ws", access.server.uuid),
        &token,
    )
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        access.server.id,
        Some(auth.user.id),
        "server:console_opened",
        serde_json::json!({}),
        &ip,
    )
    .await;

    let db = state.db.clone();
    let server_id = access.server.id;
    let user_id = auth.user.id;
    Ok(ws
        .max_message_size(4 * 1024 * 1024)
        .max_frame_size(1024 * 1024)
        .on_upgrade(move |socket| proxy(socket, upstream, db, server_id, user_id)))
}

/// Records commands typed into the console so the automation history is not
/// limited to REST callers. The frame is still forwarded unchanged.
async fn record_command(db: &sqlx::PgPool, server_id: uuid::Uuid, user_id: uuid::Uuid, text: &str) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return;
    };
    if value.get("event").and_then(|event| event.as_str()) != Some("command") {
        return;
    }
    let Some(command) = value.get("data").and_then(|data| data.as_str()) else {
        return;
    };
    let command = command.trim();
    if command.is_empty() || command.len() > 2000 {
        return;
    }
    if let Err(err) = sqlx::query(
        "insert into server_command_history (server_id, user_id, command) values ($1, $2, $3)",
    )
    .bind(server_id)
    .bind(user_id)
    .bind(command)
    .execute(db)
    .await
    {
        tracing::warn!(error = %err, "unable to record console command");
    }
}

async fn proxy(
    client: WebSocket,
    upstream: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    db: sqlx::PgPool,
    server_id: uuid::Uuid,
    user_id: uuid::Uuid,
) {
    let (mut client_tx, mut client_rx) = client.split();
    let (mut node_tx, mut node_rx) = upstream.split();

    loop {
        tokio::select! {
            message = client_rx.next() => {
                match message {
                    Some(Ok(Message::Text(text))) => {
                        record_command(&db, server_id, user_id, &text).await;
                        if node_tx.send(NodeMessage::Text(text.to_string())).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Binary(data))) => {
                        if node_tx.send(NodeMessage::Binary(data.to_vec())).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Ping(data))) => {
                        let _ = client_tx.send(Message::Pong(data)).await;
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(err)) => {
                        tracing::debug!(error = %err, "client websocket error");
                        break;
                    }
                    _ => {}
                }
            }
            message = node_rx.next() => {
                match message {
                    Some(Ok(NodeMessage::Text(text))) => {
                        if client_tx.send(Message::Text(text.to_string().into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(NodeMessage::Binary(data))) => {
                        if client_tx.send(Message::Binary(data.into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(NodeMessage::Ping(data))) => {
                        let _ = client_tx.send(Message::Pong(data.to_vec().into())).await;
                    }
                    Some(Ok(NodeMessage::Close(_))) | None => break,
                    Some(Err(err)) => {
                        tracing::debug!(error = %err, "node websocket error");
                        break;
                    }
                    _ => {}
                }
            }
        }
    }

    let _ = node_tx.send(NodeMessage::Close(None)).await;
    let _ = client_tx.send(Message::Close(None)).await;
    tracing::debug!("console websocket closed");
}

#[allow(dead_code)]
fn closed() -> impl IntoResponse {
    StatusCode::SWITCHING_PROTOCOLS
}

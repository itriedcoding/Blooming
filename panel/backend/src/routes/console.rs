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

    Ok(ws
        .max_message_size(4 * 1024 * 1024)
        .max_frame_size(1024 * 1024)
        .on_upgrade(move |socket| proxy(socket, upstream)))
}

async fn proxy(
    client: WebSocket,
    upstream: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
) {
    let (mut client_tx, mut client_rx) = client.split();
    let (mut node_tx, mut node_rx) = upstream.split();

    loop {
        tokio::select! {
            message = client_rx.next() => {
                match message {
                    Some(Ok(Message::Text(text))) => {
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

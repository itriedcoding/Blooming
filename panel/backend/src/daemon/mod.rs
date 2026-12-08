//! Panel to node communication.
//!
//! Every outbound call authenticates with the node's decrypted daemon token.
//! Node certificates are self-signed by default, so each node carries a
//! `verify_tls` flag; disabling it is an explicit administrator decision
//! recorded in the audit log.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use reqwest::{Client, Method, Response, StatusCode};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};
use uuid::Uuid;

use crate::eggs;
use crate::error::{ApiError, ApiResult};
use crate::models::{Allocation, Egg, Node, Server};
use crate::state::AppState;

pub struct NodeClient {
    pub node: Node,
    client: Client,
    token: String,
}

impl NodeClient {
    pub async fn new(state: &AppState, node: Node) -> ApiResult<Self> {
        let token = state.encryptor.decrypt(&node.daemon_token_enc)?;
        let client = state.http_for(&node);
        Ok(Self {
            node,
            client,
            token,
        })
    }

    fn url(&self, path: &str) -> String {
        self.node.api_url(path)
    }

    pub async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> ApiResult<Response> {
        let url = self.url(path);
        let mut request = self
            .client
            .request(method, &url)
            .bearer_auth(&self.token)
            .header("accept", "application/json");
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(|err| {
            tracing::warn!(node = %self.node.name, url = %url, error = %err, "node request failed");
            ApiError::unavailable(format!(
                "node '{}' is unreachable: {}",
                self.node.name,
                if err.is_timeout() {
                    "timed out".to_string()
                } else {
                    err.to_string()
                }
            ))
        })?;

        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Err(ApiError::not_found("the node has no record of this server"));
        }
        if !status.is_success() {
            let detail = response.text().await.unwrap_or_default();
            tracing::warn!(node = %self.node.name, url = %url, %status, detail = %detail, "node rejected request");
            return Err(match status {
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => ApiError::unavailable(format!(
                    "node '{}' rejected the panel token",
                    self.node.name
                )),
                _ => ApiError::unavailable(format!(
                    "node '{}' returned {}: {}",
                    self.node.name,
                    status.as_u16(),
                    truncate(&detail, 300)
                )),
            });
        }
        Ok(response)
    }

    /// Sends a streaming request body without buffering it in the panel.
    pub async fn send_streaming(
        &self,
        method: Method,
        path: &str,
        body: reqwest::Body,
    ) -> ApiResult<Response> {
        let url = self.url(path);
        let response = self
            .client
            .request(method, &url)
            .bearer_auth(&self.token)
            .body(body)
            .send()
            .await
            .map_err(|err| {
                tracing::warn!(node = %self.node.name, url = %url, error = %err, "node stream request failed");
                ApiError::unavailable(format!("node '{}' is unreachable: {err}", self.node.name))
            })?;
        let status = response.status();
        if !status.is_success() {
            let detail = response.text().await.unwrap_or_default();
            return Err(if status == StatusCode::NOT_FOUND {
                ApiError::not_found("file not found")
            } else {
                ApiError::unavailable(format!(
                    "node '{}' returned {}: {}",
                    self.node.name,
                    status.as_u16(),
                    truncate(&detail, 300)
                ))
            });
        }
        Ok(response)
    }

    pub async fn json(&self, method: Method, path: &str, body: Option<Value>) -> ApiResult<Value> {
        let response = self.send(method, path, body).await?;
        let bytes = response
            .bytes()
            .await
            .map_err(|err| ApiError::unavailable(format!("invalid node response: {err}")))?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes)
            .map_err(|err| ApiError::unavailable(format!("invalid node response: {err}")))
    }

    pub async fn get(&self, path: &str) -> ApiResult<Value> {
        self.json(Method::GET, path, None).await
    }

    pub async fn system(&self) -> ApiResult<Value> {
        self.get("/system").await
    }

    pub async fn sync(&self, configs: &[Value]) -> ApiResult<Value> {
        self.json(
            Method::POST,
            "/servers/sync",
            Some(json!({ "servers": configs })),
        )
        .await
    }

    pub async fn put_server(&self, config: &Value) -> ApiResult<Value> {
        self.json(
            Method::PUT,
            &format!("/servers/{}", config["uuid"].as_str().unwrap_or_default()),
            Some(config.clone()),
        )
        .await
    }

    /// Persist a server config without creating the runtime container yet.
    /// Installation needs the config, but must not wait for a potentially large
    /// runtime image pull before the install container can start.
    pub async fn put_server_deferred(&self, config: &Value) -> ApiResult<Value> {
        self.json(
            Method::PUT,
            &format!(
                "/servers/{}?defer_container=true",
                config["uuid"].as_str().unwrap_or_default()
            ),
            Some(config.clone()),
        )
        .await
    }

    pub async fn delete_server(&self, uuid: Uuid, purge: bool) -> ApiResult<()> {
        self.send(
            Method::DELETE,
            &format!("/servers/{uuid}?purge={purge}"),
            None,
        )
        .await
        .map(|_| ())
    }

    pub async fn power(&self, uuid: Uuid, action: &str) -> ApiResult<()> {
        self.send(
            Method::POST,
            &format!("/servers/{uuid}/power"),
            Some(json!({ "action": action })),
        )
        .await
        .map(|_| ())
    }

    pub async fn command(&self, uuid: Uuid, command: &str) -> ApiResult<()> {
        self.send(
            Method::POST,
            &format!("/servers/{uuid}/command"),
            Some(json!({ "command": command })),
        )
        .await
        .map(|_| ())
    }

    pub async fn install(&self, uuid: Uuid) -> ApiResult<()> {
        self.send(Method::POST, &format!("/servers/{uuid}/install"), None)
            .await
            .map(|_| ())
    }

    pub async fn install_status(&self, uuid: Uuid) -> ApiResult<Value> {
        self.get(&format!("/servers/{uuid}/install")).await
    }

    pub async fn create_backup(
        &self,
        server: Uuid,
        backup: Uuid,
        name: &str,
        ignored_files: &[String],
    ) -> ApiResult<()> {
        self.send(
            Method::POST,
            &format!("/servers/{server}/backups"),
            Some(json!({
                "backup_uuid": backup,
                "name": name,
                "ignored_files": ignored_files,
            })),
        )
        .await
        .map(|_| ())
    }

    pub async fn restore_backup(&self, server: Uuid, backup: Uuid) -> ApiResult<()> {
        self.send(
            Method::POST,
            &format!("/servers/{server}/backups/{backup}/restore"),
            None,
        )
        .await
        .map(|_| ())
    }

    pub async fn delete_backup(&self, server: Uuid, backup: Uuid) -> ApiResult<()> {
        self.send(
            Method::DELETE,
            &format!("/servers/{server}/backups/{backup}"),
            None,
        )
        .await
        .map(|_| ())
    }

    pub async fn ws_url(&self, path: &str) -> (String, String, bool) {
        (
            self.node.ws_url(path),
            self.token.clone(),
            self.node.verify_tls,
        )
    }
}

fn truncate(value: &str, max: usize) -> String {
    if value.len() <= max {
        value.to_string()
    } else {
        format!(
            "{}…",
            &value[..value
                .char_indices()
                .take(max)
                .last()
                .map(|(i, c)| i + c.len_utf8())
                .unwrap_or(0)]
        )
    }
}

pub async fn fetch_egg(state: &AppState, egg_id: Uuid) -> ApiResult<Egg> {
    sqlx::query_as::<_, Egg>(
        "select id, uuid, name, description, author, category_id, collection_id, features,
                docker_images, file_denylist, startup, config, scripts, variables, meta, raw,
                content_hash, source, source_url, created_at, updated_at
         from eggs where id = $1",
    )
    .bind(egg_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("egg not found"))
}

/// Complete desired state for one server, as consumed by the daemon.
pub async fn server_config(state: &AppState, server: &Server) -> ApiResult<Value> {
    let egg = fetch_egg(state, server.egg_id).await?;
    let allocations = sqlx::query_as::<_, Allocation>(
        "select id, node_id, ip, port, alias, server_id, created_at
         from allocations where server_id = $1 order by port",
    )
    .bind(server.id)
    .fetch_all(&state.db)
    .await?;
    if allocations.is_empty() {
        return Err(ApiError::conflict("server has no allocated ports"));
    }

    let mut environment: BTreeMap<String, String> =
        serde_json::from_value(server.environment.clone()).unwrap_or_default();
    environment.insert("SERVER_MEMORY".into(), server.memory_mb.to_string());
    environment.insert("SERVER_DISK".into(), server.disk_mb.to_string());
    environment.insert("SERVER_UUID".into(), server.uuid.to_string());
    environment.insert("SERVER_PORT".into(), allocations[0].port.to_string());
    environment.insert("SERVER_IP".into(), allocations[0].ip.clone());

    Ok(json!({
        "uuid": server.uuid,
        "uuid_short": server.uuid_short,
        "name": server.name,
        "suspended": server.suspended,
        "image": server.image,
        "startup": server.startup,
        "environment": environment,
        "limits": {
            "memory_mb": server.memory_mb,
            "swap_mb": server.swap_mb,
            "disk_mb": server.disk_mb,
            "cpu_percent": server.cpu_percent,
            "io_weight": server.io_weight,
            "pids_limit": server.pids_limit,
            "oom_disabled": server.oom_disabled,
            "cpu_pinning": server.cpu_pinning,
        },
        "allocations": allocations.iter().map(|allocation| json!({
            "ip": allocation.ip,
            "port": allocation.port,
        })).collect::<Vec<_>>(),
        "backup_limit": server.backup_limit,
        "egg": eggs::runtime_payload(&egg),
    }))
}

/// Push the current desired state of one server to its node.
pub async fn push_server(state: &AppState, server: &Server) -> ApiResult<()> {
    let node = sqlx::query_as::<_, Node>(
        "select id, name, description, location, fqdn, scheme, port, daemon_token_enc,
                daemon_token_hash, fingerprint, verify_tls, memory_mb, disk_mb, cpu_cores,
                maintenance, daemon_version, last_seen_at, created_at, updated_at
         from nodes where id = $1",
    )
    .bind(server.node_id)
    .fetch_one(&state.db)
    .await?;
    let config = server_config(state, server).await?;
    NodeClient::new(state, node)
        .await?
        .put_server(&config)
        .await?;
    Ok(())
}

/// Push every server assigned to a node. Used after node recovery, daemon
/// restarts and upgrades.
pub async fn sync_node(state: &AppState, node: &Node) -> ApiResult<Value> {
    let servers = sqlx::query_as::<_, Server>(
        "select id, uuid, uuid_short, name, description, owner_id, node_id, egg_id,
                allocation_id, memory_mb, swap_mb, disk_mb, io_weight, cpu_percent,
                cpu_pinning, pids_limit, oom_disabled, image, startup, environment,
                status, suspended, install_status, install_log, container_id,
                backup_limit, transfer_status, last_started_at, created_at, updated_at
         from servers where node_id = $1",
    )
    .bind(node.id)
    .fetch_all(&state.db)
    .await?;

    let mut configs = Vec::with_capacity(servers.len());
    for server in &servers {
        match server_config(state, server).await {
            Ok(config) => configs.push(config),
            Err(err) => {
                tracing::warn!(server = %server.uuid, error = %err, "skipping server during sync")
            }
        }
    }

    let client = NodeClient::new(state, node.clone()).await?;
    let summary = client.sync(&configs).await?;
    tracing::info!(node = %node.name, servers = configs.len(), "node synchronised");
    Ok(summary)
}

/// Node-wide statistics, cached briefly so a dashboard refresh with several
/// users does not multiply daemon calls.
pub async fn node_stats(state: &AppState, node: &Node) -> ApiResult<Value> {
    let key = format!("blooming:stats:{}", node.id);
    if let Some(cached) = state.cache.get(&key).await {
        if let Ok(value) = serde_json::from_str::<Value>(&cached) {
            return Ok(value);
        }
    }
    let client = NodeClient::new(state, node.clone()).await?;
    let stats = client.get("/servers/stats").await?;
    if let Ok(encoded) = serde_json::to_string(&stats) {
        state.cache.set(&key, encoded, Duration::from_secs(3)).await;
    }
    Ok(stats)
}

/// Opens an authenticated WebSocket to a node, accepting the node's
/// self-signed certificate only when `verify_tls` is disabled.
pub async fn connect_ws(
    node: &Node,
    path: &str,
    token: &str,
) -> ApiResult<WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>> {
    let url = node.ws_url(path);
    let mut request = url
        .into_client_request()
        .map_err(|err| ApiError::internal(format!("invalid websocket url: {err}")))?;
    request.headers_mut().insert(
        "authorization",
        format!("Bearer {token}")
            .parse()
            .map_err(|_| ApiError::internal("invalid node token header"))?,
    );

    let connector = if node.verify_tls {
        None
    } else {
        Some(Connector::Rustls(Arc::new(insecure_tls_config())))
    };

    let (stream, _) =
        tokio_tungstenite::connect_async_tls_with_config(request, None, false, connector)
            .await
            .map_err(|err| {
                tracing::warn!(node = %node.name, error = %err, "websocket connection failed");
                ApiError::unavailable(format!("node '{}' is unreachable: {err}", node.name))
            })?;
    Ok(stream)
}

pub fn websocket_ping() -> Message {
    Message::Ping(Vec::new())
}

#[allow(deprecated)]
fn insecure_tls_config() -> rustls::ClientConfig {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .expect("valid TLS versions")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptAnyCertificate(provider)))
        .with_no_client_auth()
}

#[derive(Debug)]
struct AcceptAnyCertificate(Arc<rustls::crypto::CryptoProvider>);

impl ServerCertVerifier for AcceptAnyCertificate {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

use std::collections::{HashMap, HashSet};

use axum::body::Body;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bollard::container::InspectContainerOptions;
use bollard::image::ListImagesOptions;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;

use crate::attach;
use crate::auth::secure_eq;
use crate::backups;
use crate::docker;
use crate::error::{ApiError, ApiResult};
use crate::files;
use crate::install;
use crate::runtime;
use crate::state::{AppState, ServerConfig};
use crate::stats;
use crate::transfer;

pub fn router(state: AppState) -> Router {
    let protected = Router::new()
        .route("/system", get(system))
        .route("/system/images", get(images))
        .route("/servers/sync", post(sync))
        .route("/servers/stats", get(all_stats))
        .route(
            "/servers/{uuid}",
            get(get_server).put(put_server).delete(delete_server),
        )
        .route("/servers/{uuid}/power", post(power))
        .route("/servers/{uuid}/command", post(command))
        .route("/servers/{uuid}/stats", get(server_stats))
        .route(
            "/servers/{uuid}/install",
            post(install_server).get(install_status),
        )
        .route("/servers/{uuid}/ws", get(console_socket))
        .route("/servers/{uuid}/files", get(list_files))
        .route("/servers/{uuid}/files/contents", get(file_contents))
        .route("/servers/{uuid}/files/write", post(write_file))
        .route("/servers/{uuid}/files/mkdir", post(make_directory))
        .route("/servers/{uuid}/files/rename", post(rename_file))
        .route("/servers/{uuid}/files/delete", post(delete_files))
        .route("/servers/{uuid}/files/chmod", post(chmod_file))
        .route("/servers/{uuid}/files/compress", post(compress_files))
        .route("/servers/{uuid}/files/decompress", post(decompress_file))
        .route("/servers/{uuid}/files/download", get(download_file))
        .route(
            "/servers/{uuid}/backups",
            get(list_backups).post(create_backup),
        )
        .route(
            "/servers/{uuid}/backups/{backup}",
            get(get_backup).delete(delete_backup),
        )
        .route(
            "/servers/{uuid}/backups/{backup}/restore",
            post(restore_backup),
        )
        .route(
            "/servers/{uuid}/backups/{backup}/download",
            get(download_backup),
        )
        .route("/servers/{uuid}/transfer/export", get(export_transfer))
        .route_layer(middleware::from_fn_with_state(state.clone(), require_auth))
        .layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024));

    // Streaming endpoints are never buffered in memory, so they get no body
    // limit; they are still authenticated and bounded by the node's disk.
    let streaming = Router::new()
        .route("/servers/{uuid}/files/upload", post(upload_file))
        .route("/servers/{uuid}/transfer/import", post(import_transfer))
        .route_layer(middleware::from_fn_with_state(state.clone(), require_auth))
        .layer(axum::extract::DefaultBodyLimit::disable());

    Router::new()
        .route("/health", get(health))
        .nest("/api", protected.merge(streaming))
        .with_state(state)
}

async fn health() -> impl IntoResponse {
    Json(json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION") }))
}

async fn require_auth(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let header = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    let token = header.strip_prefix("Bearer ").unwrap_or_default().trim();
    if token.is_empty() || !secure_eq(token.as_bytes(), state.config.token.as_bytes()) {
        return Err(ApiError::unauthorized("invalid node token"));
    }
    Ok(next.run(request).await)
}

fn validate_uuid(uuid: &str) -> ApiResult<()> {
    if uuid::Uuid::parse_str(uuid).is_err() {
        return Err(ApiError::bad_request("invalid server UUID"));
    }
    Ok(())
}

fn read_trim(path: &str) -> String {
    std::fs::read_to_string(path)
        .map(|value| value.trim().to_string())
        .unwrap_or_default()
}

fn os_name() -> String {
    read_trim("/etc/os-release")
        .lines()
        .find_map(|line| {
            line.strip_prefix("PRETTY_NAME=")
                .map(|v| v.trim_matches('"').to_string())
        })
        .unwrap_or_else(|| "Linux".into())
}

fn memory_bytes() -> u64 {
    read_trim("/proc/meminfo")
        .lines()
        .find_map(|line| {
            let mut parts = line.split_whitespace();
            if parts.next()? == "MemTotal:" {
                parts.next()?.parse::<u64>().ok().map(|kb| kb * 1024)
            } else {
                None
            }
        })
        .unwrap_or(0)
}

fn disk_stats() -> (u64, u64) {
    #[cfg(unix)]
    unsafe {
        use std::ffi::CString;
        let path = CString::new("/").unwrap();
        let mut stat: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(path.as_ptr(), &mut stat) == 0 {
            let block = stat.f_frsize as u64;
            return (block * stat.f_blocks as u64, block * stat.f_bavail as u64);
        }
    }
    (0, 0)
}

async fn system(State(state): State<AppState>) -> Json<Value> {
    let docker_version =
        tokio::time::timeout(std::time::Duration::from_secs(2), state.docker.version())
            .await
            .ok()
            .and_then(Result::ok)
            .and_then(|version| version.version)
            .unwrap_or_else(|| "unavailable".into());
    let (disk_bytes, disk_free) = disk_stats();
    Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "uuid": state.config.uuid,
        "docker_version": docker_version,
        "hostname": read_trim("/proc/sys/kernel/hostname"),
        "os": os_name(),
        "kernel": read_trim("/proc/sys/kernel/osrelease"),
        "cpu_cores": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        "memory_bytes": memory_bytes(),
        "disk_bytes": disk_bytes,
        "disk_free_bytes": disk_free,
        "servers": state.store.len(),
        "uptime_seconds": state.started.elapsed().as_secs(),
        "cgroups_v2": std::path::Path::new("/sys/fs/cgroup/cgroup.controllers").exists(),
    }))
}

async fn images(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let images = state
        .docker
        .list_images(Some(ListImagesOptions::<String> {
            all: true,
            filters: HashMap::new(),
            digests: false,
        }))
        .await?;
    let items: Vec<Value> = images
        .into_iter()
        .map(|image| {
            json!({
                "reference": image.repo_tags.first().cloned().unwrap_or_else(|| image.id.chars().take(19).collect()),
                "id": image.id,
                "size": image.size,
                "tags": image.repo_tags,
            })
        })
        .collect();
    Ok(Json(json!(items)))
}

async fn get_server(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    validate_uuid(&uuid)?;
    let entry = state.entry(&uuid)?;
    let config = entry.config();
    let info = docker::inspect(&state.docker, &config.container_name())
        .await
        .ok();
    let (container_id, created_at) = info
        .as_ref()
        .map(|info| {
            (
                info.id.clone().unwrap_or_default(),
                info.created.clone().unwrap_or_default(),
            )
        })
        .unwrap_or_default();
    let state_label = match &info {
        Some(info) => runtime::state_label(
            info,
            entry.starting.load(std::sync::atomic::Ordering::Relaxed),
        ),
        None => "offline".into(),
    };
    Ok(Json(json!({
        "state": state_label,
        "container_id": container_id,
        "created_at": created_at,
        "installing": entry.installing.load(std::sync::atomic::Ordering::Relaxed),
    })))
}

async fn put_server(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    Json(config): Json<ServerConfig>,
) -> ApiResult<StatusCode> {
    validate_uuid(&uuid)?;
    if config.uuid != uuid {
        return Err(ApiError::bad_request("server UUID mismatch"));
    }
    if config.image.trim().is_empty() || config.startup.trim().is_empty() {
        return Err(ApiError::bad_request("image and startup are required"));
    }
    let defer_container = query
        .get("defer_container")
        .map(|value| value == "true" || value == "1")
        .unwrap_or(false);
    let (entry, _) = state.store.upsert(config.clone());
    if !defer_container {
        let volume = state.server_dir(&uuid);
        docker::ensure_container(&state.docker, &volume, &config).await?;
    }
    if config.suspended {
        let _ = runtime::stop(&state, &entry).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_server(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult<StatusCode> {
    validate_uuid(&uuid)?;
    let purge = query
        .get("purge")
        .map(|value| value == "true" || value == "1")
        .unwrap_or(false);
    runtime::destroy(&state, &uuid, purge).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct SyncRequest {
    servers: Vec<ServerConfig>,
}

async fn sync(
    State(state): State<AppState>,
    Json(request): Json<SyncRequest>,
) -> ApiResult<Json<Value>> {
    if request.servers.len() > state.config.max_servers {
        return Err(ApiError::bad_request(format!(
            "server count exceeds the configured maximum of {}",
            state.config.max_servers
        )));
    }

    let mut seen = HashSet::new();
    for config in &request.servers {
        validate_uuid(&config.uuid)?;
        if config.uuid_short.len() != 8
            || !config.uuid_short.chars().all(|c| c.is_ascii_alphanumeric())
        {
            return Err(ApiError::bad_request(
                "uuid_short must be 8 alphanumeric characters",
            ));
        }
        if config.image.trim().is_empty() || config.startup.trim().is_empty() {
            return Err(ApiError::bad_request("image and startup are required"));
        }
        if config.allocations.iter().any(|a| a.port == 0) {
            return Err(ApiError::bad_request(
                "allocation port must be between 1 and 65535",
            ));
        }
        if !seen.insert(config.uuid.clone()) {
            return Err(ApiError::bad_request(
                "duplicate server UUID in sync payload",
            ));
        }
    }

    let mut added = Vec::new();
    let mut updated = Vec::new();
    let mut failed = Vec::new();

    for config in request.servers {
        let uuid = config.uuid.clone();
        let (entry, is_new) = state.store.upsert(config.clone());
        let volume = state.server_dir(&uuid);
        match docker::ensure_container(&state.docker, &volume, &config).await {
            Ok(_) => {
                if config.suspended {
                    let _ = runtime::stop(&state, &entry).await;
                }
                if is_new {
                    added.push(uuid);
                } else {
                    updated.push(uuid);
                }
            }
            Err(err) => {
                tracing::error!(uuid = %uuid, error = %err, "sync failed for server");
                failed.push(json!({ "uuid": uuid, "detail": err.to_string() }));
            }
        }
    }

    let mut removed = Vec::new();
    for entry in state.store.list() {
        let config = entry.config();
        if !seen.contains(&config.uuid) {
            let name = config.container_name();
            let _ = docker::remove(&state.docker, &name).await;
            state.store.remove(&config.uuid);
            removed.push(config.uuid);
        }
    }

    Ok(Json(json!({
        "added": added,
        "updated": updated,
        "removed": removed,
        "failed": failed,
    })))
}

async fn all_stats(State(state): State<AppState>) -> Json<HashMap<String, stats::ServerStats>> {
    Json(stats::collect_all(&state).await)
}

async fn server_stats(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
) -> ApiResult<Json<stats::ServerStats>> {
    validate_uuid(&uuid)?;
    let entry = state.entry(&uuid)?;
    Ok(Json(stats::collect(&state, &entry).await))
}

#[derive(Deserialize)]
struct PowerRequest {
    action: String,
}

async fn power(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Json(request): Json<PowerRequest>,
) -> ApiResult<StatusCode> {
    validate_uuid(&uuid)?;
    runtime::power(&state, &uuid, &request.action).await?;
    Ok(StatusCode::ACCEPTED)
}

#[derive(Deserialize)]
struct CommandRequest {
    command: String,
}

async fn command(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Json(request): Json<CommandRequest>,
) -> ApiResult<StatusCode> {
    validate_uuid(&uuid)?;
    let entry = state.entry(&uuid)?;
    runtime::send_command(&state, &entry, &request.command).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn install_server(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
) -> ApiResult<StatusCode> {
    validate_uuid(&uuid)?;
    install::start(state, &uuid).await?;
    Ok(StatusCode::ACCEPTED)
}

async fn install_status(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    validate_uuid(&uuid)?;
    let entry = state.entry(&uuid)?;
    let log = std::fs::read_to_string(
        state
            .server_dir(&uuid)
            .join(".blooming")
            .join("install.log"),
    )
    .unwrap_or_default();
    let start = log.len().saturating_sub(64 * 1024);
    Ok(Json(json!({
        "status": entry.get_install_status(),
        "installing": entry.installing.load(std::sync::atomic::Ordering::Relaxed),
        "log": &log[start..],
    })))
}

// ---------------------------------------------------------------------------
// Console socket
// ---------------------------------------------------------------------------

async fn console_socket(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    validate_uuid(&uuid)?;
    let entry = state.entry(&uuid)?;
    Ok(ws.on_upgrade(move |socket| console_loop(state, entry, socket)))
}

async fn console_loop(
    state: AppState,
    entry: std::sync::Arc<crate::state::ServerEntry>,
    socket: WebSocket,
) {
    let (mut sender, mut receiver) = socket.split();
    let mut events = entry.console.subscribe();
    entry.console.add_subscriber();
    let running = docker::is_running(&state.docker, &entry.config().container_name()).await;
    if running {
        attach::ensure(&state, &entry);
    }

    for line in entry.console.history() {
        let payload = json!({ "event": "console", "data": line }).to_string();
        if sender.send(Message::Text(payload.into())).await.is_err() {
            entry.console.remove_subscriber();
            return;
        }
    }

    let mut stats_ticker = tokio::time::interval(std::time::Duration::from_secs(2));
    stats_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            incoming = receiver.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(value) = serde_json::from_str::<Value>(&text) {
                            if value.get("event").and_then(Value::as_str) == Some("command") {
                                if let Some(command) = value.get("data").and_then(Value::as_str) {
                                    if let Err(err) = runtime::send_command(&state, &entry, command).await {
                                        let payload = json!({ "event": "error", "data": err.detail }).to_string();
                                        let _ = sender.send(Message::Text(payload.into())).await;
                                    }
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        let _ = sender.send(Message::Pong(payload)).await;
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
            event = events.recv() => {
                match event {
                    Ok(crate::console::ConsoleEvent::Line(line)) => {
                        let payload = json!({ "event": "console", "data": line }).to_string();
                        if sender.send(Message::Text(payload.into())).await.is_err() { break; }
                    }
                    Ok(crate::console::ConsoleEvent::Status(status)) => {
                        let payload = json!({ "event": "status", "data": status }).to_string();
                        if sender.send(Message::Text(payload.into())).await.is_err() { break; }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
            _ = stats_ticker.tick() => {
                let stats = stats::collect(&state, &entry).await;
                let payload = json!({ "event": "stats", "data": stats }).to_string();
                if sender.send(Message::Text(payload.into())).await.is_err() { break; }
            }
        }
    }

    entry.console.remove_subscriber();
}

// ---------------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct PathQuery {
    path: Option<String>,
}

fn server_root(state: &AppState, uuid: &str) -> std::path::PathBuf {
    state.server_dir(uuid)
}

async fn list_files(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Query(query): Query<PathQuery>,
) -> ApiResult<Json<Vec<files::FileEntry>>> {
    validate_uuid(&uuid)?;
    let _ = state.entry(&uuid)?;
    let path = query.path.unwrap_or_else(|| "/".into());
    let entries = tokio::task::spawn_blocking({
        let root = server_root(&state, &uuid);
        move || files::list(&root, &path)
    })
    .await
    .map_err(|err| ApiError::internal(err.to_string()))??;
    Ok(Json(entries))
}

async fn file_contents(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Query(query): Query<PathQuery>,
) -> ApiResult<Json<Value>> {
    validate_uuid(&uuid)?;
    let entry = state.entry(&uuid)?;
    let config = entry.config();
    let path = query
        .path
        .ok_or_else(|| ApiError::bad_request("path is required"))?;
    let root = server_root(&state, &uuid);
    let content = tokio::task::spawn_blocking(move || files::read_text(&root, &path, &config))
        .await
        .map_err(|err| ApiError::internal(err.to_string()))??;
    Ok(Json(json!({ "content": content })))
}

#[derive(Deserialize)]
struct WriteFileRequest {
    path: String,
    content: String,
}

async fn write_file(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Json(request): Json<WriteFileRequest>,
) -> ApiResult<StatusCode> {
    validate_uuid(&uuid)?;
    let entry = state.entry(&uuid)?;
    let config = entry.config();
    let root = server_root(&state, &uuid);
    tokio::task::spawn_blocking(move || {
        files::write_text(&root, &request.path, &request.content, &config)
    })
    .await
    .map_err(|err| ApiError::internal(err.to_string()))??;
    entry.invalidate_disk();
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct MkdirRequest {
    path: String,
    name: String,
}

async fn make_directory(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Json(request): Json<MkdirRequest>,
) -> ApiResult<StatusCode> {
    validate_uuid(&uuid)?;
    let entry = state.entry(&uuid)?;
    let config = entry.config();
    let root = server_root(&state, &uuid);
    tokio::task::spawn_blocking(move || files::mkdir(&root, &request.path, &request.name, &config))
        .await
        .map_err(|err| ApiError::internal(err.to_string()))??;
    entry.invalidate_disk();
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct RenameRequest {
    from: String,
    to: String,
}

async fn rename_file(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Json(request): Json<RenameRequest>,
) -> ApiResult<StatusCode> {
    validate_uuid(&uuid)?;
    let entry = state.entry(&uuid)?;
    let config = entry.config();
    let root = server_root(&state, &uuid);
    tokio::task::spawn_blocking(move || files::rename(&root, &request.from, &request.to, &config))
        .await
        .map_err(|err| ApiError::internal(err.to_string()))??;
    entry.invalidate_disk();
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct DeleteFilesRequest {
    files: Vec<String>,
}

async fn delete_files(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Json(request): Json<DeleteFilesRequest>,
) -> ApiResult<StatusCode> {
    validate_uuid(&uuid)?;
    let entry = state.entry(&uuid)?;
    let config = entry.config();
    let root = server_root(&state, &uuid);
    tokio::task::spawn_blocking(move || files::delete(&root, &request.files, &config))
        .await
        .map_err(|err| ApiError::internal(err.to_string()))??;
    entry.invalidate_disk();
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ChmodRequest {
    path: String,
    mode: String,
}

async fn chmod_file(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Json(request): Json<ChmodRequest>,
) -> ApiResult<StatusCode> {
    validate_uuid(&uuid)?;
    let entry = state.entry(&uuid)?;
    let config = entry.config();
    let root = server_root(&state, &uuid);
    tokio::task::spawn_blocking(move || files::chmod(&root, &request.path, &request.mode, &config))
        .await
        .map_err(|err| ApiError::internal(err.to_string()))??;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct CompressRequest {
    files: Vec<String>,
    name: String,
}

async fn compress_files(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Json(request): Json<CompressRequest>,
) -> ApiResult<StatusCode> {
    validate_uuid(&uuid)?;
    let entry = state.entry(&uuid)?;
    let config = entry.config();
    let root = server_root(&state, &uuid);
    tokio::task::spawn_blocking(move || {
        files::compress(&root, &request.files, &request.name, &config)
    })
    .await
    .map_err(|err| ApiError::internal(err.to_string()))??;
    entry.invalidate_disk();
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct DecompressRequest {
    path: String,
    destination: Option<String>,
}

async fn decompress_file(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Json(request): Json<DecompressRequest>,
) -> ApiResult<StatusCode> {
    validate_uuid(&uuid)?;
    let entry = state.entry(&uuid)?;
    let config = entry.config();
    let root = server_root(&state, &uuid);
    let destination = request.destination.unwrap_or_else(|| "/".into());
    tokio::task::spawn_blocking(move || {
        files::decompress(&root, &request.path, &destination, &config)
    })
    .await
    .map_err(|err| ApiError::internal(err.to_string()))??;
    entry.invalidate_disk();
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct UploadQuery {
    path: Option<String>,
    name: String,
}

async fn upload_file(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Query(query): Query<UploadQuery>,
    body: Body,
) -> ApiResult<StatusCode> {
    validate_uuid(&uuid)?;
    let entry = state.entry(&uuid)?;
    let config = entry.config();
    let root = server_root(&state, &uuid);
    let directory = query.path.unwrap_or_else(|| "/".into());
    if query.name.contains('/')
        || query.name.contains('\\')
        || query.name == "."
        || query.name == ".."
    {
        return Err(ApiError::bad_request("invalid file name"));
    }
    let relative = format!("{}/{}", directory.trim_end_matches('/'), query.name);
    let target = files::resolve(&root, &relative)?;
    files::check_denylist(&config, relative.trim_start_matches('/'))?;

    let parent = target
        .parent()
        .ok_or_else(|| ApiError::bad_request("invalid destination"))?;
    tokio::fs::create_dir_all(parent).await?;
    let temp = parent.join(format!(".blooming-upload-{:016x}", rand::random::<u64>()));
    let mut file = tokio::fs::File::create(&temp).await?;
    let mut stream = body.into_data_stream();
    let mut written: u64 = 0;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|err| ApiError::bad_request(format!("upload failed: {err}")))?;
        written += chunk.len() as u64;
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    drop(file);
    tokio::fs::rename(&temp, &target).await?;
    entry.invalidate_disk();
    tracing::debug!(uuid = %uuid, bytes = written, path = %relative, "upload complete");
    Ok(StatusCode::CREATED)
}

async fn download_file(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Query(query): Query<PathQuery>,
) -> ApiResult<Response> {
    validate_uuid(&uuid)?;
    let entry = state.entry(&uuid)?;
    let config = entry.config();
    let requested = query
        .path
        .ok_or_else(|| ApiError::bad_request("path is required"))?;
    let root = server_root(&state, &uuid);
    let path = files::resolve(&root, &requested)?;
    let relative = path
        .strip_prefix(root.canonicalize().unwrap_or_else(|_| root.clone()))
        .unwrap_or(&path)
        .to_string_lossy()
        .to_string();
    files::check_denylist(&config, &relative)?;
    let metadata = tokio::fs::metadata(&path).await?;
    if metadata.is_dir() {
        return Err(ApiError::bad_request("path is a directory"));
    }
    let file = tokio::fs::File::open(&path).await?;
    let filename = path
        .file_name()
        .map(|name| name.to_string_lossy().replace('"', ""))
        .unwrap_or_else(|| "download".into());
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, files::guess_mime(&filename))
        .header(header::CONTENT_LENGTH, metadata.len())
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}\""),
        )
        .body(Body::from_stream(ReaderStream::new(file)))
        .map_err(|err| ApiError::internal(err.to_string()))
}

// ---------------------------------------------------------------------------
// Backups
// ---------------------------------------------------------------------------

async fn list_backups(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Vec<backups::BackupMeta>>> {
    validate_uuid(&uuid)?;
    let _ = state.entry(&uuid)?;
    Ok(Json(backups::list(&state, &uuid)))
}

#[derive(Deserialize)]
struct CreateBackupRequest {
    backup_uuid: String,
    name: String,
    #[serde(default)]
    ignored_files: Vec<String>,
}

async fn create_backup(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Json(request): Json<CreateBackupRequest>,
) -> ApiResult<StatusCode> {
    validate_uuid(&uuid)?;
    backups::start(
        state,
        uuid,
        request.backup_uuid,
        request.name,
        request.ignored_files,
    )?;
    Ok(StatusCode::ACCEPTED)
}

async fn get_backup(
    State(state): State<AppState>,
    Path((uuid, backup)): Path<(String, String)>,
) -> ApiResult<Json<backups::BackupMeta>> {
    validate_uuid(&uuid)?;
    Ok(Json(backups::get(&state, &uuid, &backup)?))
}

async fn delete_backup(
    State(state): State<AppState>,
    Path((uuid, backup)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    validate_uuid(&uuid)?;
    backups::delete(&state, &uuid, &backup).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn restore_backup(
    State(state): State<AppState>,
    Path((uuid, backup)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    validate_uuid(&uuid)?;
    backups::restore(&state, &uuid, &backup).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn download_backup(
    State(state): State<AppState>,
    Path((uuid, backup)): Path<(String, String)>,
) -> ApiResult<Response> {
    validate_uuid(&uuid)?;
    let _ = state.entry(&uuid)?;
    let path = backups::archive_path(&state, &uuid, &backup);
    if !path.exists() {
        return Err(ApiError::not_found("backup archive not found"));
    }
    let meta = tokio::fs::metadata(&path).await?;
    let file = tokio::fs::File::open(&path).await?;
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/gzip")
        .header(header::CONTENT_LENGTH, meta.len())
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{backup}.tar.gz\""),
        )
        .body(Body::from_stream(ReaderStream::new(file)))
        .map_err(|err| ApiError::internal(err.to_string()))
}

// ---------------------------------------------------------------------------
// Transfers
// ---------------------------------------------------------------------------

async fn export_transfer(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
) -> ApiResult<Response> {
    validate_uuid(&uuid)?;
    transfer::export(&state, &uuid).await
}

async fn import_transfer(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    body: Body,
) -> ApiResult<StatusCode> {
    validate_uuid(&uuid)?;
    transfer::import(&state, &uuid, body).await
}

// Keep unused imports honest for future route additions.
#[allow(dead_code)]
fn _typed_header_helpers(_headers: HeaderMap, _options: Option<InspectContainerOptions>) {}

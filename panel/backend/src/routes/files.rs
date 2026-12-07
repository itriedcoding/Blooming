use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, Response, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::access::require_server;
use crate::auth::AuthedUser;
use crate::daemon::NodeClient;
use crate::error::{ApiError, ApiResult};
use crate::helpers;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/client/servers/{uuid}/files", get(list))
        .route("/client/servers/{uuid}/files/contents", get(contents))
        .route("/client/servers/{uuid}/files/write", post(write))
        .route("/client/servers/{uuid}/files/mkdir", post(mkdir))
        .route("/client/servers/{uuid}/files/rename", post(rename))
        .route("/client/servers/{uuid}/files/delete", post(delete_files))
        .route("/client/servers/{uuid}/files/chmod", post(chmod))
        .route("/client/servers/{uuid}/files/compress", post(compress))
        .route("/client/servers/{uuid}/files/decompress", post(decompress))
        .route(
            "/client/servers/{uuid}/files/upload",
            post(upload).layer(DefaultBodyLimit::disable()),
        )
        .route("/client/servers/{uuid}/files/download", get(download))
}

fn encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                encoded.push(byte as char)
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

async fn node_for(state: &AppState, access: &crate::access::ServerAccess) -> ApiResult<NodeClient> {
    let node = super::client::load_node(state, access.server.node_id).await?;
    NodeClient::new(state, node).await
}

#[derive(Deserialize)]
pub struct PathQuery {
    #[serde(default)]
    pub path: Option<String>,
}

async fn list(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    Query(query): Query<PathQuery>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("file.read")).await?;
    let path = query.path.unwrap_or_else(|| "/".into());
    let client = node_for(&state, &access).await?;
    let data = client
        .get(&format!(
            "/servers/{}/files?path={}",
            access.server.uuid,
            encode(&path)
        ))
        .await?;
    Ok(Json(helpers::ok(data)))
}

async fn contents(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    Query(query): Query<PathQuery>,
) -> ApiResult<Json<Value>> {
    let access = require_server(&state, &auth.user, &uuid, Some("file.read")).await?;
    let path = query
        .path
        .ok_or_else(|| ApiError::validation("path is required"))?;
    let client = node_for(&state, &access).await?;
    let data = client
        .get(&format!(
            "/servers/{}/files/contents?path={}",
            access.server.uuid,
            encode(&path)
        ))
        .await?;
    Ok(Json(helpers::ok(json!({ "path": path, "content": data }))))
}

#[derive(Deserialize)]
pub struct WriteRequest {
    pub path: String,
    pub content: String,
}

async fn write(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<WriteRequest>,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("file.update")).await?;
    if request.content.len() > 8 * 1024 * 1024 {
        return Err(ApiError::validation("editor is limited to 8 MiB files"));
    }
    let client = node_for(&state, &access).await?;
    client
        .json(
            Method::POST,
            &format!("/servers/{}/files/write", access.server.uuid),
            Some(json!({ "path": request.path, "content": request.content })),
        )
        .await?;
    record(
        &state,
        &auth,
        &headers,
        access.server.id,
        "file:write",
        &request.path,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct MkdirRequest {
    pub path: String,
    pub name: String,
}

async fn mkdir(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<MkdirRequest>,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("file.create")).await?;
    let client = node_for(&state, &access).await?;
    client
        .json(
            Method::POST,
            &format!("/servers/{}/files/mkdir", access.server.uuid),
            Some(json!({ "path": request.path, "name": request.name })),
        )
        .await?;
    record(
        &state,
        &auth,
        &headers,
        access.server.id,
        "file:mkdir",
        &request.name,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct RenameRequest {
    pub from: String,
    pub to: String,
}

async fn rename(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<RenameRequest>,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("file.update")).await?;
    let client = node_for(&state, &access).await?;
    client
        .json(
            Method::POST,
            &format!("/servers/{}/files/rename", access.server.uuid),
            Some(json!({ "from": request.from, "to": request.to })),
        )
        .await?;
    record(
        &state,
        &auth,
        &headers,
        access.server.id,
        "file:rename",
        &request.from,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct DeleteRequest {
    pub files: Vec<String>,
}

async fn delete_files(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<DeleteRequest>,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("file.delete")).await?;
    if request.files.is_empty() || request.files.len() > 500 {
        return Err(ApiError::validation("select between 1 and 500 files"));
    }
    let client = node_for(&state, &access).await?;
    client
        .json(
            Method::POST,
            &format!("/servers/{}/files/delete", access.server.uuid),
            Some(json!({ "files": request.files })),
        )
        .await?;
    record(
        &state,
        &auth,
        &headers,
        access.server.id,
        "file:delete",
        &request.files.join(", "),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct ChmodRequest {
    pub path: String,
    pub mode: String,
}

async fn chmod(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<ChmodRequest>,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("file.update")).await?;
    if !request.mode.chars().all(|c| c.is_ascii_digit()) || request.mode.len() > 4 {
        return Err(ApiError::validation(
            "mode must be an octal permission such as 644",
        ));
    }
    let client = node_for(&state, &access).await?;
    client
        .json(
            Method::POST,
            &format!("/servers/{}/files/chmod", access.server.uuid),
            Some(json!({ "path": request.path, "mode": request.mode })),
        )
        .await?;
    record(
        &state,
        &auth,
        &headers,
        access.server.id,
        "file:chmod",
        &request.path,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct CompressRequest {
    pub files: Vec<String>,
    pub name: String,
}

async fn compress(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<CompressRequest>,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("file.archive")).await?;
    if request.files.is_empty() || request.files.len() > 500 {
        return Err(ApiError::validation("select between 1 and 500 files"));
    }
    if request.name.is_empty() || request.name.contains('/') || request.name.contains('\\') {
        return Err(ApiError::validation(
            "archive name must be a plain file name",
        ));
    }
    let client = node_for(&state, &access).await?;
    client
        .json(
            Method::POST,
            &format!("/servers/{}/files/compress", access.server.uuid),
            Some(json!({ "files": request.files, "name": request.name })),
        )
        .await?;
    record(
        &state,
        &auth,
        &headers,
        access.server.id,
        "file:compress",
        &request.name,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct DecompressRequest {
    pub path: String,
    #[serde(default)]
    pub destination: Option<String>,
}

async fn decompress(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    headers: HeaderMap,
    Json(request): Json<DecompressRequest>,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("file.archive")).await?;
    let client = node_for(&state, &access).await?;
    client
        .json(
            Method::POST,
            &format!("/servers/{}/files/decompress", access.server.uuid),
            Some(json!({
                "path": request.path,
                "destination": request.destination.unwrap_or_else(|| "/".into()),
            })),
        )
        .await?;
    record(
        &state,
        &auth,
        &headers,
        access.server.id,
        "file:decompress",
        &request.path,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct UploadQuery {
    #[serde(default)]
    pub path: Option<String>,
    pub name: String,
}

async fn upload(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    Query(query): Query<UploadQuery>,
    headers: HeaderMap,
    body: Body,
) -> ApiResult<StatusCode> {
    let access = require_server(&state, &auth.user, &uuid, Some("file.create")).await?;
    if query.name.is_empty()
        || query.name.len() > 255
        || query.name.contains('/')
        || query.name.contains('\\')
        || query.name == "."
        || query.name == ".."
    {
        return Err(ApiError::validation("invalid file name"));
    }
    let directory = query.path.unwrap_or_else(|| "/".into());
    let client = node_for(&state, &access).await?;
    let stream = body.into_data_stream();
    let request = reqwest::Body::wrap_stream(stream);
    client
        .send_streaming(
            Method::POST,
            &format!(
                "/servers/{}/files/upload?path={}&name={}",
                access.server.uuid,
                encode(&directory),
                encode(&query.name)
            ),
            request,
        )
        .await?;
    record(
        &state,
        &auth,
        &headers,
        access.server.id,
        "file:upload",
        &query.name,
    )
    .await;
    Ok(StatusCode::CREATED)
}

async fn download(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(uuid): Path<String>,
    Query(query): Query<PathQuery>,
) -> ApiResult<Response<Body>> {
    let access = require_server(&state, &auth.user, &uuid, Some("file.read")).await?;
    let path = query
        .path
        .ok_or_else(|| ApiError::validation("path is required"))?;
    let client = node_for(&state, &access).await?;
    let response = client
        .send(
            Method::GET,
            &format!(
                "/servers/{}/files/download?path={}",
                access.server.uuid,
                encode(&path)
            ),
            None,
        )
        .await?;

    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
        .unwrap_or_else(|| {
            mime_guess::from_path(&path)
                .first_or_octet_stream()
                .to_string()
        });
    let file_name = path.rsplit('/').next().unwrap_or("download");
    let disposition = format!(
        "attachment; filename=\"{}\"",
        file_name.replace(['"', '\\'], "_")
    );
    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_DISPOSITION, disposition);
    if let Some(length) = response.content_length() {
        builder = builder.header(header::CONTENT_LENGTH, length);
    }
    let body = Body::from_stream(response.bytes_stream());
    builder
        .body(body)
        .map_err(|err| ApiError::internal(format!("unable to build download: {err}")))
}

async fn record(
    state: &AppState,
    auth: &AuthedUser,
    headers: &HeaderMap,
    server_id: uuid::Uuid,
    event: &str,
    detail: &str,
) {
    let ip = helpers::client_ip(headers, state.cfg.trust_proxy);
    helpers::activity(
        &state.db,
        server_id,
        Some(auth.user.id),
        event,
        json!({ "detail": detail.chars().take(200).collect::<String>() }),
        &ip,
    )
    .await;
}

#[allow(dead_code)]
fn header_value(value: &str) -> HeaderValue {
    HeaderValue::from_str(value).unwrap_or(HeaderValue::from_static("application/octet-stream"))
}

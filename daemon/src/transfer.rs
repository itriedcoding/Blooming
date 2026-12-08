use std::io::Write;
use std::path::{Component, Path, PathBuf};

use axum::body::Body;
use axum::http::{header, Response, StatusCode};
use bytes::Bytes;
use flate2::write::GzEncoder;
use flate2::Compression;
use futures_util::StreamExt;
use tokio::io::AsyncWriteExt;

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

struct ChannelWriter {
    tx: tokio::sync::mpsc::Sender<Result<Bytes, std::io::Error>>,
    buffer: Vec<u8>,
    failed: bool,
}

impl ChannelWriter {
    fn new(tx: tokio::sync::mpsc::Sender<Result<Bytes, std::io::Error>>) -> Self {
        Self {
            tx,
            buffer: Vec::with_capacity(64 * 1024),
            failed: false,
        }
    }

    fn send_buffer(&mut self) -> std::io::Result<()> {
        if self.buffer.is_empty() || self.failed {
            return Ok(());
        }
        let chunk = Bytes::from(std::mem::take(&mut self.buffer));
        if self.tx.blocking_send(Ok(chunk)).is_err() {
            self.failed = true;
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "transfer receiver closed",
            ));
        }
        Ok(())
    }
}

impl Write for ChannelWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.buffer.extend_from_slice(buf);
        if self.buffer.len() >= 64 * 1024 {
            self.send_buffer()?;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.send_buffer()
    }
}

impl Drop for ChannelWriter {
    fn drop(&mut self) {
        let _ = self.send_buffer();
    }
}

/// Stream the server volume as a `.tar.gz` without touching the disk.
pub async fn export(state: &AppState, uuid: &str) -> ApiResult<Response<Body>> {
    let entry = state.entry(uuid)?;
    let config = entry.config();
    if crate::docker::is_running(&state.docker, &config.container_name()).await {
        return Err(ApiError::conflict("stop the server before transferring it"));
    }
    let dir = state.server_dir(uuid);
    let label = uuid.to_string();
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(8);

    std::thread::spawn(move || {
        let writer = ChannelWriter::new(tx);
        let result = (|| -> std::io::Result<()> {
            use walkdir::WalkDir;
            let encoder = GzEncoder::new(writer, Compression::default());
            let mut builder = tar::Builder::new(encoder);
            for entry in WalkDir::new(&dir)
                .follow_links(false)
                .into_iter()
                .filter_map(Result::ok)
            {
                if !entry.file_type().is_file() {
                    continue;
                }
                let Ok(relative) = entry.path().strip_prefix(&dir) else {
                    continue;
                };
                let relative = relative.to_string_lossy();
                if relative.starts_with(".blooming/") || relative == ".blooming" {
                    continue;
                }
                builder
                    .append_path_with_name(entry.path(), relative.as_ref())
                    .map_err(|err| std::io::Error::other(err.to_string()))?;
            }
            builder
                .finish()
                .map_err(|err| std::io::Error::other(err.to_string()))?;
            let encoder = builder
                .into_inner()
                .map_err(|err| std::io::Error::other(err.to_string()))?;
            let mut writer = encoder
                .finish()
                .map_err(|err| std::io::Error::other(err.to_string()))?;
            writer.flush()?;
            Ok(())
        })();
        if let Err(err) = result {
            tracing::warn!(uuid = %label, error = %err, "transfer export failed");
        }
    });

    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/gzip")
        .body(Body::from_stream(stream))
        .map_err(|err| ApiError::internal(err.to_string()))
}

/// Receive a `.tar.gz` volume archive into a staging directory and swap it in.
pub async fn import(state: &AppState, uuid: &str, body: Body) -> ApiResult<StatusCode> {
    let entry = state.entry(uuid)?;
    let config = entry.config();
    if config.suspended {
        return Err(ApiError::conflict("server is suspended"));
    }
    let running = crate::docker::is_running(&state.docker, &config.container_name()).await;
    if running {
        crate::runtime::stop(state, &entry).await?;
    }

    let server_dir = state.server_dir(uuid);
    let staging = state
        .config
        .servers_root()
        .join(format!(".{uuid}.transfer"));
    let _ = tokio::fs::remove_dir_all(&staging).await;
    tokio::fs::create_dir_all(&staging)
        .await
        .map_err(|err| ApiError::internal(format!("unable to prepare transfer staging: {err}")))?;

    // Stream the archive to a temporary file; never buffer a whole server in RAM.
    let archive_temp = state
        .config
        .servers_root()
        .join(format!(".{uuid}.transfer.tar.gz"));
    let mut file = tokio::fs::File::create(&archive_temp)
        .await
        .map_err(|err| ApiError::internal(format!("unable to stage transfer: {err}")))?;
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let bytes =
            chunk.map_err(|err| ApiError::bad_request(format!("transfer body error: {err}")))?;
        file.write_all(&bytes).await?;
    }
    file.flush().await?;
    drop(file);

    let archive = archive_temp.clone();
    let destination = staging.clone();
    let extracted = tokio::task::spawn_blocking(move || extract_file(&archive, &destination))
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    let _ = tokio::fs::remove_file(&archive_temp).await;
    extracted?;

    // Preserve daemon metadata across the swap.
    let meta_backup = server_dir.join(".blooming").join("config.json");
    let meta = std::fs::read(&meta_backup).ok();
    let old = state
        .config
        .servers_root()
        .join(format!(".{uuid}.transfer-old"));
    let _ = std::fs::remove_dir_all(&old);
    if server_dir.exists() {
        std::fs::rename(&server_dir, &old)
            .map_err(|err| ApiError::internal(format!("unable to move old volume: {err}")))?;
    }
    if let Err(err) = std::fs::rename(&staging, &server_dir) {
        if old.exists() {
            let _ = std::fs::rename(&old, &server_dir);
        }
        return Err(ApiError::internal(format!(
            "unable to install transferred volume: {err}"
        )));
    }
    let _ = std::fs::remove_dir_all(&old);

    if let Some(meta) = meta {
        let meta_dir = server_dir.join(".blooming");
        let _ = std::fs::create_dir_all(&meta_dir);
        let _ = std::fs::write(meta_dir.join("config.json"), meta);
    }
    entry.invalidate_disk();
    crate::docker::ensure_container(&state.docker, &server_dir, &config).await?;
    entry
        .console
        .push("[blooming] server data transferred".into());
    Ok(StatusCode::OK)
}

fn extract_file(source: &Path, destination: &Path) -> ApiResult<()> {
    let file = std::fs::File::open(source)?;
    let decoder = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    for entry in archive.entries()? {
        let mut entry = entry?;
        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            continue;
        }
        let path = entry.path()?.to_string_lossy().to_string();
        let Some(relative) = normalize(&path) else {
            return Err(ApiError::bad_request(format!(
                "unsafe path in archive: {path}"
            )));
        };
        if relative.is_empty() {
            continue;
        }
        let target: PathBuf = destination.join(&relative);
        if entry_type.is_dir() {
            std::fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut output = std::fs::File::create(&target)?;
        std::io::copy(&mut entry, &mut output)?;
    }
    Ok(())
}

fn normalize(name: &str) -> Option<String> {
    let normalized = name.replace('\\', "/");
    let normalized = normalized.trim_start_matches("./");
    if normalized.is_empty() {
        return Some(String::new());
    }
    if normalized.starts_with('/') {
        return None;
    }
    for component in Path::new(normalized).components() {
        match component {
            Component::Normal(_) | Component::CurDir => {}
            _ => return None,
        }
    }
    Some(normalized.to_string())
}

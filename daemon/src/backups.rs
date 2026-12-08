use std::fs::File;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use walkdir::WalkDir;

use crate::error::{ApiError, ApiResult};
use crate::runtime;
use crate::state::{AppState, ServerEntry};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupMeta {
    pub uuid: String,
    pub name: String,
    pub bytes: u64,
    pub checksum: String,
    pub created_at: String,
    pub server_uuid: String,
}

pub fn backup_dir(state: &AppState, server_uuid: &str) -> PathBuf {
    state.config.backups_root().join(server_uuid)
}

pub fn archive_path(state: &AppState, server_uuid: &str, backup_uuid: &str) -> PathBuf {
    backup_dir(state, server_uuid).join(format!("{backup_uuid}.tar.gz"))
}

fn meta_path(state: &AppState, server_uuid: &str, backup_uuid: &str) -> PathBuf {
    backup_dir(state, server_uuid).join(format!("{backup_uuid}.json"))
}

/// Queue a backup. Returns immediately; completion is reported to the panel.
pub fn start(
    state: AppState,
    server_uuid: String,
    backup_uuid: String,
    name: String,
    ignored: Vec<String>,
) -> ApiResult<()> {
    let entry = state.entry(&server_uuid)?;
    if uuid::Uuid::parse_str(&backup_uuid).is_err() {
        return Err(ApiError::bad_request("invalid backup UUID"));
    }
    tokio::spawn(async move {
        if let Err(err) =
            run_backup(&state, &server_uuid, &backup_uuid, &name, ignored, &entry).await
        {
            tracing::error!(server = %server_uuid, error = %err, "backup failed");
            state.panel.backup(
                &server_uuid,
                &backup_uuid,
                "failed",
                0,
                "",
                Some(&err.to_string()),
            );
        }
    });
    Ok(())
}

async fn run_backup(
    state: &AppState,
    server_uuid: &str,
    backup_uuid: &str,
    name: &str,
    ignored: Vec<String>,
    entry: &Arc<ServerEntry>,
) -> ApiResult<()> {
    let config = entry.config();
    let dir = state.server_dir(server_uuid);
    let output_dir = backup_dir(state, server_uuid);
    std::fs::create_dir_all(&output_dir)
        .map_err(|err| ApiError::internal(format!("unable to create backup directory: {err}")))?;

    state
        .panel
        .backup(server_uuid, backup_uuid, "running", 0, "", None);
    entry
        .console
        .push(format!("[blooming] creating backup {name}"));

    let archive = archive_path(state, server_uuid, backup_uuid);
    let partial = output_dir.join(format!("{backup_uuid}.tar.gz.part"));
    let ignored = ignored
        .into_iter()
        .map(|p| p.trim_start_matches('/').to_string())
        .collect::<Vec<_>>();
    let excluded = ignored.clone();
    let source = dir.clone();
    let target = partial.clone();

    let outcome =
        tokio::task::spawn_blocking(move || write_archive(&source, &target, &excluded, &config))
            .await
            .map_err(|err| ApiError::internal(format!("backup task failed: {err}")))?;

    let (bytes, checksum) = outcome?;
    std::fs::rename(&partial, &archive)
        .map_err(|err| ApiError::internal(format!("unable to finalise backup: {err}")))?;

    let meta = BackupMeta {
        uuid: backup_uuid.to_string(),
        name: name.to_string(),
        bytes,
        checksum: checksum.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
        server_uuid: server_uuid.to_string(),
    };
    let _ = std::fs::write(
        meta_path(state, server_uuid, backup_uuid),
        serde_json::to_vec_pretty(&meta).unwrap_or_default(),
    );

    entry.invalidate_disk();
    entry.console.push(format!(
        "[blooming] backup {name} complete ({} MiB)",
        bytes / 1024 / 1024
    ));
    state.panel.backup(
        server_uuid,
        backup_uuid,
        "completed",
        bytes,
        &checksum,
        None,
    );
    Ok(())
}

struct HashingWriter<W: Write> {
    inner: W,
    hasher: Sha256,
}

impl<W: Write> HashingWriter<W> {
    fn new(inner: W) -> Self {
        Self {
            inner,
            hasher: Sha256::new(),
        }
    }
    fn finish(self) -> (W, String) {
        (self.inner, hex::encode(self.hasher.finalize()))
    }
}

impl<W: Write> Write for HashingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.hasher.update(buf);
        self.inner.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

fn write_archive(
    source: &Path,
    target: &Path,
    ignored: &[String],
    config: &crate::state::ServerConfig,
) -> ApiResult<(u64, String)> {
    let file = File::create(target)?;
    let encoder = GzEncoder::new(HashingWriter::new(file), Compression::default());
    let mut builder = tar::Builder::new(encoder);

    for entry in WalkDir::new(source)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
    {
        let path = entry.path();
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(relative) = path.strip_prefix(source) else {
            continue;
        };
        let relative_str = relative.to_string_lossy().replace('\\', "/");
        if relative_str.starts_with(".blooming/") || relative_str == ".blooming" {
            continue;
        }
        if ignored
            .iter()
            .any(|skip| relative_str == *skip || relative_str.starts_with(&format!("{skip}/")))
        {
            continue;
        }
        if crate::files::check_denylist(config, &relative_str).is_err() {
            continue;
        }
        builder
            .append_path_with_name(path, &relative_str)
            .map_err(|err| ApiError::internal(format!("unable to add {relative_str}: {err}")))?;
    }
    builder.finish()?;
    let encoder = builder.into_inner()?;
    let hashing = encoder.finish()?;
    let (file, checksum) = hashing.finish();
    file.sync_all().ok();
    let bytes = std::fs::metadata(target)?.len();
    Ok((bytes, format!("sha256:{checksum}")))
}

pub fn list(state: &AppState, server_uuid: &str) -> Vec<BackupMeta> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(backup_dir(state, server_uuid)) else {
        return out;
    };
    for entry in entries.flatten() {
        if entry.path().extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(raw) = std::fs::read(entry.path()) {
            if let Ok(meta) = serde_json::from_slice::<BackupMeta>(&raw) {
                out.push(meta);
            }
        }
    }
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    out
}

pub fn get(state: &AppState, server_uuid: &str, backup_uuid: &str) -> ApiResult<BackupMeta> {
    let path = meta_path(state, server_uuid, backup_uuid);
    let raw = std::fs::read(&path).map_err(|_| ApiError::not_found("backup not found"))?;
    serde_json::from_slice(&raw).map_err(|err| ApiError::internal(err.to_string()))
}

pub async fn delete(state: &AppState, server_uuid: &str, backup_uuid: &str) -> ApiResult<()> {
    if uuid::Uuid::parse_str(backup_uuid).is_err() {
        return Err(ApiError::bad_request("invalid backup UUID"));
    }
    let archive = archive_path(state, server_uuid, backup_uuid);
    let meta = meta_path(state, server_uuid, backup_uuid);
    let mut removed = false;
    if archive.exists() {
        std::fs::remove_file(&archive)?;
        removed = true;
    }
    if meta.exists() {
        std::fs::remove_file(&meta)?;
        removed = true;
    }
    if !removed {
        return Err(ApiError::not_found("backup not found"));
    }
    Ok(())
}

pub async fn restore(state: &AppState, server_uuid: &str, backup_uuid: &str) -> ApiResult<()> {
    let entry = state.entry(server_uuid)?;
    let config = entry.config();
    let archive = archive_path(state, server_uuid, backup_uuid);
    if !archive.exists() {
        return Err(ApiError::not_found("backup archive not found"));
    }
    let was_running = crate::docker::is_running(&state.docker, &config.container_name()).await;
    if was_running {
        runtime::stop(state, &entry).await?;
    }
    entry.console.push("[blooming] restoring backup".into());

    let server_dir = state.server_dir(server_uuid);
    let staging = state
        .config
        .servers_root()
        .join(format!(".{server_uuid}.restore"));
    let old = state
        .config
        .servers_root()
        .join(format!(".{server_uuid}.old"));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)?;

    let source = archive.clone();
    let destination = staging.clone();
    tokio::task::spawn_blocking(move || extract(&source, &destination))
        .await
        .map_err(|err| ApiError::internal(format!("restore task failed: {err}")))??;

    let _ = std::fs::remove_dir_all(&old);
    let had_volume = server_dir.exists();
    if had_volume {
        std::fs::rename(&server_dir, &old)?;
    }
    if let Err(err) = std::fs::rename(&staging, &server_dir) {
        if had_volume {
            let _ = std::fs::rename(&old, &server_dir);
        }
        return Err(ApiError::internal(format!(
            "unable to swap restored files: {err}"
        )));
    }
    let _ = std::fs::remove_dir_all(&old);

    // Recreate metadata and ensure the container still points at this volume.
    state.store.upsert(config.clone());
    crate::docker::ensure_container(&state.docker, &server_dir, &config).await?;
    entry.invalidate_disk();
    entry.console.push("[blooming] backup restored".into());

    if was_running {
        runtime::start(state, &entry).await?;
    }
    Ok(())
}

fn extract(archive: &Path, destination: &Path) -> ApiResult<()> {
    let file = File::open(archive)?;
    let decoder = GzDecoder::new(file);
    let mut tar = tar::Archive::new(decoder);
    for entry in tar.entries()? {
        let mut entry = entry?;
        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            continue;
        }
        let path = entry.path()?.to_string_lossy().to_string();
        let relative = normalize_member(&path)
            .ok_or_else(|| ApiError::bad_request(format!("unsafe path in archive: {path}")))?;
        if relative.is_empty() {
            continue;
        }
        let target = destination.join(&relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if entry_type.is_dir() {
            std::fs::create_dir_all(&target)?;
            continue;
        }
        let mut output = File::create(&target)?;
        let mut buffer = Vec::new();
        entry.read_to_end(&mut buffer)?;
        output.write_all(&buffer)?;
    }
    Ok(())
}

fn normalize_member(name: &str) -> Option<String> {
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

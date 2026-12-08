use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::Serialize;
use walkdir::WalkDir;

use crate::error::ApiError;
use crate::state::ServerConfig;

pub const MAX_TEXT_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct FileEntry {
    pub name: String,
    pub size: u64,
    pub directory: bool,
    pub mode: String,
    pub modified_at: String,
    pub mimetype: String,
}

#[derive(Debug)]
pub enum FileError {
    BadPath(String),
    Denied(String),
    NotFound(String),
    Conflict(String),
    TooLarge,
    Io(std::io::Error),
    Other(String),
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileError::BadPath(p) => write!(f, "invalid path: {p}"),
            FileError::Denied(p) => write!(f, "path is blocked by the egg file denylist: {p}"),
            FileError::NotFound(p) => write!(f, "path not found: {p}"),
            FileError::Conflict(p) => write!(f, "path already exists: {p}"),
            FileError::TooLarge => write!(
                f,
                "file exceeds the {} MiB text limit",
                MAX_TEXT_BYTES / 1024 / 1024
            ),
            FileError::Io(err) => write!(f, "{err}"),
            FileError::Other(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for FileError {}

impl From<std::io::Error> for FileError {
    fn from(err: std::io::Error) -> Self {
        match err.kind() {
            std::io::ErrorKind::NotFound => FileError::NotFound(err.to_string()),
            std::io::ErrorKind::AlreadyExists => FileError::Conflict(err.to_string()),
            std::io::ErrorKind::PermissionDenied => FileError::Other("permission denied".into()),
            _ => FileError::Io(err),
        }
    }
}

impl From<FileError> for ApiError {
    fn from(err: FileError) -> Self {
        match err {
            FileError::BadPath(_) => ApiError::bad_request(err.to_string()),
            FileError::Denied(_) => ApiError::forbidden_denylist(err.to_string()),
            FileError::NotFound(_) => ApiError::not_found(err.to_string()),
            FileError::Conflict(_) => ApiError::conflict(err.to_string()),
            FileError::TooLarge => ApiError::bad_request(err.to_string()),
            FileError::Io(_) | FileError::Other(_) => ApiError::internal(err.to_string()),
        }
    }
}

pub type FileResult<T> = Result<T, FileError>;

/// Normalise a user supplied path and verify it stays inside `root`.
/// Rejects traversal, absolute paths, symlink escapes and internal state.
pub fn resolve(root: &Path, requested: &str) -> FileResult<PathBuf> {
    if requested.contains('\0') {
        return Err(FileError::BadPath("path contains a null byte".into()));
    }
    fs::create_dir_all(root)?;
    let root = root.canonicalize()?;

    let relative = requested.trim_start_matches('/');
    let mut clean = PathBuf::new();
    for component in Path::new(relative).components() {
        match component {
            Component::Normal(part) => {
                let part = part.to_string_lossy();
                if part == ".blooming" {
                    return Err(FileError::Denied(".blooming".into()));
                }
                clean.push(part.as_ref());
            }
            Component::CurDir => {}
            _ => return Err(FileError::BadPath(requested.to_string())),
        }
    }

    let candidate = root.join(&clean);
    if candidate.exists() {
        let canonical = candidate.canonicalize()?;
        if !canonical.starts_with(&root) {
            return Err(FileError::BadPath(requested.to_string()));
        }
        return Ok(canonical);
    }

    let parent = candidate
        .parent()
        .ok_or_else(|| FileError::BadPath(requested.to_string()))?;
    let parent = parent
        .canonicalize()
        .map_err(|_| FileError::NotFound(format!("parent directory of {requested}")))?;
    if !parent.starts_with(&root) {
        return Err(FileError::BadPath(requested.to_string()));
    }
    match candidate.file_name() {
        Some(name) => Ok(parent.join(name)),
        None => Err(FileError::BadPath(requested.to_string())),
    }
}

/// Enforce the egg's file denylist against a normalised relative path.
pub fn check_denylist(config: &ServerConfig, relative: &str) -> FileResult<()> {
    let path = relative.trim_start_matches('/');
    for denied in &config.egg.file_denylist {
        let denied = denied.trim_start_matches('/');
        if denied.is_empty() {
            continue;
        }
        if path == denied || path.starts_with(&format!("{denied}/")) {
            return Err(FileError::Denied(path.to_string()));
        }
    }
    Ok(())
}

fn relative_to(root: &Path, path: &Path) -> FileResult<String> {
    let rel = path.strip_prefix(root).unwrap_or(path);
    Ok(rel.to_string_lossy().replace('\\', "/"))
}

fn mode_string(meta: &fs::Metadata) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        format!("{:03o}", meta.permissions().mode() & 0o777)
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        "644".to_string()
    }
}

pub fn list(root: &Path, requested: &str) -> FileResult<Vec<FileEntry>> {
    let dir = resolve(root, requested)?;
    let root = root.canonicalize()?;
    if !dir.is_dir() {
        return Err(FileError::Other("path is not a directory".into()));
    }
    let mut entries = Vec::new();
    for item in fs::read_dir(&dir)? {
        let item = item?;
        let name = item.file_name().to_string_lossy().to_string();
        if name == ".blooming" {
            continue;
        }
        let metadata = item.metadata()?;
        let path = item.path();
        let modified = metadata
            .modified()
            .ok()
            .map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339())
            .unwrap_or_default();
        let directory = metadata.is_dir();
        let _ = &root;
        entries.push(FileEntry {
            mimetype: if directory {
                "inode/directory".into()
            } else {
                guess_mime(&name)
            },
            name,
            size: if directory { 0 } else { metadata.len() },
            directory,
            mode: mode_string(&metadata),
            modified_at: modified,
        });
        let _ = path;
    }
    entries.sort_by(|a, b| match (a.directory, b.directory) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
    });
    Ok(entries)
}

pub fn read_text(root: &Path, requested: &str, config: &ServerConfig) -> FileResult<String> {
    let path = resolve(root, requested)?;
    let relative = relative_to(&root.canonicalize()?, &path)?;
    check_denylist(config, &relative)?;
    let meta = fs::metadata(&path).map_err(|_| FileError::NotFound(requested.to_string()))?;
    if meta.is_dir() {
        return Err(FileError::Other("path is a directory".into()));
    }
    if meta.len() > MAX_TEXT_BYTES {
        return Err(FileError::TooLarge);
    }
    let mut file = File::open(&path)?;
    let mut buffer = Vec::with_capacity(meta.len() as usize);
    file.read_to_end(&mut buffer)?;
    String::from_utf8(buffer).map_err(|_| FileError::Other("file is not valid UTF-8".into()))
}

pub fn write_text(
    root: &Path,
    requested: &str,
    content: &str,
    config: &ServerConfig,
) -> FileResult<()> {
    let path = resolve(root, requested)?;
    let relative = relative_to(&root.canonicalize()?, &path)?;
    check_denylist(config, &relative)?;
    if path.is_dir() {
        return Err(FileError::Other("path is a directory".into()));
    }
    if content.len() as u64 > MAX_TEXT_BYTES {
        return Err(FileError::TooLarge);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, content)?;
    Ok(())
}

pub fn mkdir(
    root: &Path,
    requested_path: &str,
    name: &str,
    config: &ServerConfig,
) -> FileResult<()> {
    validate_name(name)?;
    let base = resolve(root, requested_path)?;
    if !base.is_dir() {
        return Err(FileError::Other("parent path is not a directory".into()));
    }
    let target = base.join(name);
    let relative = relative_to(&root.canonicalize()?, &target)?;
    check_denylist(config, &relative)?;
    if target.exists() {
        return Err(FileError::Conflict(relative));
    }
    fs::create_dir(&target)?;
    Ok(())
}

pub fn rename(root: &Path, from: &str, to: &str, config: &ServerConfig) -> FileResult<()> {
    let source = resolve(root, from)?;
    if !source.exists() {
        return Err(FileError::NotFound(from.to_string()));
    }
    let target = resolve(root, to)?;
    let canonical_root = root.canonicalize()?;
    check_denylist(config, &relative_to(&canonical_root, &source)?)?;
    check_denylist(config, &relative_to(&canonical_root, &target)?)?;
    if target.exists() {
        return Err(FileError::Conflict(to.to_string()));
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::rename(&source, &target)?;
    Ok(())
}

pub fn delete(root: &Path, files: &[String], config: &ServerConfig) -> FileResult<()> {
    let canonical_root = root.canonicalize()?;
    if files.is_empty() {
        return Err(FileError::BadPath("no files selected".into()));
    }
    for requested in files {
        let path = resolve(root, requested)?;
        let relative = relative_to(&canonical_root, &path)?;
        if relative.is_empty() || path == canonical_root {
            return Err(FileError::BadPath(
                "refusing to delete the server root".into(),
            ));
        }
        check_denylist(config, &relative)?;
        if path.is_dir() {
            fs::remove_dir_all(&path)?;
        } else if path.exists() {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

pub fn chmod(root: &Path, requested: &str, mode: &str, config: &ServerConfig) -> FileResult<()> {
    let path = resolve(root, requested)?;
    check_denylist(config, &relative_to(&root.canonicalize()?, &path)?)?;
    let cleaned = mode.trim().trim_start_matches("0o");
    let value = u32::from_str_radix(cleaned, 8)
        .map_err(|_| FileError::BadPath(format!("invalid octal mode {mode}")))?;
    if value > 0o7777 {
        return Err(FileError::BadPath(format!("invalid octal mode {mode}")));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(value))?;
    }
    #[cfg(not(unix))]
    let _ = (path, value);
    Ok(())
}

fn validate_name(name: &str) -> FileResult<()> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
    {
        return Err(FileError::BadPath(name.to_string()));
    }
    Ok(())
}

fn validate_archive_name(name: &str) -> FileResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
        || trimmed == "."
        || trimmed == ".."
    {
        return Err(FileError::BadPath(name.to_string()));
    }
    Ok(trimmed.to_string())
}

pub fn compress(
    root: &Path,
    files: &[String],
    name: &str,
    config: &ServerConfig,
) -> FileResult<()> {
    let name = validate_archive_name(name)?;
    if files.is_empty() {
        return Err(FileError::BadPath("no files selected".into()));
    }
    let canonical_root = root.canonicalize()?;
    let mut sources = Vec::new();
    for requested in files {
        let path = resolve(root, requested)?;
        let relative = relative_to(&canonical_root, &path)?;
        if relative.is_empty() {
            return Err(FileError::BadPath("cannot archive the server root".into()));
        }
        check_denylist(config, &relative)?;
        sources.push((path, relative));
    }

    let destination = resolve(root, &name)?;
    if destination.exists() {
        return Err(FileError::Conflict(name));
    }

    if name.to_lowercase().ends_with(".zip") {
        compress_zip(&canonical_root, &sources, &destination)?;
    } else if name.to_lowercase().ends_with(".tar") {
        compress_tar(&canonical_root, &sources, &destination, false)?;
    } else {
        compress_tar(&canonical_root, &sources, &destination, true)?;
    }
    Ok(())
}

fn compress_tar(
    _root: &Path,
    sources: &[(PathBuf, String)],
    destination: &Path,
    gzip: bool,
) -> FileResult<()> {
    let file = File::create(destination)?;
    if gzip {
        let encoder = GzEncoder::new(file, Compression::default());
        let mut builder = tar::Builder::new(encoder);
        append_sources(&mut builder, sources)?;
        let encoder = builder.into_inner()?;
        encoder.finish()?;
    } else {
        let mut builder = tar::Builder::new(file);
        append_sources(&mut builder, sources)?;
        builder.finish()?;
    }
    Ok(())
}

fn append_sources<W: Write>(
    builder: &mut tar::Builder<W>,
    sources: &[(PathBuf, String)],
) -> FileResult<()> {
    for (path, relative) in sources {
        if path.is_dir() {
            for entry in WalkDir::new(path)
                .follow_links(false)
                .into_iter()
                .filter_map(Result::ok)
            {
                if !entry.file_type().is_file() {
                    continue;
                }
                let sub = entry.path().strip_prefix(path).unwrap_or(entry.path());
                let archive_name = format!(
                    "{}/{}",
                    relative.trim_end_matches('/'),
                    sub.to_string_lossy()
                );
                builder.append_path_with_name(entry.path(), archive_name)?;
            }
        } else if path.is_file() {
            builder.append_path_with_name(path, relative)?;
        }
    }
    Ok(())
}

fn compress_zip(_root: &Path, sources: &[(PathBuf, String)], destination: &Path) -> FileResult<()> {
    let file = File::create(destination)?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o644);
    for (path, relative) in sources {
        if path.is_dir() {
            for entry in WalkDir::new(path)
                .follow_links(false)
                .into_iter()
                .filter_map(Result::ok)
            {
                if !entry.file_type().is_file() {
                    continue;
                }
                let sub = entry.path().strip_prefix(path).unwrap_or(entry.path());
                let archive_name = format!(
                    "{}/{}",
                    relative.trim_end_matches('/'),
                    sub.to_string_lossy()
                );
                zip.start_file(archive_name.replace('\\', "/"), options)
                    .map_err(|err| FileError::Other(format!("zip error: {err}")))?;
                let mut input = File::open(entry.path())?;
                std::io::copy(&mut input, &mut zip)?;
            }
        } else if path.is_file() {
            zip.start_file(relative.as_str(), options)
                .map_err(|err| FileError::Other(format!("zip error: {err}")))?;
            let mut input = File::open(path)?;
            std::io::copy(&mut input, &mut zip)?;
        }
    }
    zip.finish()
        .map_err(|err| FileError::Other(format!("zip error: {err}")))?;
    Ok(())
}

pub fn decompress(
    root: &Path,
    archive: &str,
    destination: &str,
    config: &ServerConfig,
) -> FileResult<()> {
    let source = resolve(root, archive)?;
    let canonical_root = root.canonicalize()?;
    check_denylist(config, &relative_to(&canonical_root, &source)?)?;
    if !source.is_file() {
        return Err(FileError::NotFound(archive.to_string()));
    }
    let destination = resolve(root, destination)?;
    let destination_relative = relative_to(&canonical_root, &destination)?;
    check_denylist(config, &destination_relative)?;
    fs::create_dir_all(&destination)?;
    let destination = destination.canonicalize()?;
    if !destination.starts_with(&canonical_root) {
        return Err(FileError::BadPath(destination.display().to_string()));
    }

    let lower = archive.to_lowercase();
    if lower.ends_with(".zip") {
        extract_zip(&source, &destination, &canonical_root, config)?;
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") || lower.ends_with(".tar") {
        extract_tar(&source, &destination, &canonical_root, config)?;
    } else {
        return Err(FileError::BadPath(
            "only .zip, .tar, .tar.gz and .tgz archives are supported".into(),
        ));
    }
    Ok(())
}

fn extract_tar(
    source: &Path,
    destination: &Path,
    canonical_root: &Path,
    config: &ServerConfig,
) -> FileResult<()> {
    let file = File::open(source)?;
    let reader: Box<dyn Read> = if source.to_string_lossy().to_lowercase().ends_with(".tar") {
        Box::new(file)
    } else {
        Box::new(GzDecoder::new(file))
    };
    let mut archive = tar::Archive::new(reader);
    archive.set_overwrite(true);
    for entry in archive.entries()? {
        let mut entry = entry?;
        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            // Links can escape the volume; archives from game servers never need them.
            continue;
        }
        let path = entry.path()?.to_string_lossy().to_string();
        if path.is_empty() {
            continue;
        }
        if let Some(relative) = safe_member(&path) {
            if check_denylist(config, &relative).is_err() {
                continue;
            }
        } else {
            continue;
        }
        entry
            .unpack_in(destination)
            .map_err(|err| FileError::Other(format!("unable to extract {path}: {err}")))?;
    }
    if !destination.starts_with(canonical_root) {
        return Err(FileError::BadPath(destination.display().to_string()));
    }
    Ok(())
}

fn extract_zip(
    source: &Path,
    destination: &Path,
    canonical_root: &Path,
    config: &ServerConfig,
) -> FileResult<()> {
    let file = File::open(source)?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|err| FileError::Other(format!("invalid zip: {err}")))?;
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .map_err(|err| FileError::Other(err.to_string()))?;
        let Some(enclosed) = entry.enclosed_name() else {
            continue;
        };
        let relative = enclosed.to_string_lossy().replace('\\', "/");
        if relative.is_empty() || check_denylist(config, &relative).is_err() {
            continue;
        }
        let target = destination.join(&enclosed);
        if !target.starts_with(canonical_root) {
            continue;
        }
        if entry.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = File::create(&target)?;
        std::io::copy(&mut entry, &mut out)?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(mode & 0o777));
        }
    }
    Ok(())
}

/// Returns a safe relative member path, or None when the entry is absolute,
/// contains traversal, or otherwise cannot be trusted.
fn safe_member(name: &str) -> Option<String> {
    let normalized = name.replace('\\', "/");
    let normalized = normalized.trim_start_matches("./");
    if normalized.is_empty() || normalized.starts_with('/') {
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

pub fn dir_size(path: &Path) -> u64 {
    if !path.exists() {
        return 0;
    }
    WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter_map(|entry| entry.metadata().ok())
        .filter(|meta| meta.is_file())
        .map(|meta| meta.len())
        .sum()
}

pub fn set_private_dir(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(path) {
            let mut perms = meta.permissions();
            perms.set_mode(0o750);
            let _ = fs::set_permissions(path, perms);
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

pub fn guess_mime(name: &str) -> String {
    let extension = Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_lowercase();
    let mime = match extension.as_str() {
        "txt" | "log" | "md" => "text/plain",
        "json" => "application/json",
        "yml" | "yaml" => "application/yaml",
        "xml" => "application/xml",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "java" | "kt" | "rs" | "py" | "ts" | "sh" => "text/plain",
        "jar" => "application/java-archive",
        "zip" => "application/zip",
        "gz" | "tgz" => "application/gzip",
        "tar" => "application/x-tar",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "mp4" => "video/mp4",
        "properties" | "conf" | "cfg" | "ini" | "toml" => "text/plain",
        _ => "application/octet-stream",
    };
    mime.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> ServerConfig {
        ServerConfig {
            uuid: "00000000-0000-0000-0000-000000000001".into(),
            uuid_short: "aaaaaaaa".into(),
            name: "test".into(),
            suspended: false,
            image: "alpine".into(),
            startup: "true".into(),
            environment: Default::default(),
            limits: Default::default(),
            allocations: Vec::new(),
            backup_limit: 3,
            egg: Default::default(),
        }
    }

    #[test]
    fn rejects_traversal() {
        let dir = tempfile::tempdir().unwrap();
        assert!(resolve(dir.path(), "../etc/passwd").is_err());
        assert!(resolve(dir.path(), "/../../etc/passwd").is_err());
        assert!(resolve(dir.path(), ".blooming/config.json").is_err());
        std::fs::create_dir_all(dir.path().join("world")).unwrap();
        assert!(resolve(dir.path(), "world/level.dat").is_ok());
    }

    #[test]
    fn denylist_blocks_prefixes() {
        let mut cfg = config();
        cfg.egg.file_denylist = vec!["server.jar".into()];
        assert!(check_denylist(&cfg, "server.jar").is_err());
        assert!(check_denylist(&cfg, "/server.jar").is_err());
        assert!(check_denylist(&cfg, "plugins/server.jar").is_ok());
    }

    #[test]
    fn archives_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("world")).unwrap();
        std::fs::write(root.join("world/level.dat"), b"seed").unwrap();
        std::fs::write(root.join("server.properties"), b"motd=hi").unwrap();
        let cfg = config();
        compress(
            root,
            &["/world".into(), "/server.properties".into()],
            "backup.tar.gz",
            &cfg,
        )
        .unwrap();
        assert!(root.join("backup.tar.gz").exists());
        std::fs::remove_dir_all(root.join("world")).unwrap();
        std::fs::remove_file(root.join("server.properties")).unwrap();
        decompress(root, "/backup.tar.gz", "/", &cfg).unwrap();
        assert_eq!(
            std::fs::read(root.join("world/level.dat")).unwrap(),
            b"seed"
        );
        assert_eq!(
            std::fs::read(root.join("server.properties")).unwrap(),
            b"motd=hi"
        );
    }
}

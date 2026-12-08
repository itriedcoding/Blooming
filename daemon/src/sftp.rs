use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use russh::server::{Auth, Msg, Server, Session};
use russh_sftp::protocol::{
    Attrs, Data, File as SftpFile, FileAttributes, Handle, Name, OpenFlags, Status, StatusCode,
};
use russh_sftp::server::{Handler, StatusReply};

use crate::files;
use crate::state::AppState;

pub struct SftpServer {
    state: AppState,
}

impl Server for SftpServer {
    type Handler = SftpSession;

    fn new_client(&mut self, peer: Option<SocketAddr>) -> Self::Handler {
        SftpSession {
            state: self.state.clone(),
            peer,
            root: None,
            denylist: Vec::new(),
            channels: HashMap::new(),
        }
    }
}

pub struct SftpSession {
    state: AppState,
    peer: Option<SocketAddr>,
    root: Option<PathBuf>,
    denylist: Vec<String>,
    channels: HashMap<u32, russh::Channel<Msg>>,
}

impl russh::server::Handler for SftpSession {
    type Error = anyhow::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        if user.len() != 8 || !user.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Ok(Auth::Reject {
                proceed_with_methods: None,
            });
        }
        let Some(server_uuid) = self.state.panel.authenticate_sftp(user, password).await else {
            tracing::info!(peer = ?self.peer, username = %user, "SFTP authentication rejected");
            return Ok(Auth::Reject {
                proceed_with_methods: None,
            });
        };
        let Some(entry) = self.state.store.get(&server_uuid) else {
            return Ok(Auth::Reject {
                proceed_with_methods: None,
            });
        };
        let config = entry.config();
        if config.uuid_short != user {
            return Ok(Auth::Reject {
                proceed_with_methods: None,
            });
        }
        self.root = Some(self.state.server_dir(&server_uuid));
        self.denylist = config.egg.file_denylist.clone();
        tracing::info!(peer = ?self.peer, username = %user, server = %server_uuid, "SFTP session authenticated");
        Ok(Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        channel: russh::Channel<Msg>,
        _session: &mut Session,
    ) -> Result<bool, Self::Error> {
        self.channels.insert(u32::from(channel.id()), channel);
        Ok(true)
    }

    async fn subsystem_request(
        &mut self,
        channel_id: russh::ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if name != "sftp" {
            session.channel_failure(channel_id)?;
            return Ok(());
        }
        let Some(channel) = self.channels.remove(&u32::from(channel_id)) else {
            session.channel_failure(channel_id)?;
            return Ok(());
        };
        let Some(root) = self.root.clone() else {
            session.channel_failure(channel_id)?;
            return Ok(());
        };
        session.channel_success(channel_id)?;
        let handler = SftpFs::new(root, self.denylist.clone());
        russh_sftp::server::run(channel.into_stream(), handler).await;
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: russh::ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_failure(channel)?;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: russh::ChannelId,
        _data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_failure(channel)?;
        Ok(())
    }
}

pub async fn serve(state: AppState) -> anyhow::Result<()> {
    let bind = state.config.sftp_bind.clone();
    let key = load_host_key(&state.config)?;
    let config = Arc::new(russh::server::Config {
        keys: vec![key],
        inactivity_timeout: Some(Duration::from_secs(3600)),
        auth_rejection_time: Duration::from_secs(1),
        max_auth_attempts: 6,
        ..Default::default()
    });
    let mut server = SftpServer { state };
    tracing::info!(bind = %bind, "SFTP server listening");
    server.run_on_address(config, bind).await?;
    Ok(())
}

fn load_host_key(config: &crate::config::Config) -> anyhow::Result<russh::keys::PrivateKey> {
    let path = config.sftp_host_key_path();
    if path.exists() {
        return russh::keys::load_secret_key(&path, None)
            .map_err(|err| anyhow::anyhow!("unable to load SFTP host key: {err}"));
    }
    let key =
        russh::keys::PrivateKey::random(&mut rand::thread_rng(), russh::keys::Algorithm::Ed25519)
            .map_err(|err| anyhow::anyhow!("unable to generate SFTP host key: {err}"))?;
    let pem = key
        .to_openssh(russh::keys::ssh_encoding::LineEnding::LF)
        .map_err(|err| anyhow::anyhow!("unable to encode SFTP host key: {err}"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, pem.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(key)
}

// ---------------------------------------------------------------------------
// SFTP filesystem
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct SftpError(StatusCode);

impl From<std::io::Error> for SftpError {
    fn from(err: std::io::Error) -> Self {
        match err.kind() {
            std::io::ErrorKind::NotFound => SftpError(StatusCode::NoSuchFile),
            std::io::ErrorKind::PermissionDenied => SftpError(StatusCode::PermissionDenied),
            std::io::ErrorKind::AlreadyExists => SftpError(StatusCode::Failure),
            _ => SftpError(StatusCode::Failure),
        }
    }
}

impl From<SftpError> for StatusReply {
    fn from(err: SftpError) -> Self {
        StatusReply::new(err.0)
    }
}

enum HandleKind {
    File { file: std::fs::File, path: PathBuf },
    Dir(Vec<SftpFile>),
}

struct SftpFs {
    root: PathBuf,
    denylist: Vec<String>,
    handles: HashMap<String, HandleKind>,
    next: u64,
}

impl SftpFs {
    fn new(root: PathBuf, denylist: Vec<String>) -> Self {
        Self {
            root,
            denylist,
            handles: HashMap::new(),
            next: 1,
        }
    }

    fn denied(&self, relative: &str) -> bool {
        let path = relative.trim_start_matches('/');
        self.denylist.iter().any(|denied| {
            let denied = denied.trim_start_matches('/');
            !denied.is_empty() && (path == denied || path.starts_with(&format!("{denied}/")))
        })
    }

    fn resolve(&self, requested: &str) -> Result<PathBuf, SftpError> {
        let joined = if requested.is_empty() {
            "/".to_string()
        } else if requested.starts_with('/') {
            requested.to_string()
        } else {
            format!("/{requested}")
        };
        let path = files::resolve(&self.root, &joined)
            .map_err(|_| SftpError(StatusCode::PermissionDenied))?;
        let relative = path
            .strip_prefix(&self.root)
            .unwrap_or(&path)
            .to_string_lossy()
            .to_string();
        if self.denied(&relative) {
            return Err(SftpError(StatusCode::PermissionDenied));
        }
        Ok(path)
    }

    fn handle_name(&mut self) -> String {
        let name = format!("h{}", self.next);
        self.next += 1;
        name
    }
}

fn ok(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: "Ok".into(),
        language_tag: "en-US".into(),
    }
}

fn attrs_for(metadata: &std::fs::Metadata) -> FileAttributes {
    let mut attrs = FileAttributes {
        size: Some(metadata.len()),
        ..Default::default()
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        attrs.permissions = Some(metadata.permissions().mode());
    }
    attrs.mtime = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs() as u32);
    attrs.set_dir(metadata.is_dir());
    attrs.set_regular(metadata.is_file());
    attrs.set_symlink(metadata.file_type().is_symlink());
    attrs
}

fn longname(name: &str, attrs: &FileAttributes) -> String {
    let kind = if attrs.is_dir() {
        "drwxr-xr-x"
    } else if attrs.is_symlink() {
        "lrwxrwxrwx"
    } else {
        "-rw-r--r--"
    };
    format!(
        "{kind}    1 blooming blooming {:>12} {}",
        attrs.size.unwrap_or(0),
        name
    )
}

fn sftp_file(name: String, metadata: &std::fs::Metadata) -> SftpFile {
    let attrs = attrs_for(metadata);
    let long = longname(&name, &attrs);
    SftpFile {
        filename: name,
        longname: long,
        attrs,
    }
}

impl Handler for SftpFs {
    type Error = SftpError;

    fn unimplemented(&self) -> Self::Error {
        SftpError(StatusCode::OpUnsupported)
    }

    async fn open(
        &mut self,
        id: u32,
        filename: String,
        pflags: OpenFlags,
        _attrs: FileAttributes,
    ) -> Result<Handle, Self::Error> {
        let path = self.resolve(&filename)?;
        let mut options = std::fs::OpenOptions::new();
        options
            .read(pflags.contains(OpenFlags::READ))
            .write(pflags.contains(OpenFlags::WRITE) || pflags.contains(OpenFlags::APPEND))
            .append(pflags.contains(OpenFlags::APPEND))
            .create(pflags.contains(OpenFlags::CREATE))
            .truncate(pflags.contains(OpenFlags::TRUNCATE));
        let file = options.open(&path)?;
        let handle = self.handle_name();
        self.handles
            .insert(handle.clone(), HandleKind::File { file, path });
        Ok(Handle { id, handle })
    }

    async fn close(&mut self, id: u32, handle: String) -> Result<Status, Self::Error> {
        let _ = self.handles.remove(&handle);
        Ok(ok(id))
    }

    async fn read(
        &mut self,
        id: u32,
        handle: String,
        offset: u64,
        len: u32,
    ) -> Result<Data, Self::Error> {
        let Some(HandleKind::File { file, .. }) = self.handles.get_mut(&handle) else {
            return Err(SftpError(StatusCode::Failure));
        };
        file.seek(SeekFrom::Start(offset))?;
        let mut buffer = vec![0u8; len.min(262_144) as usize];
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Err(SftpError(StatusCode::Eof));
        }
        buffer.truncate(read);
        Ok(Data { id, data: buffer })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: String,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, Self::Error> {
        let Some(HandleKind::File { file, .. }) = self.handles.get_mut(&handle) else {
            return Err(SftpError(StatusCode::Failure));
        };
        file.seek(SeekFrom::Start(offset))?;
        file.write_all(&data)?;
        Ok(ok(id))
    }

    async fn lstat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        let target = self.resolve(&path)?;
        let metadata = std::fs::symlink_metadata(&target)?;
        Ok(Attrs {
            id,
            attrs: attrs_for(&metadata),
        })
    }

    async fn stat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        let target = self.resolve(&path)?;
        let metadata = std::fs::metadata(&target)?;
        Ok(Attrs {
            id,
            attrs: attrs_for(&metadata),
        })
    }

    async fn fstat(&mut self, id: u32, handle: String) -> Result<Attrs, Self::Error> {
        let attrs = match self.handles.get(&handle) {
            Some(HandleKind::File { file, .. }) => attrs_for(&file.metadata()?),
            Some(HandleKind::Dir(_)) => {
                let mut attrs = FileAttributes::default();
                attrs.set_dir(true);
                attrs
            }
            None => return Err(SftpError(StatusCode::Failure)),
        };
        Ok(Attrs { id, attrs })
    }

    async fn setstat(
        &mut self,
        id: u32,
        path: String,
        attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        let target = self.resolve(&path)?;
        #[cfg(unix)]
        if let Some(mode) = attrs.permissions {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode & 0o7777))?;
        }
        if let Some(size) = attrs.size {
            std::fs::OpenOptions::new()
                .write(true)
                .open(&target)?
                .set_len(size)?;
        }
        Ok(ok(id))
    }

    async fn fsetstat(
        &mut self,
        id: u32,
        handle: String,
        attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        #[cfg(unix)]
        if let Some(mode) = attrs.permissions {
            if let Some(HandleKind::File { path, .. }) = self.handles.get(&handle) {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode & 0o7777))?;
            }
        }
        if let Some(size) = attrs.size {
            if let Some(HandleKind::File { file, .. }) = self.handles.get_mut(&handle) {
                file.set_len(size)?;
            }
        }
        Ok(ok(id))
    }

    async fn opendir(&mut self, id: u32, path: String) -> Result<Handle, Self::Error> {
        let target = self.resolve(&path)?;
        if !target.is_dir() {
            return Err(SftpError(StatusCode::Failure));
        }
        let mut entries = Vec::new();
        let metadata = std::fs::metadata(&target)?;
        entries.push(sftp_file(".".into(), &metadata));
        for item in std::fs::read_dir(&target)? {
            let item = item?;
            let name = item.file_name().to_string_lossy().to_string();
            if name == ".blooming" {
                continue;
            }
            let item_path = item.path();
            let relative = item_path
                .strip_prefix(&self.root)
                .unwrap_or(&item_path)
                .to_string_lossy()
                .to_string();
            if self.denied(&relative) {
                continue;
            }
            if let Ok(metadata) = item.metadata() {
                entries.push(sftp_file(name, &metadata));
            }
        }
        let handle = self.handle_name();
        self.handles
            .insert(handle.clone(), HandleKind::Dir(entries));
        Ok(Handle { id, handle })
    }

    async fn readdir(&mut self, id: u32, handle: String) -> Result<Name, Self::Error> {
        match self.handles.remove(&handle) {
            Some(HandleKind::Dir(entries)) => Ok(Name { id, files: entries }),
            _ => Err(SftpError(StatusCode::Failure)),
        }
    }

    async fn remove(&mut self, id: u32, filename: String) -> Result<Status, Self::Error> {
        let target = self.resolve(&filename)?;
        if target.is_dir() {
            return Err(SftpError(StatusCode::Failure));
        }
        std::fs::remove_file(&target)?;
        Ok(ok(id))
    }

    async fn mkdir(
        &mut self,
        id: u32,
        path: String,
        _attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        let target = self.resolve(&path)?;
        std::fs::create_dir(&target)?;
        Ok(ok(id))
    }

    async fn rmdir(&mut self, id: u32, path: String) -> Result<Status, Self::Error> {
        let target = self.resolve(&path)?;
        std::fs::remove_dir(&target)?;
        Ok(ok(id))
    }

    async fn realpath(&mut self, id: u32, path: String) -> Result<Name, Self::Error> {
        let target = self.resolve(&path)?;
        let relative = target
            .strip_prefix(&self.root)
            .unwrap_or(Path::new(""))
            .to_string_lossy()
            .to_string();
        let display = if relative.is_empty() {
            "/".to_string()
        } else {
            format!("/{relative}")
        };
        Ok(Name {
            id,
            files: vec![SftpFile::dummy(display)],
        })
    }

    async fn rename(
        &mut self,
        id: u32,
        oldpath: String,
        newpath: String,
    ) -> Result<Status, Self::Error> {
        let from = self.resolve(&oldpath)?;
        let to = self.resolve(&newpath)?;
        std::fs::rename(from, to)?;
        Ok(ok(id))
    }

    async fn readlink(&mut self, _id: u32, _path: String) -> Result<Name, Self::Error> {
        Err(SftpError(StatusCode::OpUnsupported))
    }

    async fn symlink(
        &mut self,
        _id: u32,
        _linkpath: String,
        _targetpath: String,
    ) -> Result<Status, Self::Error> {
        // Symlinks can escape the volume; SFTP clients cannot create them.
        Err(SftpError(StatusCode::PermissionDenied))
    }

    async fn extended(
        &mut self,
        _id: u32,
        _request: String,
        _data: Vec<u8>,
    ) -> Result<russh_sftp::protocol::Packet, Self::Error> {
        Err(SftpError(StatusCode::OpUnsupported))
    }
}

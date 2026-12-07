//! Protocol-agnostic file operations.
//!
//! Every backend (FTP, SFTP, WebDAV, SMB) implements [`Proto`]. The UI adapts
//! to [`Capabilities`], so a backend that cannot resume uploads simply never
//! offers the option.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use crate::throttle::Throttle;

use async_trait::async_trait;

/// Which wire protocol a session speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProtoKind {
    Ftp,
    Ftps,
    Sftp,
    Webdav,
    Smb,
    S3,
}

/// One directory entry.
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    /// Path relative to the session root; adapters normalize (no `..` escape).
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// Unix permission bits when the protocol exposes them (SFTP), else 0.
    pub mode: u32,
    pub is_symlink: bool,
}

/// What the connected backend supports. The UI greys out what is false.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub resume_download: bool,
    pub resume_upload: bool,
    pub mkdir: bool,
    pub remove: bool,
    pub rename: bool,
    pub symlinks: bool,
    pub set_mode: bool,
    pub server_side_search: bool,
    pub locks: bool,
}

#[derive(Debug, Clone)]
pub struct TransferOpts {
    /// Attempt resume when the backend supports it.
    pub resume: bool,
    /// Verify with a checksum after transfer when supported.
    pub verify: bool,
    /// Per-transfer speed cap in bytes/sec (None = unlimited).
    pub limit: Option<u64>,
    /// Shared app-wide cap applied on top of `limit`.
    pub global: Option<Arc<Throttle>>,
}

impl Default for TransferOpts {
    fn default() -> Self {
        Self {
            resume: true,
            verify: false,
            limit: None,
            global: None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ProtoError {
    #[error("authentication failed: {0}")]
    Auth(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("permission denied: {0}")]
    Denied(String),
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("operation unsupported by this backend: {0}")]
    Unsupported(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, ProtoError>;

#[async_trait]
pub trait Proto: Send + Sync {
    fn kind(&self) -> ProtoKind;

    /// Static capability matrix for this protocol.
    fn capabilities(&self) -> Capabilities;

    /// List one directory.
    async fn list(&self, dir: &Path) -> Result<Vec<Entry>>;

    async fn stat(&self, path: &Path) -> Result<Entry>;

    async fn mkdir(&self, dir: &Path) -> Result<()>;

    async fn remove(&self, path: &Path) -> Result<()>;

    async fn rename(&self, from: &Path, to: &Path) -> Result<()>;

    /// Change permission bits (POSIX mode). Backends without a wire-level
    /// equivalent (WebDAV, SMB) keep the trait default: Unsupported.
    async fn set_mode(&self, path: &Path, mode: u32) -> Result<()> {
        let _ = (path, mode);
        Err(ProtoError::Unsupported("chmod".into()))
    }

    /// Read up to `len` bytes starting at `offset` (quick-look previews,
    /// ranged verification). Backends without ranged reads keep the
    /// default: Unsupported.
    async fn read_range(&self, path: &Path, offset: u64, len: u64) -> Result<Vec<u8>> {
        let _ = (path, offset, len);
        Err(ProtoError::Unsupported("read_range".into()))
    }

    /// Change owner/group. SFTP implements this where the server permits;
    /// other backends keep the default: Unsupported.
    async fn set_owner(&self, path: &Path, uid: Option<u32>, gid: Option<u32>) -> Result<()> {
        let _ = (path, uid, gid);
        Err(ProtoError::Unsupported("chown".into()))
    }

    /// Create a symbolic link at `linkpath` pointing at `target`. Backends
    /// without symlink support keep the default: Unsupported.
    async fn symlink(&self, target: &Path, linkpath: &Path) -> Result<()> {
        let _ = (target, linkpath);
        Err(ProtoError::Unsupported("symlink".into()))
    }

    /// Resolve a symbolic link to its stored target path.
    async fn readlink(&self, path: &Path) -> Result<PathBuf> {
        let _ = path;
        Err(ProtoError::Unsupported("readlink".into()))
    }

    /// Download `remote` into local `dest`, reporting progress through
    /// `on_bytes` (cumulative bytes transferred this call). Returns bytes.
    ///
    /// `on_bytes` is boxed and `'static` so adapters can move it into
    /// streaming bodies / spawned tasks (e.g. WebDAV upload streams).
    /// Returning `false` aborts the transfer (cancel/pause).
    async fn download_progress(
        &self,
        remote: &Path,
        dest: &Path,
        opts: &TransferOpts,
        on_bytes: Box<dyn FnMut(u64) -> bool + Send>,
    ) -> Result<u64>;

    /// Upload local `src` to `remote`, reporting progress through `on_bytes`.
    async fn upload_progress(
        &self,
        src: &Path,
        remote: &Path,
        opts: &TransferOpts,
        on_bytes: Box<dyn FnMut(u64) -> bool + Send>,
    ) -> Result<u64>;

    /// Download without progress reporting.
    async fn download(&self, remote: &Path, dest: &Path, opts: &TransferOpts) -> Result<u64> {
        self.download_progress(remote, dest, opts, Box::new(|_| true))
            .await
    }

    /// Upload without progress reporting.
    async fn upload(&self, src: &Path, remote: &Path, opts: &TransferOpts) -> Result<u64> {
        self.upload_progress(src, remote, opts, Box::new(|_| true))
            .await
    }
}

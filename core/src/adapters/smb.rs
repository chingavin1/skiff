//! SMB2/3 adapter — the `smb2` crate (pure Rust, NTLM, no sspi/pkcs1).
//!
//! Session model: one `SmbClient` + one connected share (`Tree`) per
//! session, behind a tokio mutex (the crate's methods take `&mut`). The
//! crate replays idempotent operations across reconnects on its own
//! (`auto_reconnect`), and only surfaces errors for operations whose
//! retry could duplicate an effect (delete/rename/create).
//!
//! Paths are share-relative, slash-separated; `.` (or `/`) is the share
//! root. SMB has no Unix permission bits or symlinks in this adapter's
//! view, so `Entry.mode` is 0 and `is_symlink` false.
//!
//! Transfers use the crate's streaming readers/writers:
//! - download: `FileReader::read_at(offset, len)` — offset reads give
//!   resume-for-free (start at the local partial file's size, after
//!   checking the remote didn't shrink).
//! - upload: `FileWriter::write_chunk` + `finish` — streaming, so memory
//!   stays flat. Upload resume is NOT advertised: the crate has resume
//!   writers (`open_file_writer_resume`) but version-checked resume is
//!   M3 material; a cancelled upload leaves a partial remote file.
//!
//! Cancellation follows the count_io convention: the progress callback
//! returning false aborts with `ErrorKind::BrokenPipe` ("transfer
//! cancelled") — never `Interrupted`, which tokio retries forever.

use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use async_trait::async_trait;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::Mutex;

use smb2::client::stream::{FileReader, FileWriter};
use smb2::pack::FileTime;
use smb2::{ClientConfig, Error, ErrorKind, SmbClient, Tree};

use crate::proto::{Capabilities, Entry, Proto, ProtoError, ProtoKind, Result, TransferOpts};
use crate::throttle::Throttle;

/// Chunk size for SMB reads/writes. The crate pipelines internally and may
/// lower this to the server's MaxReadSize; ours is the request budget.
const CHUNK: u64 = 256 * 1024;

/// Connection parameters for one SMB session.
pub struct SmbConfig {
    /// Server host (DNS name or IP).
    pub host: String,
    /// TCP port; 0 means the default 445.
    pub port: u16,
    /// Share name (without the `\\host\` UNC prefix), e.g. `Documents`.
    pub share: String,
    /// Account name. Empty + empty password logs in anonymously
    /// (null session); `Guest` sends an NTLMv2 guest login.
    pub username: String,
    /// Account password (empty for guest/anonymous).
    pub password: String,
    /// NTLM domain/workgroup; empty for local accounts.
    pub domain: String,
}

struct Session {
    client: SmbClient,
    tree: Tree,
}

pub struct SmbProto {
    session: Mutex<Session>,
}

/// Map an smb2 error onto the shared vocabulary. The crate classifies via
/// NTSTATUS; `Error::kind()` gives the protocol-level class.
fn map_err(e: Error) -> ProtoError {
    match e.kind() {
        ErrorKind::NotFound => ProtoError::NotFound(e.to_string()),
        ErrorKind::AccessDenied | ErrorKind::AuthRequired | ErrorKind::SigningRequired => {
            ProtoError::Denied(e.to_string())
        }
        _ => ProtoError::Protocol(e.to_string()),
    }
}

/// Session-relative path → share-relative wire path (slash-separated).
/// `.`/`/` (the root) maps to the empty string, which the crate accepts
/// for root listings.
fn wire_path(path: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(s) => parts.push(s.to_string_lossy().into_owned()),
            Component::ParentDir => parts.push("..".into()),
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    parts.join("/")
}

fn cancelled() -> ProtoError {
    ProtoError::Io(io::Error::new(
        io::ErrorKind::BrokenPipe,
        "transfer cancelled",
    ))
}

fn entry(name: String, path: PathBuf, is_dir: bool, size: u64, modified: FileTime) -> Entry {
    Entry {
        name,
        path,
        is_dir,
        size,
        modified: modified.to_system_time(),
        mode: 0,
        is_symlink: false,
    }
}

impl SmbProto {
    /// Connect, negotiate, sign in, and tree-connect to the share.
    pub async fn connect(config: &SmbConfig) -> Result<Self> {
        let port = if config.port == 0 { 445 } else { config.port };
        let mut cfg = ClientConfig::default();
        cfg.addr = format!("{}:{}", config.host, port);
        cfg.timeout = Duration::from_secs(30);
        cfg.username = config.username.clone();
        cfg.password = config.password.clone();
        cfg.domain = config.domain.clone();
        // Built-in resilience: dead sessions are re-dialed and re-authenticated
        // in place; idempotent operations are replayed across the reconnect.
        cfg.auto_reconnect = true;

        let mut client = SmbClient::connect(cfg).await.map_err(map_err)?;
        let tree = client
            .connect_share(&config.share)
            .await
            .map_err(map_err)?;
        Ok(Self {
            session: Mutex::new(Session { client, tree }),
        })
    }
}

#[async_trait]
impl Proto for SmbProto {
    fn kind(&self) -> ProtoKind {
        ProtoKind::Smb
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            resume_download: true,
            // Upload resume exists in the crate (open_file_writer_resume +
            // WriteCheckpoint) but needs version-checked semantics first — M3.
            resume_upload: false,
            ..Default::default()
        }
    }

    async fn list(&self, dir: &Path) -> Result<Vec<Entry>> {
        let mut sess = self.session.lock().await;
        let Session { client, tree } = &mut *sess;
        let wire = wire_path(dir);
        let entries = client
            .list_directory(tree, &wire)
            .await
            .map_err(map_err)?;
        let base = if wire.is_empty() {
            String::new()
        } else {
            format!("{wire}/")
        };
        Ok(entries
            .into_iter()
            .filter(|e| e.name != "." && e.name != "..")
            .map(|e| {
                let name = e.name.clone();
                let path = PathBuf::from(format!("{base}{name}"));
                entry(name, path, e.is_directory, e.size, e.modified)
            })
            .collect())
    }

    async fn stat(&self, path: &Path) -> Result<Entry> {
        let mut sess = self.session.lock().await;
        let Session { client, tree } = &mut *sess;
        let wire = wire_path(path);
        let info = client
            .stat(tree, &wire)
            .await
            .map_err(map_err)?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| wire.clone());
        Ok(entry(
            name,
            path.to_path_buf(),
            info.is_directory,
            info.size,
            info.modified,
        ))
    }

    async fn mkdir(&self, path: &Path) -> Result<()> {
        let mut sess = self.session.lock().await;
        let Session { client, tree } = &mut *sess;
        let wire = wire_path(path);
        match client.create_directory(tree, &wire).await {
            Ok(()) => Ok(()),
            // Idempotent, matching the WebDAV adapter's behaviour.
            Err(e) if matches!(e.kind(), ErrorKind::AlreadyExists) => Ok(()),
            Err(e) => Err(map_err(e)),
        }
    }

    async fn remove(&self, path: &Path) -> Result<()> {
        let mut sess = self.session.lock().await;
        let Session { client, tree } = &mut *sess;
        let wire = wire_path(path);
        // Directories need the directory-delete path; files the file one.
        let is_dir = match client.stat(tree, &wire).await {
            Ok(info) => info.is_directory,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound) => return Ok(()), // idempotent
            Err(e) => return Err(map_err(e)),
        };
        let res = if is_dir {
            let mut conn = client.connection_for(tree).map_err(map_err)?;
            tree.delete_directory(&mut conn, &wire).await
        } else {
            client.delete_file(tree, &wire).await
        };
        match res {
            Ok(()) => Ok(()),
            Err(e) if matches!(e.kind(), ErrorKind::NotFound) => Ok(()),
            Err(e) => Err(map_err(e)),
        }
    }

    async fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        let mut sess = self.session.lock().await;
        let Session { client, tree } = &mut *sess;
        let a = wire_path(from);
        let b = wire_path(to);
        client.rename(tree, &a, &b).await.map_err(map_err)
    }

    async fn read_range(&self, path: &Path, offset: u64, len: u64) -> Result<Vec<u8>> {
        let mut sess = self.session.lock().await;
        let Session { client, tree } = &mut *sess;
        let wire = wire_path(path);
        let reader: FileReader = client
            .open_file_reader(tree, &wire)
            .await
            .map_err(map_err)?;
        let mut data = reader.read_at(offset, len).await.map_err(map_err)?;
        data.truncate(len as usize);
        Ok(data)
    }

    async fn download_progress(
        &self,
        remote: &Path,
        local: &Path,
        opts: &TransferOpts,
        mut on_bytes: Box<dyn FnMut(u64) -> bool + Send>,
    ) -> Result<u64> {
        let mut sess = self.session.lock().await;
        let Session { client, tree } = &mut *sess;
        let wire = wire_path(remote);
        let throttle = Throttle::chain(opts.limit.map(Throttle::new), opts.global.clone());

        // Resume: start at the local partial file's size — but only if the
        // remote is at least that big (a shrunk remote means the partial is
        // stale; restart from zero).
        let mut start = 0u64;
        if opts.resume {
            start = tokio::fs::metadata(local).await.map(|m| m.len()).unwrap_or(0);
        }
        let mut file = tokio::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(start == 0)
            .open(local)
            .await?;

        let reader: FileReader = client
            .open_file_reader(tree, &wire)
            .await
            .map_err(map_err)?;
        if start > reader.size() {
            // Stale partial: truncate and restart.
            file.set_len(0).await?;
            start = 0;
        }

        let mut offset = start;
        // Seek to the resume point: write_all continues from the file
        // position, and OpenOptions leaves it at 0 — without this the tail
        // overwrites the prefix (caught by resume_download_appends_tail).
        file.seek(std::io::SeekFrom::Start(offset)).await?;
        let mut transferred = 0u64;
        loop {
            let data = reader
                .read_at(offset, CHUNK)
                .await
                .map_err(map_err)?;
            if data.is_empty() {
                break;
            }
            if let Some(t) = &throttle {
                t.wait(data.len()).await;
            }
            file.write_all(&data).await?;
            offset += data.len() as u64;
            transferred += data.len() as u64;
            if !(on_bytes)(data.len() as u64) {
                // Partial file stays behind — that is the resume point.
                return Err(cancelled());
            }
        }
        file.flush().await?;
        drop(reader);
        Ok(transferred)
    }

    async fn upload_progress(
        &self,
        local: &Path,
        remote: &Path,
        opts: &TransferOpts,
        mut on_bytes: Box<dyn FnMut(u64) -> bool + Send>,
    ) -> Result<u64> {
        let mut sess = self.session.lock().await;
        let Session { client, tree } = &mut *sess;
        let wire = wire_path(remote);
        let throttle = Throttle::chain(opts.limit.map(Throttle::new), opts.global.clone());

        let mut file = tokio::fs::File::open(local).await?;
        let mut writer: FileWriter = client
            .create_file_writer(tree, &wire)
            .await
            .map_err(map_err)?;

        let mut buf = vec![0u8; CHUNK as usize];
        let mut total = 0u64;
        loop {
            let n = file.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            if let Some(t) = &throttle {
                t.wait(n).await;
            }
            writer.write_chunk(&buf[..n]).await.map_err(map_err)?;
            total += n as u64;
            if !(on_bytes)(n as u64) {
                // Drop the writer (closes the handle); the partial remote
                // file stays — upload resume is not advertised yet.
                drop(writer);
                return Err(cancelled());
            }
        }
        let confirmed = writer.finish().await.map_err(map_err)?;
        debug_assert_eq!(confirmed, total, "writer confirmed fewer bytes than sent");
        Ok(total)
    }
}
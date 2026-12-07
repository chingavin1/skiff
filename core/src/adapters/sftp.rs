//! SFTP adapter — russh + russh-sftp.
//!
//! Connection flow: TCP → SSH handshake → password or key-file auth →
//! session channel → `sftp` subsystem. Host-key checking is
//! trust-on-first-use (`accept_any_host_key`); a known_hosts store with a UI
//! prompt lands after M1 (see ROADMAP).
//!
//! Paths are lossy-UTF8 strings on the wire (SFTP transmits bytes; servers
//! vary in encoding). Non-UTF8 paths are a known M1 limitation.

use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use async_trait::async_trait;
use russh::client::Handler as ClientHandler;
use russh::keys::PublicKeyOrCertificate;
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use tokio::io::AsyncReadExt;
use tokio::sync::Mutex;

use crate::count_io::{CountingReader, CountingWriter};
use crate::throttle::Throttle;
use crate::proto::{Capabilities, Entry, Proto, ProtoError, ProtoKind, Result, TransferOpts};

/// How server host keys are verified.
#[derive(Clone)]
pub enum HostKeyMode {
    /// Trust any key (live tests; pre-prompt bootstrap).
    AcceptAny,
    /// Verify against an expected fingerprint. Unknown keys are rejected and
    /// the observed fingerprint recorded in `captured` so the UI can prompt.
    Check {
        expected: Option<String>,
        captured: Arc<std::sync::Mutex<Option<String>>>,
    },
}

impl std::fmt::Debug for HostKeyMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HostKeyMode::AcceptAny => f.write_str("AcceptAny"),
            HostKeyMode::Check { expected, .. } => {
                f.debug_struct("Check").field("expected", expected).finish()
            }
        }
    }
}

/// How to reach and authenticate to an SFTP server.
#[derive(Debug, Clone)]
pub struct SftpConfig {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: Option<String>,
    /// Private key file (OpenSSH/PEM, ed25519 or rsa) with optional passphrase.
    pub key_path: Option<PathBuf>,
    pub key_passphrase: Option<String>,
    /// Host-key verification policy (known_hosts store + UI prompt).
    pub host_key: HostKeyMode,
    /// Optional outbound proxy (M3-5): the SSH connection is dialled
    /// through a SOCKS5/HTTP-CONNECT tunnel.
    pub proxy: Option<crate::proxy::ProxyConfig>,
    /// M6.2: authenticate with keys held by ssh-agent / Windows Pageant
    /// instead of a key file or password.
    pub use_agent: bool,
}

/// M6.2: type-erased agent client (connect_env / connect_pageant return
/// different stream types; `dynamic()` boxes them).
type DynAgent = russh::keys::agent::client::AgentClient<
    Box<dyn russh::keys::agent::client::AgentStream + Send + Unpin + 'static>,
>;

/// M6.2: sign auth challenges with keys held by an ssh-agent / Pageant.
/// russh's `auth::Signer` trait is designed for exactly this: it hands the
/// `AgentIdentity` to `auth_sign`, which forwards to the agent.
pub struct AgentSigner {
    pub agent: DynAgent,
}

/// `Signer::Error` must implement `From<russh::SendError>`, which neither
/// russh error type does on its own — hence this wrapper.
#[derive(Debug)]
pub enum AgentSignError {
    Send(russh::SendError),
    Agent(russh::keys::Error),
}

impl From<russh::SendError> for AgentSignError {
    fn from(e: russh::SendError) -> Self {
        AgentSignError::Send(e)
    }
}

impl std::fmt::Display for AgentSignError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AgentSignError::Send(e) => write!(f, "{e}"),
            AgentSignError::Agent(e) => write!(f, "{e}"),
        }
    }
}

impl russh::Signer for AgentSigner {
    type Error = AgentSignError;

    fn auth_sign(
        &mut self,
        key: &russh::keys::agent::AgentIdentity,
        hash_alg: Option<russh::keys::HashAlg>,
        to_sign: Vec<u8>,
    ) -> impl std::future::Future<Output = std::result::Result<Vec<u8>, Self::Error>> + Send {
        async move {
            self.agent
                .sign_request(key, hash_alg, to_sign)
                .await
                .map_err(AgentSignError::Agent)
        }
    }
}

struct HostKeyHandler {
    mode: HostKeyMode,
}

impl ClientHandler for HostKeyHandler {
    type Error = ProtoError;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> std::result::Result<bool, ProtoError> {
        let fp = key
            .public_key()
            .fingerprint(russh::keys::HashAlg::Sha256)
            .to_string();
        match &self.mode {
            HostKeyMode::AcceptAny => Ok(true),
            HostKeyMode::Check { expected, captured } => {
                *captured.lock().unwrap() = Some(fp.clone());
                Ok(expected.as_deref() == Some(fp.as_str()))
            }
        }
    }
}

fn proto_err<E: std::fmt::Display>(what: &str, e: E) -> ProtoError {
    ProtoError::Protocol(format!("{what}: {e}"))
}

// russh 0.66's client::Handler requires `type Error: From<russh::Error>`.
// Kept here (not in proto.rs) so the protocol-agnostic core stays dependency-free.
impl From<russh::Error> for ProtoError {
    fn from(e: russh::Error) -> Self {
        ProtoError::Protocol(format!("ssh: {e}"))
    }
}

fn sftp_err(e: russh_sftp::client::error::Error) -> ProtoError {
    use russh_sftp::client::error::Error;
    match e {
        Error::Status(s) => match s.status_code {
            StatusCode::NoSuchFile => ProtoError::NotFound(s.error_message),
            StatusCode::PermissionDenied => ProtoError::Denied(s.error_message),
            other => ProtoError::Protocol(format!("{other}: {}", s.error_message)),
        },
        other => ProtoError::Protocol(other.to_string()),
    }
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn entry_from(dir: &Path, name: &str, attrs: &FileAttributes) -> Entry {
    Entry {
        name: name.to_string(),
        path: dir.join(name),
        is_dir: attrs.is_dir(),
        size: attrs.size.unwrap_or(0),
        modified: attrs
            .mtime
            .map(|secs| UNIX_EPOCH + std::time::Duration::from_secs(secs as u64)),
        mode: attrs.permissions.unwrap_or(0),
        is_symlink: attrs.is_symlink(),
    }
}

pub struct SftpProto {
    /// The SSH session handle must outlive the SFTP session built on its channel.
    _ssh: russh::client::Handle<HostKeyHandler>,
    session: Mutex<SftpSession>,
}

impl SftpProto {
    /// Connect, authenticate, and open the SFTP session.
    pub async fn connect(cfg: &SftpConfig) -> Result<Self> {
        // M3-5: with a proxy configured, dial through a SOCKS5/HTTP-CONNECT
        // tunnel and hand the stream to russh directly (connect_stream);
        // host-key policy is unchanged (it lives in the handler).
        let mut ssh = if let Some(proxy) = &cfg.proxy {
            let stream = proxy.tunnel(&cfg.host, cfg.port).await?;
            russh::client::connect_stream(
                Arc::new(russh::client::Config::default()),
                stream,
                HostKeyHandler {
                    mode: cfg.host_key.clone(),
                },
            )
            .await
            .map_err(|e| ProtoError::Protocol(format!("ssh handshake: {e}")))?
        } else {
            russh::client::connect(
                Arc::new(russh::client::Config::default()),
                (cfg.host.as_str(), cfg.port),
                HostKeyHandler {
                    mode: cfg.host_key.clone(),
                },
            )
            .await
            .map_err(|e| ProtoError::Protocol(format!("ssh handshake: {e}")))?
        };

        if cfg.use_agent {
            // M6.2: try every identity the agent holds, in order.
            #[cfg(windows)]
            let agent = russh::keys::agent::client::AgentClient::connect_pageant()
                .await
                .map_err(|e| ProtoError::Auth(format!("cannot reach Pageant: {e}")))?;
            #[cfg(not(windows))]
            let agent = russh::keys::agent::client::AgentClient::connect_env()
                .await
                .map_err(|e| {
                    ProtoError::Auth(format!("cannot reach ssh-agent ($SSH_AUTH_SOCK): {e}"))
                })?;
            let mut signer = AgentSigner {
                agent: agent.dynamic(),
            };
            let identities = signer
                .agent
                .request_identities()
                .await
                .map_err(|e| ProtoError::Auth(format!("agent identity list: {e}")))?;
            if identities.is_empty() {
                return Err(ProtoError::Auth("ssh-agent holds no identities".into()));
            }
            let mut ok = false;
            for id in &identities {
                if let russh::keys::agent::AgentIdentity::PublicKey { key, .. } = id {
                    let auth = ssh
                        .authenticate_publickey_with(cfg.user.clone(), key.clone(), None, &mut signer)
                        .await
                        .map_err(|e| ProtoError::Auth(format!("agent auth: {e}")))?;
                    if auth.success() {
                        ok = true;
                        break;
                    }
                }
            }
            if !ok {
                return Err(ProtoError::Auth(format!(
                    "server rejected all {} agent identities for {}",
                    identities.len(),
                    cfg.user
                )));
            }
        } else if let Some(key_path) = &cfg.key_path {
            let key = russh::keys::load_secret_key(key_path, cfg.key_passphrase.as_deref())
                .map_err(|e| {
                    ProtoError::Auth(format!("cannot load key {}: {e}", key_path.display()))
                })?;
            let key = russh::keys::PrivateKeyWithHashAlg::new(Arc::new(key), None);
            let auth = ssh
                .authenticate_publickey(cfg.user.clone(), key)
                .await
                .map_err(|e| ProtoError::Auth(format!("public key auth: {e}")))?;
            if !auth.success() {
                return Err(ProtoError::Auth(format!(
                    "server rejected key for {}",
                    cfg.user
                )));
            }
        } else if let Some(password) = &cfg.password {
            let auth = ssh
                .authenticate_password(cfg.user.clone(), password.clone())
                .await
                .map_err(|e| ProtoError::Auth(format!("password auth: {e}")))?;
            if !auth.success() {
                return Err(ProtoError::Auth(format!(
                    "server rejected password for {}",
                    cfg.user
                )));
            }
        } else {
            return Err(ProtoError::Auth("no password or key configured".into()));
        }

        let channel = ssh
            .channel_open_session()
            .await
            .map_err(|e| proto_err("channel open", e))?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|e| proto_err("sftp subsystem", e))?;
        let session = SftpSession::new(channel.into_stream())
            .await
            .map_err(sftp_err)?;
        Ok(Self {
            _ssh: ssh,
            session: Mutex::new(session),
        })
    }
}

#[async_trait]
impl Proto for SftpProto {
    fn kind(&self) -> ProtoKind {
        ProtoKind::Sftp
    }

    async fn symlink(&self, target: &Path, linkpath: &Path) -> Result<()> {
        let session = self.session.lock().await;
        // SFTP SYMLINK: first arg is the link to create, second its target.
        session
            .symlink(path_str(linkpath), path_str(target))
            .await
            .map_err(sftp_err)
    }

    async fn readlink(&self, path: &Path) -> Result<PathBuf> {
        let session = self.session.lock().await;
        let t = session.read_link(path_str(path)).await.map_err(sftp_err)?;
        Ok(PathBuf::from(t))
    }

    async fn set_mode(&self, path: &Path, mode: u32) -> Result<()> {
        let session = self.session.lock().await;
        // Only the permissions flag is set, so the server keeps size/times.
        let mut attrs = FileAttributes::empty();
        attrs.permissions = Some(mode & 0o7777);
        session.set_metadata(path_str(path), attrs).await.map_err(sftp_err)
    }

    async fn set_owner(&self, path: &Path, uid: Option<u32>, gid: Option<u32>) -> Result<()> {
        if uid.is_none() && gid.is_none() {
            return Ok(());
        }
        let session = self.session.lock().await;
        let mut attrs = FileAttributes::empty();
        attrs.uid = uid;
        attrs.gid = gid;
        // Servers reject this without privileges — the error surfaces as-is.
        session.set_metadata(path_str(path), attrs).await.map_err(sftp_err)
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            // open + seek makes offsets possible in both directions
            resume_download: true,
            resume_upload: true,
            mkdir: true,
            remove: true,
            rename: true,
            symlinks: true,
            set_mode: true, // set_metadata
            server_side_search: false,
            locks: false,
        }
    }

    async fn list(&self, dir: &Path) -> Result<Vec<Entry>> {
        let session = self.session.lock().await;
        let rd = session.read_dir(path_str(dir)).await.map_err(sftp_err)?;
        let base = dir.to_path_buf();
        let mut out = Vec::new();
        for e in rd {
            // ReadDir already filters "." and ".."; Display is lossy-UTF8.
            let name = e.file_name().to_string();
            let attrs = e.metadata();
            out.push(entry_from(&base, &name, &attrs));
        }
        Ok(out)
    }

    async fn stat(&self, path: &Path) -> Result<Entry> {
        let session = self.session.lock().await;
        let attrs = session.metadata(path_str(path)).await.map_err(sftp_err)?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let parent = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("/"));
        Ok(entry_from(&parent, &name, &attrs))
    }

    async fn mkdir(&self, dir: &Path) -> Result<()> {
        let session = self.session.lock().await;
        session.create_dir(path_str(dir)).await.map_err(sftp_err)?;
        Ok(())
    }

    async fn remove(&self, path: &Path) -> Result<()> {
        let session = self.session.lock().await;
        // Proto::remove is type-agnostic: try file, then directory.
        match session.remove_file(path_str(path)).await {
            Ok(_) => Ok(()),
            Err(file_err) => session
                .remove_dir(path_str(path))
                .await
                .map_err(|_| sftp_err(file_err)),
        }
    }

    async fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        let session = self.session.lock().await;
        session
            .rename(path_str(from), path_str(to))
            .await
            .map_err(sftp_err)?;
        Ok(())
    }

    async fn read_range(&self, path: &Path, offset: u64, len: u64) -> Result<Vec<u8>> {
        let session = self.session.lock().await;
        let mut src = session
            .open_with_flags(path_str(path), OpenFlags::READ)
            .await
            .map_err(sftp_err)?;
        if offset > 0 {
            src.seek(SeekFrom::Start(offset))
                .await
                .map_err(|e| proto_err("remote seek", e))?;
        }
        let mut buf = Vec::new();
        src.take(len)
            .read_to_end(&mut buf)
            .await
            .map_err(|e| ProtoError::Protocol(format!("sftp read_range: {e}")))?;
        Ok(buf)
    }

    async fn download_progress(
        &self,
        remote: &Path,
        dest: &Path,
        opts: &TransferOpts,
        on_bytes: Box<dyn FnMut(u64) -> bool + Send>,
    ) -> Result<u64> {
        let session = self.session.lock().await;
        let mut src = session
            .open_with_flags(path_str(remote), OpenFlags::READ)
            .await
            .map_err(sftp_err)?;
        let mut out = tokio::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(!opts.resume)
            .open(dest)
            .await?;
        if opts.resume {
            let offset = out.metadata().await.map(|m| m.len()).unwrap_or(0);
            if offset > 0 {
                // Only trust the local partial if the remote is actually longer.
                let remote_size = session
                    .metadata(path_str(remote))
                    .await
                    .map(|a| a.size.unwrap_or(0))
                    .unwrap_or(0);
                if remote_size >= offset {
                    src.seek(SeekFrom::Start(offset))
                        .await
                        .map_err(|e| proto_err("remote seek", e))?;
                    out.seek(SeekFrom::Start(offset)).await?;
                } else {
                    out.set_len(0).await?;
                }
            }
        }
        let throttle = Throttle::chain(opts.limit.map(Throttle::new), opts.global.clone());
        let mut counting = CountingWriter::new(&mut out, on_bytes).throttled(throttle);
        let n = tokio::io::copy(&mut src, &mut counting).await?;
        out.flush().await?;
        Ok(n)
    }

    async fn upload_progress(
        &self,
        src: &Path,
        remote: &Path,
        opts: &TransferOpts,
        on_bytes: Box<dyn FnMut(u64) -> bool + Send>,
    ) -> Result<u64> {
        let session = self.session.lock().await;
        let mut input = tokio::fs::File::open(src).await?;
        let local_size = input.metadata().await.map(|m| m.len()).unwrap_or(0);

        let mut flags = OpenFlags::CREATE | OpenFlags::WRITE;
        let mut offset: u64 = 0;
        if opts.resume {
            let remote_size = session
                .metadata(path_str(remote))
                .await
                .map(|a| a.size.unwrap_or(0))
                .unwrap_or(0);
            // Resume only when the remote holds a strict prefix-sized partial.
            if remote_size > 0 && remote_size < local_size {
                offset = remote_size;
            } else {
                flags |= OpenFlags::TRUNCATE;
            }
        } else {
            flags |= OpenFlags::TRUNCATE;
        }

        let mut out = session
            .open_with_flags(path_str(remote), flags)
            .await
            .map_err(sftp_err)?;
        if offset > 0 {
            out.seek(SeekFrom::Start(offset))
                .await
                .map_err(|e| proto_err("remote seek", e))?;
            input.seek(SeekFrom::Start(offset)).await?;
        }
        let throttle = Throttle::chain(opts.limit.map(Throttle::new), opts.global.clone());
        let mut counting = CountingReader::new(&mut input, on_bytes).throttled(throttle);
        let n = tokio::io::copy(&mut counting, &mut out).await?;
        out.flush().await?;
        out.shutdown().await.map_err(|e| proto_err("shutdown", e))?;
        Ok(n)
    }
}

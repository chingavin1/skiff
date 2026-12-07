//! FTP adapter — suppaftp (tokio feature).
//!
//! REST resume is verified in BOTH directions (spikes/RESULTS.md): downloads
//! resume via REST+RETR into the local partial; uploads resume via REST+STOR
//! server-side append. Plain FTP only for M1 — explicit FTPS (suppaftp's TLS
//! features) is a follow-up.
//!
//! One control connection behind a mutex: all commands serialize, which is
//! the shape suppaftp expects (and all FTP servers tolerate).

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use suppaftp::list::ListParser;
use suppaftp::tokio::AsyncFtpStream;
use suppaftp::types::{FileType, FtpError};
use tokio::io::AsyncSeekExt;
use tokio::io::AsyncReadExt;
use tokio::sync::Mutex;

use crate::count_io::{CountingReader, CountingWriter};
use crate::throttle::Throttle;
use crate::proto::{Capabilities, Entry, Proto, ProtoError, ProtoKind, Result, TransferOpts};

/// How to reach and log in to an FTP server (plain FTP; FTPS lands later).
#[derive(Debug, Clone)]
pub struct FtpConfig {
    pub host: String,
    pub port: u16,
    pub user: String,
    /// Active mode: the server connects back to us for data channels
    /// (behind some NATs / firewalls where passive fails).
    pub active: bool,
    pub password: String,
}

fn ftp_err(e: FtpError) -> ProtoError {
    match e {
        FtpError::UnexpectedResponse(resp) => {
            // Status is a fieldless enum; the discriminant IS the reply code.
            let code = resp.status as u16;
            let msg = String::from_utf8_lossy(&resp.body).trim().to_string();
            match code {
                550 | 551 => ProtoError::NotFound(msg),
                530 => ProtoError::Auth(msg),
                _ => ProtoError::Protocol(format!("{code}: {}", resp.status)),
            }
        }
        FtpError::ConnectionError(e) => ProtoError::Protocol(format!("ftp connection: {e}")),
        other => ProtoError::Protocol(other.to_string()),
    }
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Try POSIX listing format, then DOS; None when neither parses.
fn parse_list_line(line: &str) -> Option<suppaftp::list::File> {
    ListParser::parse_posix(line)
        .ok()
        .or_else(|| ListParser::parse_dos(line).ok())
}

pub struct FtpProto {
    ftp: Arc<Mutex<AsyncFtpStream>>,
    /// false once dropped — stops the keep-alive task.
    keepalive: Arc<AtomicBool>,
}

/// Bare IPv6 literals need brackets for `ToSocketAddrs` ("[::1]:21").
/// Hostnames never contain ':', and already-bracketed literals pass through.
fn normalize_host(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

impl FtpProto {
    /// Connect and log in.
    pub async fn connect(cfg: &FtpConfig) -> Result<Self> {
        let host = normalize_host(&cfg.host);
        let ftp = AsyncFtpStream::connect((host.as_str(), cfg.port))
            .await
            .map_err(ftp_err)?;
        // Active mode: suppaftp's default peer check (ControlPeer) rejects
        // data connections from anything but the control server — anti-bounce.
        let ftp = if cfg.active {
            ftp.active_mode(Duration::from_secs(60))
        } else {
            ftp
        };
        let mut ftp = ftp;
        ftp.login(cfg.user.clone(), cfg.password.clone())
            .await
            .map_err(ftp_err)?;
        let ftp = Arc::new(Mutex::new(ftp));
        // Keep-alive: NOOP every 30s so idle servers don't drop the control
        // connection. The same mutex serializes it with real operations; a
        // failed NOOP is harmless — genuine errors surface on the next op.
        let stop = Arc::new(AtomicBool::new(true));
        let (ftp2, stop2) = (Arc::clone(&ftp), Arc::clone(&stop));
        tokio::spawn(async move {
            while stop2.load(Ordering::Relaxed) {
                tokio::time::sleep(Duration::from_secs(30)).await;
                if !stop2.load(Ordering::Relaxed) {
                    break;
                }
                let _ = ftp2.lock().await.noop().await;
            }
        });
        Ok(Self { ftp, keepalive: stop })
    }
}

impl Drop for FtpProto {
    fn drop(&mut self) {
        self.keepalive.store(false, Ordering::Relaxed);
    }
}

#[async_trait]
impl Proto for FtpProto {
    fn kind(&self) -> ProtoKind {
        ProtoKind::Ftp
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            resume_download: true, // REST + RETR (verified vs pyftpdlib)
            resume_upload: true,   // REST + STOR append (verified)
            mkdir: true,
            remove: true,
            rename: true,
            symlinks: false, // LIST parsing is not reliable enough to trust
            // SITE CHMOD is widely supported (vsftpd, proftpd, pyftpdlib);
            // servers without it answer 5xx and the error surfaces to the UI.
            set_mode: true,
            server_side_search: false,
            locks: false,
        }
    }

    async fn set_mode(&self, path: &Path, mode: u32) -> Result<()> {
        let mut ftp = self.ftp.lock().await;
        // site() already validates a 2xx reply; a server without SITE CHMOD
        // answers 5xx and suppaftp turns that into an error we surface.
        ftp.site(format!("CHMOD {:o} {}", mode & 0o7777, path.display()))
            .await
            .map_err(ftp_err)?;
        Ok(())
    }

    async fn list(&self, dir: &Path) -> Result<Vec<Entry>> {
        let mut ftp = self.ftp.lock().await;
        let lines = ftp.list(Some(&path_str(dir))).await.map_err(ftp_err)?;
        let base = dir.to_path_buf();
        let mut out = Vec::new();
        for line in &lines {
            if let Some(f) = parse_list_line(line) {
                out.push(Entry {
                    name: f.name().to_string(),
                    path: base.join(f.name()),
                    is_dir: f.is_directory(),
                    size: f.size() as u64,
                    modified: Some(f.modified()),
                    mode: 0,
                    is_symlink: f.is_symlink(),
                });
            }
        }
        Ok(out)
    }

    async fn stat(&self, path: &Path) -> Result<Entry> {
        // FTP has no uniform single-path stat; LIST the parent and pick the
        // entry. (A SIZE/MDTM hybrid can refine this later.)
        let mut ftp = self.ftp.lock().await;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let want = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let lines = ftp.list(Some(&path_str(parent))).await.map_err(ftp_err)?;
        let base = parent.to_path_buf();
        for line in &lines {
            if let Some(f) = parse_list_line(line) {
                if f.name() == want {
                    return Ok(Entry {
                        name: f.name().to_string(),
                        path: base.join(f.name()),
                        is_dir: f.is_directory(),
                        size: f.size() as u64,
                        modified: Some(f.modified()),
                        mode: 0,
                        is_symlink: f.is_symlink(),
                    });
                }
            }
        }
        Err(ProtoError::NotFound(path.to_string_lossy().into_owned()))
    }

    async fn mkdir(&self, dir: &Path) -> Result<()> {
        let mut ftp = self.ftp.lock().await;
        ftp.mkdir(&path_str(dir)).await.map_err(ftp_err)?;
        Ok(())
    }

    async fn remove(&self, path: &Path) -> Result<()> {
        let mut ftp = self.ftp.lock().await;
        // Proto::remove is type-agnostic: try file (DELE), then directory (RMD).
        match ftp.rm(&path_str(path)).await {
            Ok(_) => Ok(()),
            Err(file_err) => ftp
                .rmdir(&path_str(path))
                .await
                .map_err(|_| ftp_err(file_err)),
        }
    }

    async fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        let mut ftp = self.ftp.lock().await;
        ftp.rename(&path_str(from), &path_str(to))
            .await
            .map_err(ftp_err)?;
        Ok(())
    }

    async fn read_range(&self, path: &Path, offset: u64, len: u64) -> Result<Vec<u8>> {
        let mut ftp = self.ftp.lock().await;
        ftp.transfer_type(FileType::Binary).await.map_err(ftp_err)?;
        if offset > 0 {
            ftp.resume_transfer(offset as usize).await.map_err(ftp_err)?;
        }
        let mut stream = ftp.retr_as_stream(path_str(path)).await.map_err(ftp_err)?;
        let mut buf = Vec::new();
        stream
            .take(len)
            .read_to_end(&mut buf)
            .await
            .map_err(|e| ProtoError::Protocol(format!("ftp read_range: {e}")))?;
        // Reset REST so later transfers start clean (mirrors upload path).
        let _ = ftp.resume_transfer(0).await;
        Ok(buf)
    }

    async fn download_progress(
        &self,
        remote: &Path,
        dest: &Path,
        opts: &TransferOpts,
        on_bytes: Box<dyn FnMut(u64) -> bool + Send>,
    ) -> Result<u64> {
        let mut ftp = self.ftp.lock().await;
        ftp.transfer_type(FileType::Binary).await.map_err(ftp_err)?;

        let offset = if opts.resume {
            tokio::fs::metadata(dest)
                .await
                .map(|m| m.len())
                .unwrap_or(0)
        } else {
            0
        };
        let mut out = tokio::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .append(offset > 0)
            .truncate(offset == 0)
            .open(dest)
            .await?;

        if offset > 0 {
            // REST primes the server to send the tail of the file.
            ftp.resume_transfer(offset as usize)
                .await
                .map_err(ftp_err)?;
        }
        let mut stream = ftp
            .retr_as_stream(&path_str(remote))
            .await
            .map_err(ftp_err)?;
        let throttle = Throttle::chain(opts.limit.map(Throttle::new), opts.global.clone());
        let mut counting = CountingWriter::new(&mut out, on_bytes).throttled(throttle);
        let n = tokio::io::copy(&mut stream, &mut counting)
            .await
            .map_err(|e| ProtoError::Protocol(format!("ftp download: {e}")))?;
        stream.finish().await.map_err(ftp_err)?;
        // Reset REST so later transfers are unaffected.
        let _ = ftp.resume_transfer(0).await;
        Ok(n)
    }

    async fn upload_progress(
        &self,
        src: &Path,
        remote: &Path,
        opts: &TransferOpts,
        on_bytes: Box<dyn FnMut(u64) -> bool + Send>,
    ) -> Result<u64> {
        let mut ftp = self.ftp.lock().await;
        ftp.transfer_type(FileType::Binary).await.map_err(ftp_err)?;

        let mut input = tokio::fs::File::open(src).await?;
        let local_size = input.metadata().await.map(|m| m.len()).unwrap_or(0);

        let mut offset: u64 = 0;
        if opts.resume {
            let remote_size = ftp.size(&path_str(remote)).await.unwrap_or(0) as u64;
            // Resume only when the remote holds a strict prefix-sized partial.
            if remote_size > 0 && remote_size < local_size {
                offset = remote_size;
            }
        }

        if offset > 0 {
            input.seek(std::io::SeekFrom::Start(offset)).await?;
            // REST + STOR appends server-side (verified vs pyftpdlib).
            ftp.resume_transfer(offset as usize)
                .await
                .map_err(ftp_err)?;
        }
        let throttle = Throttle::chain(opts.limit.map(Throttle::new), opts.global.clone());
        let mut counting = CountingReader::new(input, on_bytes).throttled(throttle);
        let n = ftp
            .put_file(&path_str(remote), &mut counting)
            .await
            .map_err(ftp_err)?;
        let _ = ftp.resume_transfer(0).await;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::normalize_host;

    #[test]
    fn host_normalization() {
        // Bare IPv6 literals get brackets; hostnames and bracketed literals pass through.
        assert_eq!(normalize_host("::1"), "[::1]");
        assert_eq!(normalize_host("2001:db8::1"), "[2001:db8::1]");
        assert_eq!(normalize_host("[::1]"), "[::1]");
        assert_eq!(normalize_host("[2001:db8::1]:21"), "[2001:db8::1]:21");
        assert_eq!(normalize_host("example.com"), "example.com");
        assert_eq!(normalize_host("192.168.1.10"), "192.168.1.10");
    }
}

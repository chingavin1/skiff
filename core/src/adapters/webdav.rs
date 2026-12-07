//! WebDAV adapter — reqwest + PROPFIND / PUT / GET / MKCOL / MOVE / DELETE.
//!
//! Wire semantics validated in `spikes/webdav_probe` (10/10 vs
//! `rclone serve webdav`):
//!
//! - `PROPFIND` with `Depth: 1` lists a directory (207 Multi-Status).
//! - Range GET resumes downloads (`206` + `Content-Range`); a server that
//!   answers `200` to a ranged request is treated as "restart from zero".
//! - `MKCOL` requires parent collections to exist (`409` otherwise), so
//!   uploads create the ancestor chain first.
//! - **Never send a partial PUT.** A `Content-Range` PUT was silently
//!   accepted as a *plain* PUT and overwrote the whole file, so
//!   `resume_upload` stays false and uploads always send the full body.

use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use futures_core::stream::Stream;
use reqwest::{Client, Method, StatusCode};
use tokio::io::{AsyncRead, ReadBuf};

use crate::count_io::CountingWriter;
use crate::throttle::Throttle;
use crate::proto::{Capabilities, Entry, Proto, ProtoError, ProtoKind, Result, TransferOpts};

/// Connection settings for a WebDAV endpoint.
pub struct WebdavConfig {
    /// Base URL of the collection root, e.g. `http://host:8080/dav/`.
    pub url: String,
    pub user: String,
    pub password: String,
    /// Optional outbound proxy (M3-5).
    pub proxy: Option<crate::proxy::ProxyConfig>,
}

/// HTTP client + basic-auth credentials for one WebDAV session.
pub struct WebdavProto {
    base: String,
    client: Client,
    user: String,
    password: String,
}

impl WebdavProto {
    pub fn new(cfg: &WebdavConfig) -> Result<Self> {
        // No total timeout: large files stream for as long as they need.
        let mut builder = Client::builder()
            .connect_timeout(std::time::Duration::from_secs(15));
        if let Some(proxy) = &cfg.proxy {
            builder = builder.proxy(
                reqwest::Proxy::all(proxy.reqwest_url())
                    .map_err(|e| ProtoError::Protocol(format!("webdav proxy: {e}")))?,
            );
        }
        let client = builder
            .build()
            .map_err(|e| ProtoError::Protocol(format!("webdav client: {e}")))?;
        Ok(Self {
            base: cfg.url.trim_end_matches('/').to_string(),
            client,
            user: cfg.user.clone(),
            password: cfg.password.clone(),
        })
    }

    /// Percent-encode a session-relative path for URL use, keeping `/`
    /// separators. Unreserved set per RFC 3986; everything else is `%XX`.
    fn encode_path(path: &Path) -> String {
        let raw = path.to_string_lossy().trim_start_matches('/').to_string();
        let mut out = String::with_capacity(raw.len());
        let mut first = true;
        for seg in raw.split('/') {
            if seg.is_empty() || seg == "." {
                continue;
            }
            if !first {
                out.push('/');
            }
            first = false;
            for b in seg.bytes() {
                match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                        out.push(b as char)
                    }
                    _ => out.push_str(&format!("%{b:02X}")),
                }
            }
        }
        out
    }

    fn url_for(&self, path: &Path) -> String {
        let p = Self::encode_path(path);
        if p.is_empty() {
            self.base.clone()
        } else {
            format!("{}/{}", self.base, p)
        }
    }

    fn request(&self, method: Method, path: &Path) -> reqwest::RequestBuilder {
        self.client
            .request(method, self.url_for(path))
            .basic_auth(self.user.clone(), Some(self.password.clone()))
    }

    /// Map a non-success status onto [`ProtoError`]; `None` when fine.
    fn map_status(op: &str, code: StatusCode) -> Option<ProtoError> {
        if code.is_success() {
            return None;
        }
        Some(match code {
            StatusCode::UNAUTHORIZED => ProtoError::Auth(format!("{op}: HTTP {code}")),
            StatusCode::FORBIDDEN => ProtoError::Denied(format!("{op}: HTTP {code}")),
            StatusCode::NOT_FOUND => ProtoError::NotFound(format!("{op}: HTTP {code}")),
            c => ProtoError::Protocol(format!("{op}: HTTP {c}")),
        })
    }

    /// `MKCOL` every ancestor of `path`, top-down. Best effort: the
    /// caller's own `MKCOL` retry surfaces the real error.
    async fn ensure_ancestors(&self, path: &Path) {
        let raw = path.to_string_lossy().trim_start_matches('/').to_string();
        let mut acc = PathBuf::new();
        for seg in raw.split('/').filter(|s| !s.is_empty() && *s != ".") {
            acc.push(seg);
            let _ = self
                .request(Method::from_bytes(b"MKCOL").unwrap(), &acc)
                .body(Vec::new())
                .send()
                .await;
        }
    }

    /// `MKCOL` tolerating "already exists" (some servers answer 405).
    async fn mkcol(&self, path: &Path) -> Result<()> {
        let resp = self
            .request(Method::from_bytes(b"MKCOL").unwrap(), path)
            .body(Vec::new())
            .send()
            .await
            .map_err(|e| ProtoError::Protocol(format!("webdav mkdir: {e}")))?;
        let code = resp.status();
        if code.is_success() || code == StatusCode::METHOD_NOT_ALLOWED {
            return Ok(());
        }
        if code == StatusCode::CONFLICT {
            // Parent collection missing — create the chain and retry once.
            self.ensure_ancestors(path).await;
            let resp2 = self
                .request(Method::from_bytes(b"MKCOL").unwrap(), path)
                .body(Vec::new())
                .send()
                .await
                .map_err(|e| ProtoError::Protocol(format!("webdav mkdir: {e}")))?;
            let code2 = resp2.status();
            if code2.is_success() || code2 == StatusCode::METHOD_NOT_ALLOWED {
                return Ok(());
            }
            return Err(Self::map_status("mkdir", code2).unwrap());
        }
        Err(Self::map_status("mkdir", code).unwrap())
    }

    /// PROPFIND (Depth 0 or 1) and parse the Multi-Status body.
    async fn propfind(&self, path: &Path, depth: u32) -> Result<Vec<DavResponse>> {
        let body = r#"<?xml version="1.0" encoding="utf-8" ?>
<d:propfind xmlns:d="DAV:">
  <d:prop>
    <d:resourcetype/>
    <d:getcontentlength/>
    <d:getlastmodified/>
  </d:prop>
</d:propfind>"#;
        let resp = self
            .request(Method::from_bytes(b"PROPFIND").unwrap(), path)
            .header("Depth", depth.to_string())
            .header("Content-Type", "application/xml")
            .body(body.to_string())
            .send()
            .await
            .map_err(|e| ProtoError::Protocol(format!("webdav propfind: {e}")))?;
        let code = resp.status();
        if let Some(err) = Self::map_status("propfind", code) {
            return Err(err);
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| ProtoError::Protocol(format!("webdav propfind body: {e}")))?;
        Ok(parse_multistatus(&bytes))
    }
}

/// One `<d:response>` from a Multi-Status document.
#[derive(Default)]
struct DavResponse {
    href: String,
    is_collection: bool,
    size: u64,
    modified: Option<SystemTime>,
}

fn parse_multistatus(body: &[u8]) -> Vec<DavResponse> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_reader(body);
    let mut out = Vec::new();
    let mut cur = DavResponse::default();
    let mut in_response = false;
    let mut text_tag = String::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let name = std::str::from_utf8(e.local_name().into_inner())
                    .unwrap_or("")
                    .to_string();
                match name.as_str() {
                    "response" => {
                        in_response = true;
                        cur = DavResponse::default();
                        text_tag.clear();
                    }
                    "collection" => {
                        if in_response {
                            cur.is_collection = true;
                        }
                    }
                    "href" | "getcontentlength" | "getlastmodified" => {
                        if in_response {
                            text_tag = name;
                        }
                    }
                    _ => text_tag.clear(),
                }
            }
            Ok(Event::Text(e)) => {
                if !in_response || text_tag.is_empty() {
                    continue;
                }
                let decoded = e.decode().unwrap_or_default();
                let text = match quick_xml::escape::unescape(&decoded) {
                    Ok(cow) => cow.into_owned(),
                    Err(_) => decoded.into_owned(),
                };
                match text_tag.as_str() {
                    "href" => cur.href = text.trim().to_string(),
                    "getcontentlength" => cur.size = text.trim().parse().unwrap_or(0),
                    "getlastmodified" => cur.modified = parse_http_date(text.trim()),
                    _ => {}
                }
            }
            Ok(Event::End(e)) => {
                if e.local_name().into_inner() == b"response" && in_response {
                    in_response = false;
                    out.push(std::mem::take(&mut cur));
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break, // truncated/malformed XML: keep what we have
            _ => {}
        }
        buf.clear();
    }
    out
}

/// Percent-decode an href (servers percent-encode spaces, unicode, ...).
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// IMF-fixdate ("Sun, 06 Nov 1994 08:49:37 GMT") → SystemTime, without a
/// date-parsing dependency.
fn parse_http_date(s: &str) -> Option<SystemTime> {
    let mut it = s.split_whitespace();
    let _dow = it.next()?; // "Sun,"
    let day: u32 = it.next()?.parse().ok()?;
    let month = match it.next()? {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let year: i64 = it.next()?.parse().ok()?;
    let mut hms = it.next()?.split(':');
    let hour: u32 = hms.next()?.parse().ok()?;
    let min: u32 = hms.next()?.parse().ok()?;
    let sec: u32 = hms.next()?.split('.').next()?.parse().ok()?;

    // Days from 1970-01-01 (inverse of Howard Hinnant's civil algorithm).
    let (y, m) = if month <= 2 {
        (year - 1, month + 9)
    } else {
        (year, month - 3)
    };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m - 1) + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let secs = days * 86400 + hour as i64 * 3600 + min as i64 * 60 + sec as i64;
    if secs >= 0 {
        Some(UNIX_EPOCH + std::time::Duration::from_secs(secs as u64))
    } else {
        Some(UNIX_EPOCH - std::time::Duration::from_secs((-secs) as u64))
    }
}

/// Streaming PUT body: reads `src` in chunks, reports progress through the
/// boxed callback, and aborts with `Interrupted` when the callback returns
/// `false` (cancel/pause). The error surfaces as a failed request, so the
/// server never stores a silently truncated file.
struct ProgressBody<R> {
    reader: R,
    on_bytes: Box<dyn FnMut(u64) -> bool + Send>,
    aborted: bool,
}

impl<R> ProgressBody<R> {
    fn new(reader: R, on_bytes: Box<dyn FnMut(u64) -> bool + Send>) -> Self {
        Self {
            reader,
            on_bytes,
            aborted: false,
        }
    }
}

const CHUNK: usize = 64 * 1024;

impl<R: AsyncRead + Unpin + Send> Stream for ProgressBody<R> {
    type Item = std::result::Result<Vec<u8>, std::io::Error>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if this.aborted {
            // Only reached if the transport retries after an abort.
            return Poll::Ready(Some(Err(std::io::Error::from(
                std::io::ErrorKind::Interrupted,
            ))));
        }
        let mut vec = vec![0u8; CHUNK];
        let mut slice = &mut vec[..];
        let mut buf = ReadBuf::new(&mut slice);
        match Pin::new(&mut this.reader).poll_read(cx, &mut buf) {
            Poll::Ready(Ok(())) => {
                let filled = buf.filled().len();
                if filled == 0 {
                    return Poll::Ready(None); // EOF
                }
                let chunk = vec[..filled].to_vec();
                if (this.on_bytes)(filled as u64) {
                    Poll::Ready(Some(Ok(chunk)))
                } else {
                    this.aborted = true;
                    Poll::Ready(Some(Err(std::io::Error::from(
                        std::io::ErrorKind::Interrupted,
                    ))))
                }
            }
            Poll::Ready(Err(e)) => Poll::Ready(Some(Err(e))),
            Poll::Pending => Poll::Pending,
        }
    }
}

#[async_trait]
impl Proto for WebdavProto {
    fn kind(&self) -> ProtoKind {
        ProtoKind::Webdav
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            resume_download: true,
            // Partial PUTs are unsafe on real servers (spike finding), so
            // uploads always restart from byte 0.
            resume_upload: false,
            mkdir: true,
            remove: true,
            rename: true,
            symlinks: false,
            set_mode: false,
            server_side_search: false,
            locks: false,
        }
    }

    async fn list(&self, dir: &Path) -> Result<Vec<Entry>> {
        let responses = self.propfind(dir, 1).await?;
        let dir_prefix = Self::encode_path(dir);
        let mut out = Vec::new();
        for dav in responses {
            let href = if dav.href.starts_with("http://") || dav.href.starts_with("https://") {
                // Some servers return absolute URLs; keep just the path.
                reqwest::Url::parse(&dav.href)
                    .map(|u| u.path().to_string())
                    .unwrap_or_else(|_| dav.href.clone())
            } else {
                dav.href.clone()
            };
            let decoded = percent_decode(&href)
                .trim_start_matches('/')
                .to_string();
            // Make the href session-relative: strip the listed dir's prefix.
            let rel = if dir_prefix.is_empty() {
                decoded.clone()
            } else if let Some(rest) = decoded.strip_prefix(&format!("{dir_prefix}/")) {
                rest.to_string()
            } else if decoded == dir_prefix {
                continue; // the directory itself
            } else {
                decoded.clone() // unexpected layout: keep as-is
            };
            if rel.is_empty() {
                continue; // self entry
            }
            // Collections come back with a trailing slash ("/sub/") —
            // strip it so the session-relative path and name are clean.
            let rel = rel.trim_end_matches('/').to_string();
            if rel.is_empty() {
                continue;
            }
            let name = rel.rsplit('/').next().unwrap_or(&rel).to_string();
            if name.is_empty() {
                continue;
            }
            out.push(Entry {
                name,
                path: PathBuf::from(rel),
                is_dir: dav.is_collection,
                size: dav.size,
                modified: dav.modified,
                mode: 0,
                is_symlink: false,
            });
        }
        Ok(out)
    }

    async fn stat(&self, path: &Path) -> Result<Entry> {
        let responses = self.propfind(path, 0).await?;
        let dav = responses
            .into_iter()
            .next()
            .ok_or_else(|| ProtoError::NotFound(path.to_string_lossy().into_owned()))?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        Ok(Entry {
            name,
            path: path.to_path_buf(),
            is_dir: dav.is_collection,
            size: dav.size,
            modified: dav.modified,
            mode: 0,
            is_symlink: false,
        })
    }

    async fn mkdir(&self, dir: &Path) -> Result<()> {
        self.mkcol(dir).await
    }

    async fn remove(&self, path: &Path) -> Result<()> {
        let resp = self
            .request(Method::DELETE, path)
            .send()
            .await
            .map_err(|e| ProtoError::Protocol(format!("webdav remove: {e}")))?;
        let code = resp.status();
        // 404 on delete is idempotent-success for our recursive delete.
        if code.is_success() || code == StatusCode::NOT_FOUND {
            return Ok(());
        }
        Err(Self::map_status("remove", code).unwrap())
    }

    async fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        let resp = self
            .request(Method::from_bytes(b"MOVE").unwrap(), from)
            .header("Destination", self.url_for(to))
            .header("Depth", "infinity")
            .send()
            .await
            .map_err(|e| ProtoError::Protocol(format!("webdav rename: {e}")))?;
        let code = resp.status();
        if code.is_success() {
            return Ok(());
        }
        Err(Self::map_status("rename", code).unwrap())
    }

    async fn read_range(&self, path: &Path, offset: u64, len: u64) -> Result<Vec<u8>> {
        let mut req = self.request(Method::GET, path);
        if len > 0 {
            let end = offset + len - 1;
            req = req.header("Range", format!("bytes={offset}-{end}"));
        }
        let resp = req
            .send()
            .await
            .map_err(|e| ProtoError::Protocol(format!("webdav read_range: {e}")))?;
        let code = resp.status();
        let mut bytes = resp
            .bytes()
            .await
            .map_err(|e| ProtoError::Protocol(format!("webdav read_range: {e}")))?
            .to_vec();
        // 200 = the server ignored the Range: body is the whole file, so
        // drop the prefix before truncating to `len`.
        if code == StatusCode::OK && offset > 0 {
            bytes = if offset >= bytes.len() as u64 {
                Vec::new()
            } else {
                bytes[offset as usize..].to_vec()
            };
        }
        bytes.truncate(len as usize);
        Ok(bytes)
    }

    async fn download_progress(
        &self,
        remote: &Path,
        dest: &Path,
        opts: &TransferOpts,
        on_bytes: Box<dyn FnMut(u64) -> bool + Send>,
    ) -> Result<u64> {
        let offset = if opts.resume {
            tokio::fs::metadata(dest)
                .await
                .map(|m| m.len())
                .unwrap_or(0)
        } else {
            0
        };

        let mut req = self.request(Method::GET, remote);
        if offset > 0 {
            req = req.header("Range", format!("bytes={offset}-"));
        }
        let mut resp = req
            .send()
            .await
            .map_err(|e| ProtoError::Protocol(format!("webdav download: {e}")))?;
        let code = resp.status();
        if let Some(err) = Self::map_status("download", code) {
            return Err(err);
        }
        // 206 = the Range was honoured (resume works). 200 = full content;
        // if we asked for a range and got everything, restart from zero.
        let start = if code == StatusCode::PARTIAL_CONTENT {
            offset
        } else {
            0
        };

        let mut out = tokio::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .append(start > 0)
            .truncate(start == 0)
            .open(dest)
            .await?;
        let throttle = Throttle::chain(opts.limit.map(Throttle::new), opts.global.clone());
        let mut counting = CountingWriter::new(&mut out, on_bytes).throttled(throttle);
        use tokio::io::AsyncWriteExt;
        let mut n: u64 = 0;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| ProtoError::Protocol(format!("webdav download: {e}")))?
        {
            // Interrupted (cancel) propagates through ProtoError::Io.
            counting.write_all(&chunk).await?;
            n += chunk.len() as u64;
        }
        counting.flush().await?;
        Ok(n)
    }

    async fn upload_progress(
        &self,
        src: &Path,
        remote: &Path,
        _opts: &TransferOpts,
        on_bytes: Box<dyn FnMut(u64) -> bool + Send>,
    ) -> Result<u64> {
        let file = tokio::fs::File::open(src).await?;
        let len = file.metadata().await.map(|m| m.len()).unwrap_or(0);
        let body = ProgressBody::new(file, on_bytes);
        let resp = self
            .request(Method::PUT, remote)
            .header("Content-Type", "application/octet-stream")
            .body(reqwest::Body::wrap_stream(body))
            .send()
            .await
            .map_err(|e| {
                // A cancelled upload surfaces here as a transport error.
                if e.is_request() || e.to_string().contains("Interrupted") {
                    ProtoError::Io(std::io::Error::from(std::io::ErrorKind::Interrupted))
                } else {
                    ProtoError::Protocol(format!("webdav upload: {e}"))
                }
            })?;
        let code = resp.status();
        if code.is_success() {
            return Ok(len);
        }
        Err(Self::map_status("upload", code).unwrap())
    }
}
//! S3 / S3-compatible object storage adapter (M8.1).
//!
//! Implements the `Proto` trait on the S3 REST API with hand-rolled AWS
//! SigV4 signing (no SDK dependency — `hmac` + `sha2` + `reqwest` +
//! `quick-xml`, all already in the workspace). Works against AWS S3 and
//! S3-compatible servers (MinIO, Ceph RGW, Wasabi, Backblaze B2, ...)
//! via a configurable endpoint and optional path-style addressing.
//!
//! Object-store semantics mapped onto the directory-ish `Proto` contract:
//!
//! - **Directories are key prefixes.** `mkdir` writes a zero-byte marker
//!   object `dir/`; `list` uses `delimiter=/` so `CommonPrefixes` become
//!   directory entries. `stat` falls back to a one-key prefix probe.
//! - **`rename` is server-side copy + delete** (`CopyObject`, the 5 GiB
//!   single-copy limit applies; larger files get a clear error).
//! - **Large uploads use multipart upload** (≥8 MiB threshold, parts
//!   auto-sized to stay under the 10 000-part cap, aborted on failure).
//! - **Downloads resume** with HTTP Range (206 detection, same contract
//!   as WebDAV). Uploads do not resume (multipart resume is a follow-up).
//! - **Uploads buffer**: files < 8 MiB go as a single PUT with a real
//!   payload hash; larger files use multipart with buffered parts. Some
//!   S3-compatible servers reject unknown-length/chunked PUTs (411), so
//!   nothing is sent without a Content-Length.
//!
//! Wire-level validation: `core/tests/s3_live.rs` against a MinIO-compatible
//! server (env-gated, same pattern as the other live harnesses).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use hmac::{Hmac, Mac};
use reqwest::{Client, Method, StatusCode};
use sha2::{Digest, Sha256};

use crate::count_io::CountingWriter;
use crate::proto::{Capabilities, Entry, Proto, ProtoError, ProtoKind, Result, TransferOpts};
use crate::throttle::Throttle;

type HmacSha256 = Hmac<Sha256>;

/// SHA-256 of the empty payload (GET/HEAD/list/delete bodies).
pub const EMPTY_SHA256: &str =
    "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
/// Files at or above this size upload via multipart.
pub const MPU_THRESHOLD: u64 = 8 * 1024 * 1024;
/// S3's minimum part size (except the last part).
const MPU_MIN_PART: u64 = 5 * 1024 * 1024;
/// S3's hard part-count cap.
const MPU_MAX_PARTS: u64 = 10_000;
/// Upper bound on one part's size (buffers a part in memory; 32 MiB ×
/// 10 000 parts ≈ 312 GiB is the practical single-file ceiling).
const PART_CAP: u64 = 32 * 1024 * 1024;
/// CopyObject's single-request limit.
const COPY_LIMIT: u64 = 5 * 1024 * 1024 * 1024;
/// Stream chunk size for single-PUT uploads (same as WebDAV).
const CHUNK: usize = 64 * 1024;
/// Pagination safety cap for list walks (pages of ≤1000 keys).
const MAX_PAGES: u32 = 10_000;

// ------------------------------------------------------------------ time

/// Civil date from days since the Unix epoch (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    (y + i64::from(m <= 2), m, d)
}

/// Days since the Unix epoch for a civil date (inverse of the above).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64; // [0, 399]
    let mp = u64::from(if m > 2 { m - 3 } else { m + 9 }); // [0, 11]
    let doy = (153 * mp + 2) / 5 + u64::from(d) - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146097 + doe as i64 - 719468
}

/// (`20261207`, `20261207T213600Z`) — the two SigV4 timestamp formats.
pub fn amz_dates(t: SystemTime) -> (String, String) {
    let secs = t
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    let (hh, mm, ss) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    (
        format!("{y:04}{m:02}{d:02}"),
        format!("{y:04}{m:02}{d:02}T{hh:02}{mm:02}{ss:02}Z"),
    )
}

/// Parse an S3 XML timestamp (`2026-12-07T12:00:00.000Z`, fraction optional).
pub fn iso8601_to_systemtime(s: &str) -> Option<SystemTime> {
    let s = s.trim().trim_end_matches('Z');
    let (d, t) = s.split_once('T')?;
    let mut dp = d.split('-');
    let y: i64 = dp.next()?.parse().ok()?;
    let m: u32 = dp.next()?.parse().ok()?;
    let dd: u32 = dp.next()?.parse().ok()?;
    let t = t.split('.').next()?; // drop the fractional part
    let mut tp = t.split(':');
    let hh: u32 = tp.next()?.parse().ok()?;
    let mm: u32 = tp.next()?.parse().ok()?;
    let ss: u32 = tp.next()?.parse().ok()?;
    let secs = days_from_civil(y, m, dd) * 86400 + i64::from(hh) * 3600 + i64::from(mm) * 60 + i64::from(ss);
    if secs < 0 {
        return None;
    }
    Some(UNIX_EPOCH + Duration::from_secs(secs as u64))
}

/// Parse an HTTP date (RFC 7231 IMF-fixdate: `Sun, 06 Nov 1994 08:49:37 GMT`).
pub fn http_date_to_systemtime(s: &str) -> Option<SystemTime> {
    let mut it = s.trim().split_whitespace();
    let _weekday = it.next()?; // "Sun,"
    let day: u32 = it.next()?.parse().ok()?;
    let mon = match it.next()? {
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
    let mut tp = it.next()?.split(':');
    let hh: u32 = tp.next()?.parse().ok()?;
    let mm: u32 = tp.next()?.parse().ok()?;
    let ss: u32 = tp.next()?.parse().ok()?;
    let secs = days_from_civil(year, mon, day) * 86400 + i64::from(hh) * 3600 + i64::from(mm) * 60 + i64::from(ss);
    if secs < 0 {
        return None;
    }
    Some(UNIX_EPOCH + Duration::from_secs(secs as u64))
}

// ---------------------------------------------------------------- crypto

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex(&h.finalize())
}

pub fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// The SigV4 signing key: HMAC chain over date → region → service → request.
pub fn signing_key(secret: &str, date: &str, region: &str) -> Vec<u8> {
    let k_date = hmac_sha256(format!("AWS4{secret}").as_bytes(), date.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    hmac_sha256(&k_service, b"aws4_request")
}

// ------------------------------------------------------------- encoding

/// Percent-encode per S3 canonical rules: unreserved (`A-Za-z0-9-_.~`) stay,
/// everything else becomes `%XX` (uppercase hex). `keep_slash` leaves `/`
/// alone (path segments); query values and copy-source keys encode it.
pub fn percent_encode(s: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b'/' if keep_slash => out.push('/'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Encode a key path: every segment encoded, separators kept.
pub fn enc_path(key: &str) -> String {
    key.split('/')
        .map(|seg| percent_encode(seg, false))
        .collect::<Vec<_>>()
        .join("/")
}

// ----------------------------------------------------------------- SigV4

/// Sign one S3 request. Returns the headers to add (`x-amz-date`,
/// `x-amz-content-sha256`, optional `x-amz-security-token`) plus the
/// `Authorization` header value.
///
/// `query` is a [`BTreeMap`] so canonical order (sorted by key) is automatic.
/// `extra_headers` are signed too — names are lower-cased, values trimmed,
/// and they must also be set on the outgoing request verbatim.
#[allow(clippy::too_many_arguments)]
pub fn sign_request(
    access_key: &str,
    secret_key: &str,
    session_token: Option<&str>,
    region: &str,
    method: &str,
    host: &str,
    path: &str,
    query: &BTreeMap<String, String>,
    extra_headers: &[(&str, &str)],
    payload_hash: &str,
    now: SystemTime,
) -> (Vec<(String, String)>, String) {
    let (date, amzdate) = amz_dates(now);
    let scope = format!("{date}/{region}/s3/aws4_request");

    let canon_query = query
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode(k, false), percent_encode(v, false)))
        .collect::<Vec<_>>()
        .join("&");

    // Signed header set: host + the x-amz-* trio + any extras, sorted.
    let mut headers: Vec<(String, String)> = vec![
        ("host".into(), host.into()),
        ("x-amz-content-sha256".into(), payload_hash.into()),
        ("x-amz-date".into(), amzdate.clone()),
    ];
    if let Some(t) = session_token {
        headers.push(("x-amz-security-token".into(), t.into()));
    }
    for (k, v) in extra_headers {
        headers.push((k.to_ascii_lowercase(), v.trim().to_string()));
    }
    headers.sort_by(|a, b| a.0.cmp(&b.0));
    let canon_headers = headers
        .iter()
        .map(|(k, v)| format!("{k}:{v}\n"))
        .collect::<String>();
    let signed_headers = headers
        .iter()
        .map(|(k, _)| k.as_str())
        .collect::<Vec<_>>()
        .join(";");

    let canon_req = format!(
        "{method}\n{}\n{canon_query}\n{canon_headers}\n{signed_headers}\n{payload_hash}",
        enc_path(path)
    );
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amzdate}\n{scope}\n{}",
        sha256_hex(canon_req.as_bytes())
    );
    let signature = hex(&hmac_sha256(
        &signing_key(secret_key, &date, region),
        string_to_sign.as_bytes(),
    ));

    let auth = format!(
        "AWS4-HMAC-SHA256 Credential={access_key}/{scope}, SignedHeaders={signed_headers}, Signature={signature}"
    );
    let mut out = vec![
        ("x-amz-date".to_string(), amzdate),
        ("x-amz-content-sha256".to_string(), payload_hash.to_string()),
    ];
    if let Some(t) = session_token {
        out.push(("x-amz-security-token".to_string(), t.to_string()));
    }
    (out, auth)
}

// ---------------------------------------------------------------- config

/// Connection settings for one S3 session.
#[derive(Debug, Clone)]
pub struct S3Config {
    /// Base endpoint URL, e.g. `https://s3.us-west-2.amazonaws.com` or
    /// `http://127.0.0.1:9000` (MinIO dev servers are often plain http).
    pub endpoint: String,
    pub bucket: String,
    /// Signing region (empty → `us-east-1`).
    pub region: String,
    pub access_key: String,
    pub secret_key: String,
    /// STS temporary-credential token, if any.
    pub session_token: Option<String>,
    /// Path-style addressing (`/{bucket}/{key}`) instead of virtual-host
    /// (`{bucket}.{host}/{key}`) — what most S3-compatible servers need.
    pub path_style: bool,
    /// Session root inside the bucket (key prefix, no leading/trailing `/`).
    pub root_prefix: Option<String>,
    /// Optional outbound proxy (same shape as the other adapters).
    pub proxy: Option<crate::proxy::ProxyConfig>,
}

fn normalize_key(s: &str) -> String {
    s.split('/')
        .filter(|seg| !seg.is_empty() && *seg != ".")
        .collect::<Vec<_>>()
        .join("/")
}

/// Signed HTTP client + endpoint knowledge for one S3 session.
pub struct S3Proto {
    cfg: S3Config,
    client: Client,
    scheme: String,
    /// `host` or `host:port` (no scheme) — the Host header / URL authority.
    hostport: String,
}

impl S3Proto {
    pub fn new(cfg: &S3Config) -> Result<Self> {
        let url = reqwest::Url::parse(&cfg.endpoint)
            .map_err(|e| ProtoError::Protocol(format!("s3 endpoint: {e}")))?;
        let scheme = url.scheme().to_string();
        if scheme != "http" && scheme != "https" {
            return Err(ProtoError::Protocol(format!(
                "s3 endpoint: unsupported scheme {scheme}"
            )));
        }
        if cfg.bucket.trim().is_empty() {
            return Err(ProtoError::Protocol("s3: bucket is required".into()));
        }
        if cfg.access_key.trim().is_empty() || cfg.secret_key.is_empty() {
            return Err(ProtoError::Protocol("s3: access key and secret are required".into()));
        }
        let host = url
            .host_str()
            .ok_or_else(|| ProtoError::Protocol("s3 endpoint: no host".into()))?;
        let hostport = match url.port_or_known_default() {
            Some(p) => format!("{host}:{p}"),
            None => host.to_string(),
        };
        // No total timeout: large files stream for as long as they need.
        let mut builder = Client::builder()
            .connect_timeout(std::time::Duration::from_secs(15))
            // S3 redirects (region mismatch) would break the signature;
            // surface them as a clear error instead of following blindly.
            .redirect(reqwest::redirect::Policy::none());
        if let Some(proxy) = &cfg.proxy {
            builder = builder.proxy(
                reqwest::Proxy::all(proxy.reqwest_url())
                    .map_err(|e| ProtoError::Protocol(format!("s3 proxy: {e}")))?,
            );
        }
        let client = builder
            .build()
            .map_err(|e| ProtoError::Protocol(format!("s3 client: {e}")))?;
        let mut cfg = cfg.clone();
        if cfg.region.trim().is_empty() {
            cfg.region = "us-east-1".into();
        }
        cfg.bucket = cfg.bucket.trim().to_string();
        if let Some(rp) = &cfg.root_prefix {
            let n = normalize_key(rp);
            cfg.root_prefix = if n.is_empty() { None } else { Some(n) };
        }
        Ok(Self {
            cfg,
            client,
            scheme,
            hostport,
        })
    }

    /// Session-relative path → bucket key (root prefix applied, normalized).
    fn key_for(&self, p: &Path) -> String {
        let rel = normalize_key(&p.to_string_lossy());
        match &self.cfg.root_prefix {
            Some(rp) if rel.is_empty() => rp.clone(),
            Some(rp) => format!("{rp}/{rel}"),
            None => rel,
        }
    }

    /// URI path for signing + the request line (already percent-encoded).
    fn uri_for(&self, key: &str) -> String {
        let bucket = percent_encode(&self.cfg.bucket, false);
        if self.cfg.path_style {
            if key.is_empty() {
                format!("/{bucket}")
            } else {
                format!("/{bucket}/{}", enc_path(key))
            }
        } else if key.is_empty() {
            "/".to_string()
        } else {
            format!("/{}", enc_path(key))
        }
    }

    fn host_for(&self) -> String {
        if self.cfg.path_style {
            self.hostport.clone()
        } else {
            format!("{}.{}", self.cfg.bucket, self.hostport)
        }
    }

    /// Send one signed request. Non-success statuses become [`ProtoError`]
    /// (consumed error XML included); redirects are refused (see `new`).
    async fn send(
        &self,
        method: Method,
        key: &str,
        query: &BTreeMap<String, String>,
        body: Option<Vec<u8>>,
        extra: &[(&str, &str)],
    ) -> Result<reqwest::Response> {
        let payload_hash = match &body {
            Some(b) => sha256_hex(b),
            None => EMPTY_SHA256.to_string(),
        };
        self.send_signed(method, key, query, &payload_hash, extra, body)
            .await
    }

    /// Full URL for a key + query (canonical encoding, sorted pairs).
    fn build_url(&self, key: &str, query: &BTreeMap<String, String>) -> String {
        let qs = query
            .iter()
            .map(|(k, v)| {
                format!(
                    "{}={}",
                    percent_encode(k, false),
                    percent_encode(v, false)
                )
            })
            .collect::<Vec<_>>()
            .join("&");
        format!(
            "{}://{}{}{}",
            self.scheme,
            self.host_for(),
            self.uri_for(key),
            if qs.is_empty() {
                String::new()
            } else {
                format!("?{qs}")
            }
        )
    }

    /// Redirects are refused (they would break the signature); non-success
    /// statuses become [`ProtoError`] via the consumed error XML.
    async fn check_status(
        method_name: &str,
        resp: reqwest::Response,
    ) -> Result<reqwest::Response> {
        let code = resp.status();
        if code.is_redirection() {
            return Err(ProtoError::Protocol(format!(
                "s3 {method_name}: server redirected ({code}) — check endpoint/region and path-style setting"
            )));
        }
        if !code.is_success() {
            return Err(Self::err_from(resp).await);
        }
        Ok(resp)
    }

    /// The fixed-body send path: hash the body, sign, send, check status.
    async fn send_signed(
        &self,
        method: Method,
        key: &str,
        query: &BTreeMap<String, String>,
        payload_hash: &str,
        extra: &[(&str, &str)],
        body: Option<Vec<u8>>,
    ) -> Result<reqwest::Response> {
        let (hdrs, auth) = sign_request(
            &self.cfg.access_key,
            &self.cfg.secret_key,
            self.cfg.session_token.as_deref(),
            &self.cfg.region,
            method.as_str(),
            &self.host_for(),
            &self.uri_for(key),
            query,
            extra,
            payload_hash,
            SystemTime::now(),
        );
        let url = self.build_url(key, query);
        let mname = method.as_str().to_string();
        let mut req = self.client.request(method, &url);
        for (k, v) in &hdrs {
            req = req.header(k.clone(), v.clone());
        }
        req = req.header("Authorization", auth);
        for (k, v) in extra {
            req = req.header(*k, *v);
        }
        if let Some(b) = body {
            req = req.body(b);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| ProtoError::Protocol(format!("s3 {mname}: {e}")))?;
        Self::check_status(&mname, resp).await
    }

    /// Map an error response (status + S3 error XML) onto [`ProtoError`].
    async fn err_from(resp: reqwest::Response) -> ProtoError {
        let code = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let ecode = xml_first_text(&body, "Code").unwrap_or_default();
        let detail = if ecode.is_empty() {
            format!("HTTP {code}")
        } else {
            format!("{ecode} (HTTP {code})")
        };
        match code {
            s if s == StatusCode::FORBIDDEN => match ecode.as_str() {
                "SignatureDoesNotMatch" | "InvalidAccessKeyId" | "ExpiredToken"
                | "IncompleteSignature" | "AccessDenied" => {
                    // AccessDenied can be a bucket policy, but from the
                    // client's side both read as "credentials are not enough".
                    if ecode == "AccessDenied" {
                        ProtoError::Denied(detail)
                    } else {
                        ProtoError::Auth(detail)
                    }
                }
                _ => ProtoError::Denied(detail),
            },
            s if s == StatusCode::NOT_FOUND => ProtoError::NotFound(detail),
            StatusCode::CONFLICT => ProtoError::Protocol(format!("s3: conflict — {detail}")),
            s if s.is_client_error() => ProtoError::Protocol(format!("s3: {detail}")),
            s if s.is_server_error() => ProtoError::Protocol(format!("s3: server error — {detail}")),
            _ => ProtoError::Protocol(format!("s3: unexpected HTTP {code}")),
        }
    }

    /// All keys under `prefix` (no delimiter), paginated.
    async fn list_all_keys(&self, prefix: &str) -> Result<Vec<String>> {
        let mut keys = Vec::new();
        let mut continuation: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let mut q = BTreeMap::new();
            q.insert("list-type".into(), "2".into());
            if !prefix.is_empty() {
                q.insert("prefix".into(), prefix.to_string());
            }
            if let Some(t) = &continuation {
                q.insert("continuation-token".into(), t.clone());
            }
            let resp = self.send(Method::GET, "", &q, None, &[]).await?;
            let xml = resp.text().await.map_err(|e| {
                ProtoError::Protocol(format!("s3 list body: {e}"))
            })?;
            let page = parse_list_bucket_result(&xml)?;
            keys.extend(page.objects.into_iter().map(|o| o.key));
            if !page.truncated {
                break;
            }
            continuation = page.next_token;
        }
        Ok(keys)
    }

    async fn delete_key(&self, key: &str) -> Result<()> {
        self.send(Method::DELETE, key, &BTreeMap::new(), None, &[])
            .await?;
        Ok(())
    }

    /// Batch delete (DeleteObjects, ≤1000 keys per call).
    async fn delete_batch(&self, keys: &[String]) -> Result<()> {
        let mut xml = String::from("<Delete>");
        for k in keys {
            xml.push_str(&format!(
                "<Object><Key>{}</Key></Object>",
                quick_xml::escape::escape(k)
            ));
        }
        xml.push_str("</Delete>");
        let body = xml.into_bytes();
        // S3 requires Content-MD5 on DeleteObjects (servers 400 without it).
        use base64::Engine as _;
        let md5 = base64::engine::general_purpose::STANDARD.encode(md5::compute(&body).0);
        let mut q = BTreeMap::new();
        q.insert("delete".into(), String::new());
        self.send(
            Method::POST,
            "",
            &q,
            Some(body),
            &[
                ("content-type", "application/xml"),
                ("content-md5", &md5),
            ],
        )
        .await?;
        Ok(())
    }

    /// Multipart upload for files ≥ [`MPU_THRESHOLD`].
    async fn upload_multipart(
        &self,
        file: tokio::fs::File,
        key: &str,
        len: u64,
        mut on_bytes: Box<dyn FnMut(u64) -> bool + Send>,
    ) -> Result<u64> {
        let part_size = std::cmp::min(
            std::cmp::max(MPU_MIN_PART, len.div_ceil(MPU_MAX_PARTS)),
            PART_CAP,
        );
        if part_size * MPU_MAX_PARTS < len {
            return Err(ProtoError::Protocol(format!(
                "s3: file too large for multipart upload (10 000 parts × 32 MiB cap ≈ 312 GiB)"
            )));
        }
        // 1. Create the upload.
        let mut q = BTreeMap::new();
        q.insert("uploads".into(), String::new());
        let resp = self.send(Method::POST, key, &q, None, &[]).await?;
        let xml = resp.text().await.map_err(|e| {
            ProtoError::Protocol(format!("s3 multipart create: {e}"))
        })?;
        let upload_id = xml_first_text(&xml, "UploadId")
            .ok_or_else(|| ProtoError::Protocol("s3 multipart: no UploadId in response".into()))?;

        // 2. Upload the parts (buffered — parts are ≤ PART_CAP).
        let mut parts: Vec<(u32, String)> = Vec::new();
        let mut reader = file;
        let result = self
            .upload_parts(&mut reader, key, &upload_id, len, part_size, &mut parts, &mut on_bytes)
            .await;
        if let Err(e) = result {
            // Best-effort abort so the bucket doesn't keep orphaned parts.
            let mut aq = BTreeMap::new();
            aq.insert("uploadId".into(), upload_id.clone());
            let _ = self.send(Method::DELETE, key, &aq, None, &[]).await;
            return Err(e);
        }

        // 3. Complete.
        let mut body = String::from("<CompleteMultipartUpload>");
        for (pn, etag) in &parts {
            body.push_str(&format!(
                "<Part><PartNumber>{pn}</PartNumber><ETag>{etag}</ETag></Part>"
            ));
        }
        body.push_str("</CompleteMultipartUpload>");
        let mut q = BTreeMap::new();
        q.insert("uploadId".into(), upload_id);
        self.send(
            Method::POST,
            key,
            &q,
            Some(body.into_bytes()),
            &[("content-type", "application/xml")],
        )
        .await?;
        Ok(len)
    }

    #[allow(clippy::too_many_arguments)]
    async fn upload_parts(
        &self,
        reader: &mut tokio::fs::File,
        key: &str,
        upload_id: &str,
        len: u64,
        part_size: u64,
        parts: &mut Vec<(u32, String)>,
        on_bytes: &mut Box<dyn FnMut(u64) -> bool + Send>,
    ) -> Result<()> {
        use tokio::io::AsyncReadExt;
        let mut offset = 0u64;
        let mut part_number = 1u32;
        while offset < len {
            let n = std::cmp::min(part_size, len - offset);
            let mut buf = vec![0u8; n as usize];
            reader.read_exact(&mut buf).await?;
            // Cancellation is checked at part boundaries (progress for
            // multipart is per-part — streaming parts is a follow-up).
            if !(on_bytes)(n) {
                return Err(ProtoError::Io(std::io::Error::from(
                    std::io::ErrorKind::Interrupted,
                )));
            }
            let mut pq = BTreeMap::new();
            pq.insert("partNumber".into(), part_number.to_string());
            pq.insert("uploadId".into(), upload_id.to_string());
            let resp = self
                .send(
                    Method::PUT,
                    key,
                    &pq,
                    Some(buf),
                    &[("content-type", "application/octet-stream")],
                )
                .await?;
            let etag = resp
                .headers()
                .get(reqwest::header::ETAG)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("\"\"")
                .to_string();
            parts.push((part_number, etag));
            offset += n;
            part_number += 1;
        }
        Ok(())
    }
}

// ------------------------------------------------------------- xml utils

/// First text content of `<tag>…</tag>` anywhere in the document.
fn xml_first_text(xml: &str, tag: &str) -> Option<String> {
    use quick_xml::events::Event;
    use quick_xml::Reader;
    let mut r = Reader::from_str(xml);
    let mut inside = false;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) if e.name().as_ref() == tag.as_bytes() => inside = true,
            Ok(Event::Text(e)) if inside => {
                let raw = std::str::from_utf8(e.as_ref()).unwrap_or("");
                return quick_xml::escape::unescape(raw)
                    .ok()
                    .map(|c| c.into_owned())
            }
            Ok(Event::Empty(e)) if e.name().as_ref() == tag.as_bytes() => return Some(String::new()),
            Ok(Event::Eof) => return None,
            Err(_) => return None,
            _ => {}
        }
    }
}

struct ListedObject {
    key: String,
    size: u64,
    modified: Option<SystemTime>,
}

struct ListPage {
    objects: Vec<ListedObject>,
    prefixes: Vec<String>,
    truncated: bool,
    next_token: Option<String>,
}

/// Parse a ListObjectsV2 (`ListBucketResult`) response.
fn parse_list_bucket_result(xml: &str) -> Result<ListPage> {
    use quick_xml::events::Event;
    use quick_xml::Reader;
    let mut r = Reader::from_str(xml);
    let mut out = ListPage {
        objects: Vec::new(),
        prefixes: Vec::new(),
        truncated: false,
        next_token: None,
    };
    let mut stack: Vec<String> = Vec::new();
    let mut cur: Option<ListedObject> = None;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if name == "Contents" {
                    cur = Some(ListedObject {
                        key: String::new(),
                        size: 0,
                        modified: None,
                    });
                }
                stack.push(name);
            }
            Ok(Event::Text(e)) => {
                let raw = std::str::from_utf8(e.as_ref())
                    .map_err(|e| ProtoError::Protocol(format!("s3 xml: {e}")))?;
                let text = quick_xml::escape::unescape(raw)
                    .map_err(|e| ProtoError::Protocol(format!("s3 xml: {e}")))?
                    .into_owned();
                let parent = stack.last().cloned().unwrap_or_default();
                match parent.as_str() {
                    "Key" if cur.is_some() => cur.as_mut().unwrap().key = text,
                    "Size" if cur.is_some() => {
                        cur.as_mut().unwrap().size = text.trim().parse().unwrap_or(0)
                    }
                    "LastModified" if cur.is_some() => {
                        cur.as_mut().unwrap().modified = iso8601_to_systemtime(&text)
                    }
                    "Prefix" if stack.iter().any(|s| s == "CommonPrefixes") => {
                        out.prefixes.push(text)
                    }
                    "IsTruncated" => out.truncated = text.trim() == "true",
                    "NextContinuationToken" => out.next_token = Some(text),
                    _ => {}
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if name == "Contents" {
                    if let Some(o) = cur.take() {
                        out.objects.push(o);
                    }
                }
                stack.pop();
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(ProtoError::Protocol(format!("s3 xml: {e}"))),
            _ => {}
        }
    }
    Ok(out)
}

// ------------------------------------------------------------- Proto impl

#[async_trait]
impl Proto for S3Proto {
    fn kind(&self) -> ProtoKind {
        ProtoKind::S3
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            resume_download: true, // Range GET
            // Multipart resume (ListParts + continue) is a follow-up.
            resume_upload: false,
            mkdir: true, // prefix marker object
            remove: true,
            rename: true, // CopyObject + delete (≤5 GiB)
            symlinks: false,
            set_mode: false,
            server_side_search: false,
            locks: false,
        }
    }

    async fn list(&self, dir: &Path) -> Result<Vec<Entry>> {
        let key = self.key_for(dir);
        let prefix = if key.is_empty() {
            String::new()
        } else {
            format!("{key}/")
        };
        let mut continuation: Option<String> = None;
        let mut out: Vec<Entry> = Vec::new();
        for _ in 0..MAX_PAGES {
            let mut q = BTreeMap::new();
            q.insert("list-type".into(), "2".into());
            q.insert("delimiter".into(), "/".into());
            if !prefix.is_empty() {
                q.insert("prefix".into(), prefix.clone());
            }
            if let Some(t) = &continuation {
                q.insert("continuation-token".into(), t.clone());
            }
            let resp = self.send(Method::GET, "", &q, None, &[]).await?;
            let xml = resp
                .text()
                .await
                .map_err(|e| ProtoError::Protocol(format!("s3 list body: {e}")))?;
            let page = parse_list_bucket_result(&xml)?;
            for o in page.objects {
                // Session-relative key: strip the listed dir's prefix.
                let rel = o
                    .key
                    .strip_prefix(&prefix)
                    .unwrap_or(&o.key)
                    .trim_matches('/')
                    .to_string();
                if rel.is_empty() {
                    continue; // the directory's own marker object
                }
                let name = rel.rsplit('/').next().unwrap_or(&rel).to_string();
                if name.is_empty() {
                    continue;
                }
                out.push(Entry {
                    name,
                    path: PathBuf::from(&rel),
                    is_dir: false,
                    size: o.size,
                    modified: o.modified,
                    mode: 0,
                    is_symlink: false,
                });
            }
            for p in page.prefixes {
                let rel = p
                    .strip_prefix(&prefix)
                    .unwrap_or(&p)
                    .trim_matches('/')
                    .to_string();
                if rel.is_empty() {
                    continue;
                }
                let name = rel.rsplit('/').next().unwrap_or(&rel).to_string();
                if name.is_empty() {
                    continue;
                }
                out.push(Entry {
                    name,
                    path: PathBuf::from(&rel),
                    is_dir: true,
                    size: 0,
                    modified: None,
                    mode: 0,
                    is_symlink: false,
                });
            }
            if !page.truncated {
                break;
            }
            continuation = page.next_token;
            if continuation.is_none() {
                break;
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    async fn stat(&self, path: &Path) -> Result<Entry> {
        let key = self.key_for(path);
        if key.is_empty() {
            // The session root always "exists".
            return Ok(Entry {
                name: "/".into(),
                path: PathBuf::from("/"),
                is_dir: true,
                size: 0,
                modified: None,
                mode: 0,
                is_symlink: false,
            });
        }
        match self
            .send(Method::HEAD, &key, &BTreeMap::new(), None, &[])
            .await
        {
            Ok(resp) => {
                let size = resp
                    .headers()
                    .get(reqwest::header::CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                let modified = resp
                    .headers()
                    .get(reqwest::header::LAST_MODIFIED)
                    .and_then(|v| v.to_str().ok())
                    .and_then(http_date_to_systemtime);
                let rel = normalize_key(&path.to_string_lossy());
                let name = rel.rsplit('/').next().unwrap_or(&rel).to_string();
                Ok(Entry {
                    name,
                    path: PathBuf::from(rel),
                    is_dir: false,
                    size,
                    modified,
                    mode: 0,
                    is_symlink: false,
                })
            }
            Err(ProtoError::NotFound(_)) => {
                // Directory probe: any key under "{key}/" means the prefix
                // exists (markers included).
                let mut q = BTreeMap::new();
                q.insert("list-type".into(), "2".into());
                q.insert("prefix".into(), format!("{key}/"));
                q.insert("max-keys".into(), "1".into());
                match self.send(Method::GET, "", &q, None, &[]).await {
                    Ok(resp) => {
                        let xml = resp.text().await.unwrap_or_default();
                        let page = parse_list_bucket_result(&xml)?;
                        if page.objects.is_empty() && page.prefixes.is_empty() {
                            Err(ProtoError::NotFound(path.to_string_lossy().into_owned()))
                        } else {
                            let rel = normalize_key(&path.to_string_lossy());
                            let name = rel.rsplit('/').next().unwrap_or(&rel).to_string();
                            Ok(Entry {
                                name,
                                path: PathBuf::from(rel),
                                is_dir: true,
                                size: 0,
                                modified: None,
                                mode: 0,
                                is_symlink: false,
                            })
                        }
                    }
                    Err(_) => Err(ProtoError::NotFound(path.to_string_lossy().into_owned())),
                }
            }
            Err(e) => Err(e),
        }
    }

    async fn mkdir(&self, dir: &Path) -> Result<()> {
        let key = self.key_for(dir);
        if key.is_empty() {
            return Err(ProtoError::Protocol("s3: cannot mkdir the bucket root".into()));
        }
        // Zero-byte marker object "dir/" — idempotent.
        self.send(Method::PUT, &format!("{key}/"), &BTreeMap::new(), Some(Vec::new()), &[])
            .await?;
        Ok(())
    }

    async fn remove(&self, path: &Path) -> Result<()> {
        let key = self.key_for(path);
        if key.is_empty() {
            return Err(ProtoError::Protocol("s3: cannot remove the bucket root".into()));
        }
        // File first.
        match self
            .send(Method::HEAD, &key, &BTreeMap::new(), None, &[])
            .await
        {
            Ok(_) => {
                self.delete_key(&key).await?;
                return Ok(());
            }
            Err(ProtoError::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
        // Directory: every key under "{key}/" (includes the marker).
        let keys = self.list_all_keys(&format!("{key}/")).await?;
        if keys.is_empty() {
            return Err(ProtoError::NotFound(path.to_string_lossy().into_owned()));
        }
        for chunk in keys.chunks(1000) {
            self.delete_batch(chunk).await?;
        }
        Ok(())
    }

    async fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        let src = self.key_for(from);
        let dst = self.key_for(to);
        if src.is_empty() || dst.is_empty() {
            return Err(ProtoError::Protocol("s3: rename needs concrete keys".into()));
        }
        let resp = self
            .send(Method::HEAD, &src, &BTreeMap::new(), None, &[])
            .await
            .map_err(|e| match e {
                ProtoError::NotFound(_) => ProtoError::NotFound(from.to_string_lossy().into_owned()),
                other => other,
            })?;
        let len: u64 = resp
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        if len > COPY_LIMIT {
            return Err(ProtoError::Protocol(
                "s3: server-side copy is limited to 5 GiB per object".into(),
            ));
        }
        let copy_source = format!(
            "/{}/{}",
            percent_encode(&self.cfg.bucket, false),
            enc_path(&src)
        );
        // Empty body (not `None`): some servers 411 bodyless PUTs.
        self.send(
            Method::PUT,
            &dst,
            &BTreeMap::new(),
            Some(Vec::new()),
            &[("x-amz-copy-source", &copy_source)],
        )
        .await?;
        self.delete_key(&src).await?;
        Ok(())
    }

    async fn read_range(&self, path: &Path, offset: u64, len: u64) -> Result<Vec<u8>> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let range = format!("bytes={}-{}", offset, offset + len - 1);
        let resp = self
            .send(
                Method::GET,
                &self.key_for(path),
                &BTreeMap::new(),
                None,
                &[("range", &range)],
            )
            .await?;
        let mut out = Vec::with_capacity(len as usize);
        let mut stream = resp;
        while let Some(chunk) = stream
            .chunk()
            .await
            .map_err(|e| ProtoError::Protocol(format!("s3 read_range: {e}")))?
        {
            out.extend_from_slice(&chunk);
            if out.len() as u64 >= len {
                break;
            }
        }
        out.truncate(len as usize);
        Ok(out)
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
        let range = format!("bytes={offset}-");
        let mut resp = self
            .send(
                Method::GET,
                &self.key_for(remote),
                &BTreeMap::new(),
                None,
                &[("range", &range)],
            )
            .await?;
        let code = resp.status();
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
            .map_err(|e| ProtoError::Protocol(format!("s3 download: {e}")))?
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
        mut on_bytes: Box<dyn FnMut(u64) -> bool + Send>,
    ) -> Result<u64> {
        let file = tokio::fs::File::open(src).await?;
        let len = file.metadata().await.map(|m| m.len()).unwrap_or(0);
        let key = self.key_for(remote);
        if key.is_empty() {
            return Err(ProtoError::Protocol("s3: cannot upload to the bucket root".into()));
        }
        if len < MPU_THRESHOLD {
            // Small file: buffer it (≤8 MiB) so the PUT carries a
            // Content-Length and a real payload hash. Some S3-compatible
            // servers reject unknown-length/chunked PUTs with 411.
            use tokio::io::AsyncReadExt;
            let mut buf = Vec::with_capacity(len as usize);
            let mut reader = file;
            let mut chunk = vec![0u8; CHUNK];
            loop {
                let n = reader.read(&mut chunk).await?;
                if n == 0 {
                    break;
                }
                // Cancellation check while reading (progress is per chunk).
                if !(on_bytes)(n as u64) {
                    return Err(ProtoError::Io(std::io::Error::from(
                        std::io::ErrorKind::Interrupted,
                    )));
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            self.send(
                Method::PUT,
                &key,
                &BTreeMap::new(),
                Some(buf),
                &[("content-type", "application/octet-stream")],
            )
            .await?;
            return Ok(len);
        }
        self.upload_multipart(file, &key, len, on_bytes).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Vectors below were generated on the dev host with `date -u` and
    // `openssl dgst` — not from memory.

    #[test]
    fn amz_dates_vectors() {
        let t = |s: u64| UNIX_EPOCH + Duration::from_secs(s);
        assert_eq!(amz_dates(t(0)), ("19700101".into(), "19700101T000000Z".into()));
        assert_eq!(
            amz_dates(t(1699999999)),
            ("20231114".into(), "20231114T221319Z".into())
        );
        assert_eq!(
            amz_dates(t(1764892800)),
            ("20251205".into(), "20251205T000000Z".into())
        );
        // 2000 was a leap year; 2100 is not.
        assert_eq!(
            amz_dates(t(951782400)),
            ("20000229".into(), "20000229T000000Z".into())
        );
        assert_eq!(
            amz_dates(t(4102444800)),
            ("21000101".into(), "21000101T000000Z".into())
        );
    }

    #[test]
    fn civil_day_anchors() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11017);
        assert_eq!(days_from_civil(1994, 11, 6), 9075);
        assert_eq!(days_from_civil(2026, 12, 7), 20794);
        assert_eq!(days_from_civil(2015, 8, 30), 16677);
        assert_eq!(days_from_civil(1969, 12, 31), -1);
        // Round-trip across a wide range.
        for d in [-100_000i64, -1, 0, 1, 20_794, 47_000, 100_000] {
            let (y, m, dd) = civil_from_days(d);
            assert_eq!(days_from_civil(y, m, dd), d, "day {d}");
        }
    }

    #[test]
    fn iso8601_vectors() {
        let t = iso8601_to_systemtime("2026-12-07T12:00:00.000Z").unwrap();
        assert_eq!(
            t.duration_since(UNIX_EPOCH).unwrap().as_secs(),
            1796644800
        );
        let t = iso8601_to_systemtime("2015-08-30T12:36:00Z").unwrap();
        assert_eq!(
            t.duration_since(UNIX_EPOCH).unwrap().as_secs(),
            1440938160
        );
        assert!(iso8601_to_systemtime("not a date").is_none());
    }

    #[test]
    fn http_date_vectors() {
        let t = http_date_to_systemtime("Sun, 06 Nov 1994 08:49:37 GMT").unwrap();
        assert_eq!(
            t.duration_since(UNIX_EPOCH).unwrap().as_secs(),
            784111777
        );
        assert!(http_date_to_systemtime("garbage").is_none());
    }

    #[test]
    fn hmac_and_sha_vectors() {
        // openssl dgst -sha256 -hmac "key" over the fox sentence.
        assert_eq!(
            hex(&hmac_sha256(b"key", b"The quick brown fox jumps over the lazy dog")),
            "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
        );
        assert_eq!(sha256_hex(b""), EMPTY_SHA256);
    }

    #[test]
    fn percent_encoding_rules() {
        assert_eq!(percent_encode("a b/c~d-e_f.g", true), "a%20b/c~d-e_f.g");
        assert_eq!(percent_encode("a b/c", false), "a%20b%2Fc");
        assert_eq!(percent_encode("ä", false), "%C3%A4");
        assert_eq!(percent_encode("k+v=1", false), "k%2Bv%3D1");
        assert_eq!(enc_path("a/b c/d"), "a/b%20c/d");
    }

    #[test]
    fn sign_request_shape_and_determinism() {
        let now = UNIX_EPOCH + Duration::from_secs(1764892800); // 20251205T000000Z
        let mut q = BTreeMap::new();
        q.insert("list-type".into(), "2".into());
        q.insert("prefix".into(), "a b/".into());
        let (h1, a1) = sign_request(
            "AKID", "secret", None, "us-east-1", "GET", "s3.example.com:9000",
            "/bucket/key", &q, &[], EMPTY_SHA256, now,
        );
        // Same inputs in a different insertion order must sign identically
        // (BTreeMap canonicalises).
        let mut q2 = BTreeMap::new();
        q2.insert("prefix".into(), "a b/".into());
        q2.insert("list-type".into(), "2".into());
        let (_, a2) = sign_request(
            "AKID", "secret", None, "us-east-1", "GET", "s3.example.com:9000",
            "/bucket/key", &q2, &[], EMPTY_SHA256, now,
        );
        assert_eq!(a1, a2);
        assert!(a1.starts_with(
            "AWS4-HMAC-SHA256 Credential=AKID/20251205/us-east-1/s3/aws4_request, SignedHeaders="
        ));
        let sig = a1.rsplit("Signature=").next().unwrap();
        assert_eq!(sig.len(), 64);
        assert!(sig.chars().all(|c| c.is_ascii_hexdigit()));
        // The returned headers carry the date + payload hash.
        let get = |k: &str| h1.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        assert_eq!(get("x-amz-date").unwrap(), "20251205T000000Z");
        assert_eq!(get("x-amz-content-sha256").unwrap(), EMPTY_SHA256);
    }

    #[test]
    fn list_result_parsing() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">
  <Name>skiff-test</Name><Prefix>data/</Prefix><KeyCount>3</KeyCount>
  <IsTruncated>true</IsTruncated>
  <NextContinuationToken>token/1+2=3</NextContinuationToken>
  <Contents><Key>data/a.txt</Key><LastModified>2026-12-07T12:00:00.000Z</LastModified><ETag>"x"</ETag><Size>12</Size><StorageClass>STANDARD</StorageClass></Contents>
  <Contents><Key>data/b.bin</Key><LastModified>2026-12-06T01:02:03.000Z</LastModified><ETag>"y"</ETag><Size>3456</Size></Contents>
  <CommonPrefixes><Prefix>data/sub/</Prefix></CommonPrefixes>
</ListBucketResult>"#;
        let page = parse_list_bucket_result(xml).unwrap();
        assert_eq!(page.objects.len(), 2);
        assert_eq!(page.objects[0].key, "data/a.txt");
        assert_eq!(page.objects[0].size, 12);
        assert_eq!(page.objects[1].size, 3456);
        assert_eq!(
            page.objects[0].modified.unwrap().duration_since(UNIX_EPOCH).unwrap().as_secs(),
            1796644800
        );
        assert_eq!(page.prefixes, vec!["data/sub/".to_string()]);
        assert!(page.truncated);
        assert_eq!(page.next_token.as_deref(), Some("token/1+2=3"));
    }

    #[test]
    fn error_xml_extraction() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>SignatureDoesNotMatch</Code><Message>The request signature we calculated does not match.</Message></Error>"#;
        assert_eq!(
            xml_first_text(xml, "Code").as_deref(),
            Some("SignatureDoesNotMatch")
        );
        assert!(xml_first_text("<NoError/>", "Code").is_none());
    }

    #[test]
    fn key_normalization() {
        assert_eq!(normalize_key("/a//b/"), "a/b");
        assert_eq!(normalize_key("./a"), "a");
        assert_eq!(normalize_key(""), "");
        let cfg = S3Config {
            endpoint: "http://127.0.0.1:9000".into(),
            bucket: "bk".into(),
            region: String::new(),
            access_key: "k".into(),
            secret_key: "s".into(),
            session_token: None,
            path_style: true,
            root_prefix: Some("/rp/".into()),
            proxy: None,
        };
        let p = S3Proto::new(&cfg).unwrap();
        assert_eq!(p.cfg.region, "us-east-1");
        assert_eq!(p.cfg.root_prefix.as_deref(), Some("rp"));
        assert_eq!(p.key_for(Path::new("/")), "rp");
        assert_eq!(p.key_for(Path::new("a/b")), "rp/a/b");
        let k = p.key_for(Path::new("a/b c"));
        assert_eq!(k, "rp/a/b c");
        assert_eq!(p.uri_for(&k), "/bk/rp/a/b%20c");
        assert_eq!(p.host_for(), "127.0.0.1:9000");
    }

    #[test]
    fn config_validation() {
        let mut cfg = S3Config {
            endpoint: "http://127.0.0.1:9000".into(),
            bucket: "bk".into(),
            region: String::new(),
            access_key: "k".into(),
            secret_key: "s".into(),
            session_token: None,
            path_style: true,
            root_prefix: None,
            proxy: None,
        };
        assert!(S3Proto::new(&cfg).is_ok());
        cfg.bucket = " ".into();
        assert!(S3Proto::new(&cfg).is_err());
        cfg.bucket = "bk".into();
        cfg.endpoint = "ftp://x".into();
        assert!(S3Proto::new(&cfg).is_err());
        cfg.endpoint = "not a url".into();
        assert!(S3Proto::new(&cfg).is_err());
    }
}
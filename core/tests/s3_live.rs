//! Live S3 adapter test against a real S3-compatible server.
//!
//! Env-gated like the other live harnesses (external infrastructure):
//! set `SKIFF_S3_ENDPOINT` (e.g. `http://127.0.0.1:9000`),
//! `SKIFF_S3_ACCESS`, `SKIFF_S3_SECRET`, `SKIFF_S3_BUCKET` to run; the
//! tests skip when any is unset.
//!
//! Dev recipe (throwaway server, credentials never leave this machine):
//!   podman run -d --name skiff-s3-test --network=container:skiff-dev \
//!     -v /tmp/skiff-s3-data:/data:Z \
//!     -e MINIO_ROOT_USER=skiff -e MINIO_ROOT_PASSWORD=skiff-s…cret \
//!     docker.io/pgsty/silo:RELEASE.2026-11-12T00-00-00Z \
//!     server /data --address 127.0.0.1:9000
//!   # (MinIO dropped its Docker Hub/quay `latest` tags in 2025; the pgsty
//!   //  fork tracks releases. Any S3-compatible server works.)
//!   SKIFF_S3_ENDPOINT=http://127.0.0.1:9000 \
//!   SKIFF_S3_ACCESS=skiff SKIFF_S3_SECRET=skiff-s…test \
//!   SKIFF_S3_BUCKET=skiff-test \
//!   cargo test -p skiff-core --test s3_live
//!
//! This is the real SigV4 validation: the server rejects a bad signature
//! with SignatureDoesNotMatch, so a green run proves the signing chain.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use skiff_core::adapters::s3::{sha256_hex, sign_request, EMPTY_SHA256, MPU_THRESHOLD};
use skiff_core::adapters::s3::{S3Config, S3Proto};
use skiff_core::proto::{Proto, ProtoError, TransferOpts};

/// Payload shared by the transfer tests (same shape as webdav_live).
fn payload() -> Vec<u8> {
    (0..(256 * 1024)).map(|i| (i % 251) as u8).collect()
}

/// A payload above the multipart threshold (9 MiB → ≥2 parts).
fn big_payload() -> Vec<u8> {
    (0..(9 * 1024 * 1024)).map(|i| (i % 251) as u8).collect()
}

struct Env {
    endpoint: String,
    bucket: String,
    access: String,
    secret: String,
}

fn env_cfg() -> Option<Env> {
    Some(Env {
        endpoint: std::env::var("SKIFF_S3_ENDPOINT").ok()?,
        bucket: std::env::var("SKIFF_S3_BUCKET").ok()?,
        access: std::env::var("SKIFF_S3_ACCESS").ok()?,
        secret: std::env::var("SKIFF_S3_SECRET").ok()?,
    })
}

fn cfg_for(e: &Env) -> S3Config {
    S3Config {
        endpoint: e.endpoint.clone(),
        bucket: e.bucket.clone(),
        region: "us-east-1".into(),
        access_key: e.access.clone(),
        secret_key: e.secret.clone(),
        session_token: None,
        // Local MinIO/Silo servers: virtual-host DNS won't resolve.
        path_style: true,
        root_prefix: None,
        proxy: None,
    }
}

/// Create the bucket if missing (idempotent; SigV4-signed PUT /{bucket}).
async fn ensure_bucket(e: &Env) {
    let url = reqwest::Url::parse(&e.endpoint).unwrap();
    let hostport = match url.port_or_known_default() {
        Some(p) => format!("{}:{}", url.host_str().unwrap(), p),
        None => url.host_str().unwrap().to_string(),
    };
    let path = format!("/{}", e.bucket);
    let q = BTreeMap::new();
    let (hdrs, auth) = sign_request(
        &e.access,
        &e.secret,
        None,
        "us-east-1",
        "PUT",
        &hostport,
        &path,
        &q,
        &[],
        EMPTY_SHA256,
        SystemTime::now(),
    );
    let mut req = reqwest::Client::new()
        .put(format!("{}{}", e.endpoint, path))
        .header("Authorization", auth)
        .header("Content-Length", "0");
    for (k, v) in &hdrs {
        req = req.header(k.clone(), v.clone());
    }
    let resp = req.send().await.expect("create bucket request");
    let code = resp.status();
    if !code.is_success() && code.as_u16() != 409 {
        let body = resp.text().await.unwrap_or_default();
        panic!("ensure_bucket failed: HTTP {code}: {body}");
    }
}

/// Unique prefix per test so runs don't collide.
fn uniq(tag: &str) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis();
    format!("s3live-{tag}-{ms}-{n}")
}

async fn proto(e: &Env) -> S3Proto {
    ensure_bucket(e).await;
    S3Proto::new(&cfg_for(e)).expect("S3Proto::new")
}

fn write_tmp(name: &str, data: &[u8]) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("skiff-s3-live-{name}"));
    std::fs::write(&p, data).unwrap();
    p
}

#[tokio::test]
async fn put_get_roundtrip() {
    let Some(e) = env_cfg() else { return };
    let p = proto(&e).await;
    let key = format!("{}/small.bin", uniq("rt"));
    let data = payload();
    let src = write_tmp("rt", &data);

    let up = p.upload(&src, Path::new(&key), &TransferOpts::default()).await.unwrap();
    assert_eq!(up, data.len() as u64);

    let dest = std::env::temp_dir().join("skiff-s3-live-rt-out.bin");
    let _ = std::fs::remove_file(&dest);
    let down = p
        .download(Path::new(&key), &dest, &TransferOpts::default())
        .await
        .unwrap();
    assert_eq!(down, data.len() as u64);
    assert_eq!(sha256_hex(&std::fs::read(&dest).unwrap()), sha256_hex(&data));

    p.remove(Path::new(&key)).await.unwrap();
    let _ = std::fs::remove_file(&src);
    let _ = std::fs::remove_file(&dest);
}

#[tokio::test]
async fn multipart_roundtrip() {
    let Some(e) = env_cfg() else { return };
    let p = proto(&e).await;
    let key = format!("{}/big.bin", uniq("mpu"));
    let data = big_payload();
    assert!(data.len() as u64 >= MPU_THRESHOLD, "payload must exceed the threshold");
    let src = write_tmp("mpu", &data);

    let up = p.upload(&src, Path::new(&key), &TransferOpts::default()).await.unwrap();
    assert_eq!(up, data.len() as u64);

    let dest = std::env::temp_dir().join("skiff-s3-live-mpu-out.bin");
    let _ = std::fs::remove_file(&dest);
    let down = p
        .download(Path::new(&key), &dest, &TransferOpts::default())
        .await
        .unwrap();
    assert_eq!(down, data.len() as u64);
    assert_eq!(sha256_hex(&std::fs::read(&dest).unwrap()), sha256_hex(&data));

    p.remove(Path::new(&key)).await.unwrap();
    let _ = std::fs::remove_file(&src);
    let _ = std::fs::remove_file(&dest);
}

#[tokio::test]
async fn list_dirs_and_files() {
    let Some(e) = env_cfg() else { return };
    let p = proto(&e).await;
    let root = uniq("list");
    let deep = format!("{root}/a/b");

    p.mkdir(Path::new(&deep)).await.unwrap();
    p.mkdir(Path::new(&format!("{root}/a/c"))).await.unwrap();
    let data = payload();
    let src = write_tmp("list", &data);
    p.upload(&src, Path::new(&format!("{root}/root.txt")), &TransferOpts::default())
        .await
        .unwrap();
    p.upload(&src, Path::new(&format!("{deep}/deep.txt")), &TransferOpts::default())
        .await
        .unwrap();

    // Root listing shows the top dir.
    let entries = p.list(Path::new("/")).await.unwrap();
    assert!(
        entries.iter().any(|x| x.name == root && x.is_dir),
        "root listing missing {root}"
    );

    // The dir listing: subdir `a` + root.txt.
    let entries = p.list(Path::new(&root)).await.unwrap();
    let names: Vec<_> = entries.iter().map(|x| (x.name.as_str(), x.is_dir)).collect();
    assert!(names.contains(&("a", true)), "missing dir a: {names:?}");
    assert!(names.contains(&("root.txt", false)), "missing root.txt: {names:?}");

    // Nested listing.
    let entries = p.list(Path::new(&deep)).await.unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "deep.txt");
    assert_eq!(entries[0].size, data.len() as u64);

    // Cleanup: recursive dir remove takes everything under `root`.
    p.remove(Path::new(&root)).await.unwrap();
    let entries = p.list(Path::new("/")).await.unwrap();
    assert!(!entries.iter().any(|x| x.name == root));
    let _ = std::fs::remove_file(&src);
}

#[tokio::test]
async fn stat_file_and_dir() {
    let Some(e) = env_cfg() else { return };
    let p = proto(&e).await;
    let root = uniq("stat");
    let data = payload();
    let src = write_tmp("stat", &data);
    p.upload(&src, Path::new(&format!("{root}/f.bin")), &TransferOpts::default())
        .await
        .unwrap();

    let ent = p.stat(Path::new(&format!("{root}/f.bin"))).await.unwrap();
    assert!(!ent.is_dir);
    assert_eq!(ent.size, data.len() as u64);
    assert!(ent.modified.is_some(), "Last-Modified should parse");

    let ent = p.stat(Path::new(&root)).await.unwrap();
    assert!(ent.is_dir, "prefix probe should find the dir");

    // Missing key → NotFound.
    let err = p.stat(Path::new(&format!("{root}/nope.bin"))).await.unwrap_err();
    assert!(matches!(err, ProtoError::NotFound(_)), "{err:?}");

    p.remove(Path::new(&root)).await.unwrap();
    let _ = std::fs::remove_file(&src);
}

#[tokio::test]
async fn rename_copy_then_delete() {
    let Some(e) = env_cfg() else { return };
    let p = proto(&e).await;
    let root = uniq("ren");
    let data = payload();
    let src = write_tmp("ren", &data);
    p.upload(&src, Path::new(&format!("{root}/a.txt")), &TransferOpts::default())
        .await
        .unwrap();

    p.rename(Path::new(&format!("{root}/a.txt")), Path::new(&format!("{root}/b.txt")))
        .await
        .unwrap();

    let err = p
        .stat(Path::new(&format!("{root}/a.txt")))
        .await
        .unwrap_err();
    assert!(matches!(err, ProtoError::NotFound(_)), "old key survived: {err:?}");

    let ent = p.stat(Path::new(&format!("{root}/b.txt"))).await.unwrap();
    assert_eq!(ent.size, data.len() as u64);

    p.remove(Path::new(&root)).await.unwrap();
    let _ = std::fs::remove_file(&src);
}

#[tokio::test]
async fn read_range_and_resume() {
    let Some(e) = env_cfg() else { return };
    let p = proto(&e).await;
    let key = format!("{}/range.bin", uniq("range"));
    let data = payload();
    let src = write_tmp("range", &data);
    p.upload(&src, Path::new(&key), &TransferOpts::default()).await.unwrap();

    // Ranged read (quick-look path).
    let got = p.read_range(Path::new(&key), 10, 20).await.unwrap();
    assert_eq!(got, data[10..30]);

    // Resume: pre-seed the first 100 KiB, then download with resume.
    let dest = std::env::temp_dir().join("skiff-s3-live-range-out.bin");
    let _ = std::fs::remove_file(&dest);
    std::fs::write(&dest, &data[..100 * 1024]).unwrap();
    let n = p
        .download_progress(
            Path::new(&key),
            &dest,
            &TransferOpts { resume: true, ..Default::default() },
            Box::new(|_| true),
        )
        .await
        .unwrap();
    assert_eq!(n, (data.len() - 100 * 1024) as u64, "resumed byte count");
    assert_eq!(sha256_hex(&std::fs::read(&dest).unwrap()), sha256_hex(&data));

    p.remove(Path::new(&key)).await.unwrap();
    let _ = std::fs::remove_file(&src);
    let _ = std::fs::remove_file(&dest);
}

#[tokio::test]
async fn cancel_upload_aborts() {
    let Some(e) = env_cfg() else { return };
    let p = proto(&e).await;
    let key = format!("{}/cancel.bin", uniq("cancel"));
    let src = write_tmp("cancel", &big_payload());
    let flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let f2 = flag.clone();
    // Abort after the first progress callback.
    let err = p
        .upload_progress(
            &src,
            Path::new(&key),
            &TransferOpts::default(),
            Box::new(move |_| {
                f2.store(true, Ordering::SeqCst);
                false
            }),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(err, ProtoError::Io(_)) || err.to_string().contains("Interrupted"),
        "expected an abort error, got {err:?}"
    );
    assert!(flag.load(Ordering::SeqCst));
    let _ = std::fs::remove_file(&src);
}
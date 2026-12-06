//! Live SMB2/3 adapter test against a real Samba server.
//!
//! Env-gated like sftp_live/ftp_live (external infrastructure, not
//! self-hosted): set SKIFF_SMB_ADDR=host:port (plus optionally
//! SKIFF_SMB_SHARE, SKIFF_SMB_USER, SKIFF_SMB_PASS) to run; the tests
//! skip when it is unset.
//!
//! Dev recipe (throwaway server, no credentials leave this machine):
//!   mkdir -p /tmp/skiff-smb-data
//!   podman run -d --name skiff-smb-test -p 127.0.0.1:1445:445 \
//!     -v /tmp/skiff-smb-data:/mount:Z -e "USER=skiff;skiff" \
//!     -e "SHARE=skiffshare;/mount" --memory 512m dperson/samba -p
//!   SKIFF_SMB_ADDR=127.0.0.1:1445 cargo test -p skiff-core --test smb_live
//!
//! Credentials are throwaway values for an ephemeral localhost server.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use skiff_core::adapters::smb::{SmbConfig, SmbProto};
use skiff_core::proto::{Proto, ProtoError, TransferOpts};

/// Payload shared by the transfer tests (same shape as webdav_live).
fn payload() -> Vec<u8> {
    (0..(256 * 1024)).map(|i| (i % 251) as u8).collect()
}

struct Env {
    host: String,
    port: u16,
    share: String,
    user: String,
    pass: String,
}

fn env_cfg() -> Option<Env> {
    let addr = std::env::var("SKIFF_SMB_ADDR").ok()?;
    let (host, port) = match addr.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().unwrap_or(445)),
        None => (addr.clone(), 445),
    };
    Some(Env {
        host,
        port,
        share: std::env::var("SKIFF_SMB_SHARE").unwrap_or_else(|_| "skiffshare".into()),
        user: std::env::var("SKIFF_SMB_USER").unwrap_or_else(|_| "skiff".into()),
        pass: std::env::var("SKIFF_SMB_PASS").unwrap_or_else(|_| "skiff".into()),
    })
}

/// Connect, or None (skip) when the server is unreachable. Connection
/// failures skip like the sftp/ftp live tests — the env var is the
/// opt-in, but a server that is down is infrastructure, not a regression.
async fn connect(e: &Env) -> Option<SmbProto> {
    let cfg = SmbConfig {
        host: e.host.clone(),
        port: e.port,
        share: e.share.clone(),
        username: e.user.clone(),
        password: e.pass.clone(),
        domain: String::new(),
    };
    match SmbProto::connect(&cfg).await {
        Ok(p) => Some(p),
        Err(err) => {
            eprintln!("skipping: SMB server unreachable at {}:{}: {err}", e.host, e.port);
            None
        }
    }
}

/// Per-test isolation: each test works inside its own subdirectory of
/// the share and removes it at the end (best effort).
async fn test_dir(proto: &SmbProto, name: &str) -> PathBuf {
    let sub = PathBuf::from(format!("t-{name}-{}", std::process::id()));
    // Fail loudly: a broken sandbox (read-only share, bad creds) must not
    // masquerade as a path error in every later assertion.
    proto
        .mkdir(&sub)
        .await
        .unwrap_or_else(|e| panic!("mkdir sandbox {sub:?}: {e}"));
    sub
}

async fn cleanup(proto: &SmbProto, sub: &Path) {
    let _ = proto.remove(sub).await;
}

fn tmp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("skiff-smb-live-{name}-{}.bin", std::process::id()))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn list_and_stat() {
    let Some(e) = env_cfg() else {
        eprintln!("skipping: SKIFF_SMB_ADDR not set");
        return;
    };
    let Some(proto) = connect(&e).await else { return };
    let sub = test_dir(&proto, "list").await;

    // A file to list and stat.
    let data = payload();
    let src = tmp("list-src");
    std::fs::write(&src, &data).expect("write src");
    let remote = sub.join("hello.txt");
    proto.upload(&src, &remote, &TransferOpts::default()).await.expect("upload");
    let _ = std::fs::remove_file(&src);

    let entries = proto.list(&sub).await.expect("list");
    assert_eq!(entries.len(), 1, "listing: {:?}", entries.iter().map(|e| &e.name).collect::<Vec<_>>());
    let ent = &entries[0];
    assert_eq!(ent.name, "hello.txt");
    assert!(!ent.is_dir);
    assert_eq!(ent.size, data.len() as u64);
    assert!(ent.modified.is_some(), "mtime present");
    assert_eq!(ent.path, remote, "session-relative path");

    let st = proto.stat(&remote).await.expect("stat");
    assert_eq!(st.size, data.len() as u64);
    let st_dir = proto.stat(&sub).await.expect("stat dir");
    assert!(st_dir.is_dir);

    // Capabilities per the adapter contract.
    let caps = proto.capabilities();
    assert!(caps.resume_download);
    assert!(!caps.resume_upload, "upload resume is M3 — must stay off");

    cleanup(&proto, &sub).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mkdir_is_idempotent() {
    let Some(e) = env_cfg() else {
        eprintln!("skipping: SKIFF_SMB_ADDR not set");
        return;
    };
    let Some(proto) = connect(&e).await else { return };
    let sub = test_dir(&proto, "mkdir").await;

    let nested = sub.join("a/b/c");
    // SMB CREATE with FILE_OPEN_IF creates parent chains? Not guaranteed —
    // if the crate's create_directory does not build ancestors, this test
    // documents the real behaviour: first call must succeed or fail
    // consistently. Try the full chain; if it fails, fall back to stepwise.
    let chained = proto.mkdir(&nested).await;
    match chained {
        Ok(()) => {
            let st = proto.stat(&nested).await.expect("stat chain");
            assert!(st.is_dir);
        }
        Err(_) => {
            // Stepwise: each parent must exist before the next.
            proto.mkdir(&sub.join("a")).await.expect("mkdir a");
            proto.mkdir(&sub.join("a/b")).await.expect("mkdir a/b");
            proto.mkdir(&nested).await.expect("mkdir a/b/c");
            let st = proto.stat(&nested).await.expect("stat");
            assert!(st.is_dir);
        }
    }
    // Idempotent second call (crate may answer AlreadyExists — adapter maps
    // that to Ok).
    proto.mkdir(&sub.join("a")).await.expect("mkdir again");

    cleanup(&proto, &sub).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn upload_download_roundtrip_with_progress() {
    let Some(e) = env_cfg() else {
        eprintln!("skipping: SKIFF_SMB_ADDR not set");
        return;
    };
    let Some(proto) = connect(&e).await else { return };
    let sub = test_dir(&proto, "rt").await;
    let data = payload();

    let src = tmp("rt-src");
    std::fs::write(&src, &data).expect("write src");

    let up_seen = Arc::new(AtomicU64::new(0));
    let counter = up_seen.clone();
    let remote = sub.join("up.bin");
    let n = proto
        .upload_progress(
            &src,
            &remote,
            &TransferOpts::default(),
            Box::new(move |b: u64| {
                counter.fetch_add(b, Ordering::Relaxed);
                true
            }),
        )
        .await
        .expect("upload");
    assert_eq!(n as usize, data.len(), "upload byte count");
    assert_eq!(up_seen.load(Ordering::Relaxed), data.len() as u64, "upload progress");
    let _ = std::fs::remove_file(&src);

    let dst = tmp("rt-dst");
    let _ = std::fs::remove_file(&dst);
    let down_seen = Arc::new(AtomicU64::new(0));
    let counter2 = down_seen.clone();
    let n2 = proto
        .download_progress(
            &remote,
            &dst,
            &TransferOpts::default(),
            Box::new(move |b: u64| {
                counter2.fetch_add(b, Ordering::Relaxed);
                true
            }),
        )
        .await
        .expect("download");
    assert_eq!(n2 as usize, data.len());
    assert_eq!(down_seen.load(Ordering::Relaxed), data.len() as u64);
    assert_eq!(std::fs::read(&dst).expect("read dst"), data, "roundtrip bytes");

    let _ = std::fs::remove_file(&dst);
    cleanup(&proto, &sub).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resume_download_appends_tail() {
    let Some(e) = env_cfg() else {
        eprintln!("skipping: SKIFF_SMB_ADDR not set");
        return;
    };
    let Some(proto) = connect(&e).await else { return };
    let sub = test_dir(&proto, "resume").await;
    let data = payload();

    let src = tmp("resume-src");
    std::fs::write(&src, &data).expect("write src");
    let remote = sub.join("resume.bin");
    proto.upload(&src, &remote, &TransferOpts::default()).await.expect("upload");
    let _ = std::fs::remove_file(&src);

    // Truncate the local copy to a prefix, then resume: read_at from the
    // offset, adapter appends the tail.
    let dst = tmp("resume-dst");
    let half = data.len() / 2;
    std::fs::write(&dst, &data[..half]).expect("write partial");
    let n = proto
        .download(
            &remote,
            &dst,
            &TransferOpts {
                resume: true,
                verify: false,
            },
        )
        .await
        .expect("resume download");
    assert_eq!(n as usize, data.len() - half, "resumed byte count");
    let got = std::fs::read(&dst).expect("read");
    assert_eq!(got.len(), data.len(), "resumed length");
    let bad = got.iter().zip(data.iter()).position(|(a, b)| a != b);
    assert!(bad.is_none(), "resumed bytes differ at offset {bad:?}");

    let _ = std::fs::remove_file(&dst);
    cleanup(&proto, &sub).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_aborts_download() {
    let Some(e) = env_cfg() else {
        eprintln!("skipping: SKIFF_SMB_ADDR not set");
        return;
    };
    let Some(proto) = connect(&e).await else { return };
    let sub = test_dir(&proto, "cancel").await;

    // A 1 MiB server-side file gives the callback room to refuse mid-flight.
    let big = vec![42u8; 1024 * 1024];
    let src = tmp("cancel-src");
    std::fs::write(&src, &big).expect("write src");
    let remote = sub.join("big.bin");
    proto.upload(&src, &remote, &TransferOpts::default()).await.expect("upload big");
    let _ = std::fs::remove_file(&src);

    let dst = tmp("cancel-dst");
    let _ = std::fs::remove_file(&dst);
    // Cumulative counter: allow the first ~64 KiB, then refuse.
    let seen = Arc::new(AtomicU64::new(0));
    let counter = seen.clone();
    let err = proto
        .download_progress(
            &remote,
            &dst,
            &TransferOpts::default(),
            Box::new(move |n: u64| counter.fetch_add(n, Ordering::Relaxed) + n <= 64 * 1024),
        )
        .await
        .expect_err("cancel must abort");
    assert!(
        matches!(err, ProtoError::Io(ref e)
            if e.kind() == std::io::ErrorKind::BrokenPipe && e.to_string() == "transfer cancelled"),
        "expected cancellation, got {err:?}"
    );
    // Regression guard: the abort must stop the stream near the threshold.
    let dst_len = std::fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
    assert!(
        dst_len < 512 * 1024,
        "abort leaked {dst_len} bytes — cancellation did not stop the stream"
    );

    let _ = std::fs::remove_file(&dst);
    cleanup(&proto, &sub).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rename_and_delete() {
    let Some(e) = env_cfg() else {
        eprintln!("skipping: SKIFF_SMB_ADDR not set");
        return;
    };
    let Some(proto) = connect(&e).await else { return };
    let sub = test_dir(&proto, "rename").await;

    // A file and a directory inside the test sandbox.
    let data = b"rename me\n".to_vec();
    let src = tmp("rename-src");
    std::fs::write(&src, &data).expect("write src");
    let file = sub.join("hello.txt");
    proto.upload(&src, &file, &TransferOpts::default()).await.expect("upload");
    let _ = std::fs::remove_file(&src);
    proto.mkdir(&sub.join("dir1")).await.expect("mkdir dir1");

    // MOVE a file.
    let renamed = sub.join("renamed.txt");
    proto.rename(&file, &renamed).await.expect("rename file");
    let st = proto.stat(&renamed).await.expect("stat renamed");
    assert_eq!(st.size, data.len() as u64);
    assert!(matches!(
        proto.stat(&file).await,
        Err(ProtoError::NotFound(_))
    ));

    // MOVE a directory.
    proto.rename(&sub.join("dir1"), &sub.join("dir2")).await.expect("rename dir");
    let entries = proto.list(&sub).await.expect("list");
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert!(names.contains(&"dir2"), "after dir rename: {names:?}");
    assert!(!names.contains(&"dir1"));

    // DELETE file; deleting something absent is idempotent-success.
    proto.remove(&renamed).await.expect("remove file");
    assert!(matches!(
        proto.stat(&renamed).await,
        Err(ProtoError::NotFound(_))
    ));
    proto
        .remove(&sub.join("never-existed"))
        .await
        .expect("remove absent is ok");

    cleanup(&proto, &sub).await;
}
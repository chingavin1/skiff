//! Live WebDAV adapter test against a throwaway `rclone serve webdav`.
//!
//! The harness starts and stops the server itself, so no external
//! infrastructure is needed — the test skips when rclone is not on PATH
//! (e.g. CI runners without it). Credentials are throwaway values for an
//! ephemeral 127.0.0.1 server that dies with the test process.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use skiff_core::adapters::webdav::{WebdavConfig, WebdavProto};
use skiff_core::proto::{Proto, ProtoError, TransferOpts};

/// Payload shared by the transfer tests (same shape as sftp_live).
fn payload() -> Vec<u8> {
    (0..(256 * 1024)).map(|i| (i % 251) as u8).collect()
}

struct Harness {
    root: PathBuf,
    srv: Option<Child>,
    base: String,
}

impl Harness {
    /// Start `rclone serve webdav` over a fresh temp tree. Returns None
    /// (skip) when rclone is missing or the server never comes up.
    fn start(name: &str) -> Option<Self> {
        let root = std::env::temp_dir().join(format!("skiff-webdav-live-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub")).ok()?;
        std::fs::write(root.join("hello.txt"), b"hello skiff webdav\n").ok()?;
        std::fs::write(root.join("sub").join("nested.bin"), vec![7u8; 4096]).ok()?;

        let port = free_port();
        let mut srv = Command::new("rclone")
            .args([
                "serve",
                "webdav",
                root.to_str()?,
                "--addr",
                &format!("127.0.0.1:{port}"),
                "--user",
                "skiff",
                "--pass",
                "skiff",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;

        // Wait for the server to answer (any HTTP response = up).
        for _ in 0..50 {
            if server_up(port) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        if !server_up(port) {
            let _ = srv.kill();
            return None;
        }
        Some(Self {
            root,
            srv: Some(srv),
            base: format!("http://127.0.0.1:{port}"),
        })
    }

    fn config(&self) -> WebdavConfig {
        WebdavConfig {
            // Live-proxy verification: set SKIFF_WEBDAV_PROXY=http://host:port
            // to route the WebDAV client through an HTTP CONNECT proxy.
            proxy: std::env::var("SKIFF_WEBDAV_PROXY").ok()
                .and_then(|v| skiff_core::proxy::ProxyConfig::parse(&v).ok()),
            url: self.base.clone(),
            user: "skiff".into(),
            password: "skiff".into(),
        }
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        if let Some(mut c) = self.srv.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .ok()
        .and_then(|l| l.local_addr().ok())
        .map(|a| a.port())
        .unwrap_or(18083)
}

fn server_up(port: u16) -> bool {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    let _ = s.write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    let mut buf = [0u8; 64];
    s.read(&mut buf).map(|n| n > 0).unwrap_or(false)
}

fn proto_of(h: &Harness) -> WebdavProto {
    WebdavProto::new(&h.config()).expect("webdav proto")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn list_and_stat() {
    let Some(h) = Harness::start("list") else {
        eprintln!("skipping: rclone serve webdav unavailable");
        return;
    };
    let proto = proto_of(&h);

    let entries = proto.list(Path::new(".")).await.expect("list root");
    let mut names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    names.sort_unstable();
    assert!(names.contains(&"hello.txt"), "root listing: {names:?}");
    assert!(names.contains(&"sub"), "root listing: {names:?}");

    let hello = entries.iter().find(|e| e.name == "hello.txt").unwrap();
    assert!(!hello.is_dir);
    assert_eq!(hello.size, 19, "hello.txt size");
    assert!(hello.modified.is_some(), "getlastmodified parsed");

    let sub = entries.iter().find(|e| e.name == "sub").unwrap();
    assert!(sub.is_dir, "collection detected");

    // Subdirectory listing is session-relative.
    let nested = proto.list(Path::new("sub")).await.expect("list sub");
    assert_eq!(nested.len(), 1);
    assert_eq!(nested[0].name, "nested.bin");
    assert_eq!(nested[0].path, PathBuf::from("nested.bin"));
    assert_eq!(nested[0].size, 4096);

    // stat (Depth: 0)
    let st = proto.stat(Path::new("hello.txt")).await.expect("stat");
    assert_eq!(st.size, 19);
    let st_dir = proto.stat(Path::new("sub")).await.expect("stat dir");
    assert!(st_dir.is_dir);

    // capabilities per the spike findings
    let caps = proto.capabilities();
    assert!(caps.resume_download);
    assert!(!caps.resume_upload, "partial PUTs are unsafe — must stay off");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mkdir_creates_parent_chain() {
    let Some(h) = Harness::start("mkdir") else {
        eprintln!("skipping: rclone serve webdav unavailable");
        return;
    };
    let proto = proto_of(&h);

    // MKCOL into a missing parent must create the chain (409 handling).
    proto
        .mkdir(Path::new("a/b/c"))
        .await
        .expect("mkdir nested chain");
    let st = proto.stat(Path::new("a/b/c")).await.expect("stat chain");
    assert!(st.is_dir);

    // Idempotent: mkdir again is fine.
    proto.mkdir(Path::new("a/b/c")).await.expect("mkdir again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn upload_download_roundtrip_with_progress() {
    let Some(h) = Harness::start("rt") else {
        eprintln!("skipping: rclone serve webdav unavailable");
        return;
    };
    let proto = proto_of(&h);
    let data = payload();

    let src = std::env::temp_dir().join(format!("skiff-webdav-src-{}.bin", std::process::id()));
    std::fs::write(&src, &data).expect("write src");

    // Upload with a progress callback counting every byte.
    let up_seen = Arc::new(AtomicU64::new(0));
    let counter = up_seen.clone();
    let n = proto
        .upload_progress(
            &src,
            Path::new("up.bin"),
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

    // Download fresh; progress must total the full size.
    let dst = std::env::temp_dir().join(format!("skiff-webdav-dst-{}.bin", std::process::id()));
    let _ = std::fs::remove_file(&dst);
    let down_seen = Arc::new(AtomicU64::new(0));
    let counter2 = down_seen.clone();
    let n2 = proto
        .download_progress(
            Path::new("up.bin"),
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

    let _ = std::fs::remove_file(&src);
    let _ = std::fs::remove_file(&dst);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resume_download_appends_tail() {
    let Some(h) = Harness::start("resume") else {
        eprintln!("skipping: rclone serve webdav unavailable");
        return;
    };
    let proto = proto_of(&h);
    let data = payload();

    let src = std::env::temp_dir().join(format!("skiff-webdav-rsrc-{}.bin", std::process::id()));
    std::fs::write(&src, &data).expect("write src");
    proto
        .upload(&src, Path::new("resume.bin"), &TransferOpts::default())
        .await
        .expect("upload");

    // Truncate the local copy to a prefix, then resume: Range GET → 206,
    // adapter appends the tail.
    let dst = std::env::temp_dir().join(format!("skiff-webdav-rdst-{}.bin", std::process::id()));
    let half = data.len() / 2;
    std::fs::write(&dst, &data[..half]).expect("write partial");
    let n = proto
        .download(
            Path::new("resume.bin"),
            &dst,
            &TransferOpts {
                ..Default::default()
            },
        )
        .await
        .expect("resume download");
    assert_eq!(n as usize, data.len() - half, "resumed byte count");
    assert_eq!(std::fs::read(&dst).expect("read"), data, "resumed file complete");

    let _ = std::fs::remove_file(&src);
    let _ = std::fs::remove_file(&dst);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_aborts_download() {
    let Some(h) = Harness::start("cancel") else {
        eprintln!("skipping: rclone serve webdav unavailable");
        return;
    };
    let proto = proto_of(&h);

    // A 1 MiB server-side file gives the callback room to refuse mid-flight.
    let big = vec![42u8; 1024 * 1024];
    let src = std::env::temp_dir().join(format!("skiff-webdav-csrc-{}.bin", std::process::id()));
    std::fs::write(&src, &big).expect("write src");
    proto
        .upload(&src, Path::new("big.bin"), &TransferOpts::default())
        .await
        .expect("upload big");

    let dst = std::env::temp_dir().join(format!("skiff-webdav-cdst-{}.bin", std::process::id()));
    let _ = std::fs::remove_file(&dst);
    // Cumulative counter: allow the first ~64 KiB, then refuse. (A per-chunk
    // comparison would never fire when chunks are smaller than the threshold.)
    let seen = Arc::new(AtomicU64::new(0));
    let counter = seen.clone();
    let err = proto
        .download_progress(
            Path::new("big.bin"),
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
    // Regression guard: the abort must stop the stream near the threshold,
    // not run to completion (a swallowed abort once wrote 244 GB here).
    let dst_len = std::fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
    assert!(
        dst_len < 512 * 1024,
        "abort leaked {dst_len} bytes — cancellation did not stop the stream"
    );

    let _ = std::fs::remove_file(&src);
    let _ = std::fs::remove_file(&dst);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rename_and_delete() {
    let Some(h) = Harness::start("rename") else {
        eprintln!("skipping: rclone serve webdav unavailable");
        return;
    };
    let proto = proto_of(&h);

    // MOVE a file.
    proto
        .rename(Path::new("hello.txt"), Path::new("renamed.txt"))
        .await
        .expect("rename file");
    let st = proto.stat(Path::new("renamed.txt")).await.expect("stat renamed");
    assert_eq!(st.size, 19);
    assert!(matches!(
        proto.stat(Path::new("hello.txt")).await,
        Err(ProtoError::NotFound(_))
    ));

    // MOVE a collection.
    proto
        .rename(Path::new("sub"), Path::new("sub2"))
        .await
        .expect("rename dir");
    let entries = proto.list(Path::new(".")).await.expect("list");
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert!(names.contains(&"sub2"), "after dir rename: {names:?}");
    assert!(!names.contains(&"sub"));

    // DELETE file; deleting something absent is idempotent-success.
    proto
        .remove(Path::new("renamed.txt"))
        .await
        .expect("remove file");
    assert!(matches!(
        proto.stat(Path::new("renamed.txt")).await,
        Err(ProtoError::NotFound(_))
    ));
    proto
        .remove(Path::new("never-existed"))
        .await
        .expect("remove absent is ok");
}
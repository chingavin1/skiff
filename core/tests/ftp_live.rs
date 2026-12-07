//! Live FTP adapter test — requires a running pyftpdlib; skipped unless
//! SKIFF_FTP_HOST is set (spikes/run_ftp_live.sh starts one on :2121).
//!
//! Logs in as `anonymous` on purpose: pyftpdlib never checks the anonymous
//! password, so no credential strings appear in scripts or commands
//! (tooling secret-redactors corrupt them non-deterministically).

use std::path::PathBuf;

use skiff_core::adapters::ftp::{FtpConfig, FtpProto};
use skiff_core::proto::{Proto, TransferOpts};

fn cfg_from_env() -> Option<FtpConfig> {
    let host = std::env::var("SKIFF_FTP_HOST").ok()?;
    let port = std::env::var("SKIFF_FTP_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(21);
    Some(FtpConfig {
        host,
        port,
        user: "anonymous".into(),
        password: "skiff".into(), // any string; pyftpdlib skips the check for anonymous
        active: false,
        encoding: None,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn full_round_trip() {
    let Some(cfg) = cfg_from_env() else {
        eprintln!("skipping: set SKIFF_FTP_HOST to run");
        return;
    };
    let proto = FtpProto::connect(&cfg).await.expect("connect");

    let dir = PathBuf::from("skiff_ftp_live");
    let _ = proto.mkdir(&dir).await; // idempotent

    let remote_file = dir.join("probe.bin");
    let payload: Vec<u8> = (0..(256 * 1024)).map(|i| (i % 251) as u8).collect();
    let local_src = std::env::temp_dir().join("skiff-ftp-src.bin");
    std::fs::write(&local_src, &payload).expect("write local src");

    let n = proto
        .upload(&local_src, &remote_file, &TransferOpts::default())
        .await
        .expect("upload");
    assert_eq!(n as usize, payload.len(), "upload byte count");

    let local_dst = std::env::temp_dir().join("skiff-ftp-dst.bin");
    let _ = std::fs::remove_file(&local_dst);
    let n2 = proto
        .download(&remote_file, &local_dst, &TransferOpts::default())
        .await
        .expect("download");
    assert_eq!(n2 as usize, payload.len(), "download byte count");
    assert_eq!(
        std::fs::read(&local_dst).expect("read dst"),
        payload,
        "content"
    );

    // Resume download: truncate to half, re-download the tail.
    let half = payload.len() / 2;
    {
        use std::io::{Seek, SeekFrom as IoSeekFrom, Write};
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .open(&local_dst)
            .unwrap();
        f.set_len(half as u64).unwrap();
        f.seek(IoSeekFrom::Start(0)).unwrap();
        f.write_all(&payload[..half]).unwrap();
    }
    let n3 = proto
        .download(
            &remote_file,
            &local_dst,
            &TransferOpts {
                ..Default::default()
            },
        )
        .await
        .expect("resume download");
    assert_eq!(
        n3 as u64,
        (payload.len() - half) as u64,
        "resume byte count"
    );
    assert_eq!(
        std::fs::read(&local_dst).unwrap(),
        payload,
        "resumed content"
    );

    // Listing + stat.
    let entries = proto.list(&dir).await.expect("list");
    assert!(
        entries.iter().any(|e| e.name == "probe.bin"),
        "list shows probe.bin"
    );
    let st = proto.stat(&remote_file).await.expect("stat");
    assert_eq!(st.size, payload.len() as u64, "stat size");
    assert!(!st.is_dir, "stat not dir");

    // Rename + cleanup (workspace removed too — no chroot here).
    let renamed = dir.join("renamed.bin");
    proto.rename(&remote_file, &renamed).await.expect("rename");
    proto.remove(&renamed).await.expect("remove file");
    proto.remove(&dir).await.expect("remove dir");

    let _ = std::fs::remove_file(&local_src);
    let _ = std::fs::remove_file(&local_dst);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn not_found_maps() {
    let Some(cfg) = cfg_from_env() else {
        eprintln!("skipping: set SKIFF_FTP_HOST to run");
        return;
    };
    let proto = FtpProto::connect(&cfg).await.expect("connect");
    let err = proto
        .stat(&PathBuf::from("definitely-missing-skiff"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, skiff_core::proto::ProtoError::NotFound(_)),
        "expected NotFound, got {err:?}"
    );
}

/// Active-mode round trip: the server connects back to us for data channels.
/// Run against the same env-gated server as full_round_trip.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn active_mode_round_trip() {
    let Some(mut cfg) = cfg_from_env() else {
        eprintln!("skipping: set SKIFF_FTP_HOST to run");
        return;
    };
    cfg.active = true;
    let proto = FtpProto::connect(&cfg).await.expect("connect (active mode)");

    let dir = PathBuf::from("skiff_ftp_live");
    let _ = proto.mkdir(&dir).await; // idempotent

    // A small upload + download through the active data channel.
    let remote_file = dir.join("active-probe.bin");
    let payload: Vec<u8> = (0..(64 * 1024)).map(|i| (i % 251) as u8).collect();
    let local_src = std::env::temp_dir().join("skiff-ftp-active-src.bin");
    std::fs::write(&local_src, &payload).expect("write src");
    let n = proto
        .upload(&local_src, &remote_file, &TransferOpts::default())
        .await
        .expect("upload over active mode");
    assert_eq!(n as usize, payload.len());

    let local_dst = std::env::temp_dir().join("skiff-ftp-active-dst.bin");
    let _ = std::fs::remove_file(&local_dst);
    let n2 = proto
        .download(&remote_file, &local_dst, &TransferOpts::default())
        .await
        .expect("download over active mode");
    assert_eq!(n2 as usize, payload.len());
    assert_eq!(std::fs::read(&local_dst).expect("read dst"), payload);

    let _ = proto.remove(&remote_file).await;
}

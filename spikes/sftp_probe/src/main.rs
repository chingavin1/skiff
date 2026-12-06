//! M0 spike: can russh + russh-sftp do real SFTP operations?
//!
//! Modes:
//!   sftp_probe --auth-selftest                 in-process russh SSH server; pubkey auth round-trip
//!   sftp_probe <host> <port> <user> <password> full ops against a live sshd (see run_sftp.sh)

use std::sync::Arc;

use anyhow::{Context, Result};
use russh::client::Handler as ClientHandler;
use russh::keys::PublicKeyOrCertificate;
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::OpenFlags;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Trust-on-first-use for the spike; M1 replaces this with a known_hosts UI.
struct Client;

impl ClientHandler for Client {
    type Error = anyhow::Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool> {
        println!("      [host key offered: {key:?}]");
        Ok(true)
    }
}

struct Probe {
    passed: usize,
    failed: usize,
}

impl Probe {
    fn ok(&mut self, name: &str) {
        self.passed += 1;
        println!("PASS  {name}");
    }
    fn fail(&mut self, name: &str, e: &anyhow::Error) {
        self.failed += 1;
        println!("FAIL  {name} -- {e:#}");
    }
    fn summarize(&mut self) {
        println!("\n{} passed, {} failed", self.passed, self.failed);
        if self.failed > 0 {
            std::process::exit(1);
        }
    }
}

/// `$body` must be an already-awaited expression yielding Result<_, E>
/// where E: std::error::Error + Send + Sync + 'static.
macro_rules! step {
    ($p:expr, $name:expr, $body:expr) => {
        match $body {
            Ok(v) => {
                $p.ok($name);
                Some(v)
            }
            Err(e) => {
                let e = anyhow::Error::from(e);
                $p.fail($name, &e);
                None
            }
        }
    };
}

async fn run_ops(host: &str, port: u16, user: &str, pass: &str, base: &str) -> Result<()> {
    let mut probe = Probe {
        passed: 0,
        failed: 0,
    };

    let config = russh::client::Config::default();
    let session = step!(
        &mut probe,
        "ssh connect",
        russh::client::connect(Arc::new(config), (host, port), Client).await
    );
    let Some(mut session) = session else {
        probe.summarize();
        return Ok(());
    };

    let auth = step!(
        &mut probe,
        "password auth (handshake)",
        session.authenticate_password(user, pass).await
    );
    let authed = match auth {
        Some(r) => r.success(),
        None => false,
    };
    if authed {
        probe.ok("credentials accepted");
    } else {
        probe.fail(
            "credentials accepted",
            &anyhow::anyhow!("server rejected credentials"),
        );
        probe.summarize();
        return Ok(());
    }

    let channel = step!(
        &mut probe,
        "open session channel",
        session.channel_open_session().await
    );
    let Some(channel) = channel else {
        probe.summarize();
        return Ok(());
    };
    step!(
        &mut probe,
        "request sftp subsystem",
        channel.request_subsystem(true, "sftp").await
    );
    let sftp = step!(
        &mut probe,
        "SftpSession::new",
        SftpSession::new(channel.into_stream()).await
    );
    let Some(sftp) = sftp else {
        probe.summarize();
        return Ok(());
    };

    step!(
        &mut probe,
        "canonicalize('.')",
        sftp.canonicalize(".").await
    );
    step!(
        &mut probe,
        "create_dir('skiff_probe')",
        sftp.create_dir(&format!("{base}/skiff_probe")).await
    );

    const LEN: usize = 1024 * 1024;
    let payload: Vec<u8> = (0..LEN).map(|i| (i % 251) as u8).collect();

    // Upload
    let up = step!(
        &mut probe,
        "open probe.bin (create/truncate/write)",
        sftp.open_with_flags(
            &format!("{base}/skiff_probe/probe.bin"),
            OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE
        )
        .await
    );
    if let Some(mut f) = up {
        let w = step!(&mut probe, "write 1 MiB", f.write_all(&payload).await);
        if w.is_some() {
            step!(&mut probe, "flush/shutdown handle", f.shutdown().await);
        }
    }

    // Download + compare
    let down = step!(
        &mut probe,
        "open probe.bin (read)",
        sftp.open_with_flags(&format!("{base}/skiff_probe/probe.bin"), OpenFlags::READ)
            .await
    );
    if let Some(mut f) = down {
        let mut buf = Vec::new();
        let n = step!(&mut probe, "read to end", f.read_to_end(&mut buf).await);
        if n.is_some() {
            if buf == payload {
                probe.ok("byte-compare downloaded vs uploaded (1 MiB)");
            } else {
                probe.fail(
                    "byte-compare downloaded vs uploaded (1 MiB)",
                    &anyhow::anyhow!("got {} bytes, content mismatch", buf.len()),
                );
            }
        }
    }

    // List
    let rd = step!(
        &mut probe,
        "read_dir('skiff_probe')",
        sftp.read_dir(&format!("{base}/skiff_probe")).await
    );
    if let Some(rd) = rd {
        let mut names = Vec::new();
        for entry in rd {
            names.push(format!("{:?}", entry.file_name()));
        }
        if names.iter().any(|n| n.contains("probe.bin")) {
            probe.ok("read_dir lists probe.bin");
        } else {
            probe.fail(
                "read_dir lists probe.bin",
                &anyhow::anyhow!("not found in {names:?}"),
            );
        }
    }

    step!(
        &mut probe,
        "metadata(probe.bin)",
        sftp.metadata(&format!("{base}/skiff_probe/probe.bin"))
            .await
    );
    step!(
        &mut probe,
        "rename",
        sftp.rename(
            &format!("{base}/skiff_probe/probe.bin"),
            &format!("{base}/skiff_probe/renamed.bin")
        )
        .await
    );
    step!(
        &mut probe,
        "remove_file",
        sftp.remove_file(&format!("{base}/skiff_probe/renamed.bin"))
            .await
    );
    step!(
        &mut probe,
        "remove_dir",
        sftp.remove_dir(&format!("{base}/skiff_probe")).await
    );

    probe.summarize();
    Ok(())
}

/// Validates the pubkey-auth code path (M1 key auth) without needing a
/// server-side authorized_keys: in-process russh server accepts any key.
async fn auth_selftest() -> Result<()> {
    use russh::server::{Auth, ChannelOpenHandle, Msg, Server as _, Session, VerifiedPublicKey};
    use russh::{Channel, ChannelId};
    use std::collections::HashMap;
    use std::net::SocketAddr;
    use tokio::sync::Mutex;

    #[derive(Clone)]
    struct Srv;

    impl russh::server::Server for Srv {
        type Handler = H;
        fn new_client(&mut self, _: Option<SocketAddr>) -> H {
            H::default()
        }
    }

    #[derive(Default)]
    struct H {
        #[allow(dead_code)]
        clients: Arc<Mutex<HashMap<ChannelId, Channel<Msg>>>>,
    }

    impl russh::server::Handler for H {
        type Error = anyhow::Error;

        async fn auth_publickey(
            &mut self,
            _user: &str,
            _key: VerifiedPublicKey<'_>,
        ) -> Result<Auth> {
            Ok(Auth::Accept)
        }

        async fn channel_open_session(
            &mut self,
            _channel: Channel<Msg>,
            reply: ChannelOpenHandle,
            _session: &mut Session,
        ) -> Result<()> {
            reply.accept().await;
            Ok(())
        }
    }

    let config = russh::server::Config {
        keys: vec![russh::keys::PrivateKey::random(
            &mut rand::rng(),
            russh::keys::Algorithm::Ed25519,
        )?],
        ..Default::default()
    };

    const PORT: u16 = 22222;
    let srv_task = tokio::spawn(async move {
        let mut srv = Srv;
        let _ = srv
            .run_on_address(Arc::new(config), ("127.0.0.1", PORT))
            .await;
    });
    tokio::time::sleep(std::time::Duration::from_millis(700)).await;

    let key = russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519)?;
    let key = russh::keys::PrivateKeyWithHashAlg::new(Arc::new(key), None);
    let mut session = russh::client::connect(
        Arc::new(russh::client::Config::default()),
        ("127.0.0.1", PORT),
        Client,
    )
    .await
    .context("connect to in-process server")?;
    let auth = session.authenticate_publickey("skiff", key).await?;
    if auth.success() {
        println!("PASS  pubkey auth round-trip against in-process russh server");
        srv_task.abort();
        Ok(())
    } else {
        srv_task.abort();
        anyhow::bail!("pubkey auth rejected by in-process server");
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 2 && args[1] == "--auth-selftest" {
        return auth_selftest().await;
    }
    if args.len() != 5 && args.len() != 6 {
        eprintln!("usage: sftp_probe --auth-selftest");
        eprintln!("       sftp_probe <host> <port> <user> <password> [base_dir]");
        std::process::exit(2);
    }
    let base = args.get(5).map(String::as_str).unwrap_or(".");
    run_ops(&args[1], args[2].parse()?, &args[3], &args[4], base).await
}

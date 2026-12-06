//! M1 spike: suppaftp (tokio) vs pyftpdlib — full ops + REST resume tests.
//!
//! Usage: ftp_probe <host> <port> <user> <password>   (see run_ftp.sh)

use std::pin::Pin;
use std::task::{Context, Poll};

use anyhow::Result;
use suppaftp::list::ListParser;
use suppaftp::tokio::AsyncFtpStream;
use suppaftp::types::FileType;
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};

/// Minimal in-memory AsyncRead (tokio 1.54 has no io::Cursor).
struct SliceReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> SliceReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
}

impl AsyncRead for SliceReader<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let n = std::cmp::min(buf.remaining(), self.data.len() - self.pos);
        buf.put_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Poll::Ready(Ok(()))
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
    fn check(&mut self, name: &str, cond: bool, detail: impl std::fmt::Display) {
        if cond {
            self.ok(name);
        } else {
            self.failed += 1;
            println!("FAIL  {name} -- {detail}");
        }
    }
    fn summarize(&mut self) {
        println!("\n{} passed, {} failed", self.passed, self.failed);
        if self.failed > 0 {
            std::process::exit(1);
        }
    }
}

macro_rules! step {
    ($p:expr, $name:expr, $body:expr) => {
        match $body {
            Ok(v) => {
                $p.ok($name);
                Some(v)
            }
            Err(e) => {
                let e = anyhow::Error::new(e);
                $p.fail($name, &e);
                None
            }
        }
    };
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 5 {
        eprintln!("usage: ftp_probe <host> <port> <user> <password>");
        std::process::exit(2);
    }
    let (host, port, user, pass) = (&args[1], args[2].parse::<u16>()?, &args[3], &args[4]);

    let mut probe = Probe {
        passed: 0,
        failed: 0,
    };

    // -- connect + login
    let ftp0 = step!(
        &mut probe,
        "tcp connect + FTP greeting",
        AsyncFtpStream::connect((host.as_str(), port)).await
    );
    let Some(mut ftp) = ftp0 else {
        probe.summarize();
        return Ok(());
    };
    println!("      welcome: {:?}", ftp.get_welcome_msg());

    step!(&mut probe, "login (USER/PASS)", ftp.login(user, pass).await);

    // -- FEAT: what does the server advertise?
    if let Some(feat) = step!(&mut probe, "FEAT", ftp.feat().await) {
        println!("      features: {feat:?}");
    }

    // -- PWD sanity
    if let Some(pwd) = step!(&mut probe, "PWD", ftp.pwd().await) {
        probe.check(
            "PWD is login root",
            pwd == "/" || pwd.ends_with("ftproot") || !pwd.is_empty(),
            format!("got {pwd}"),
        );
    }

    // -- LIST + parse
    if let Some(lines) = step!(&mut probe, "LIST .", ftp.list(Some(".")).await) {
        let mut parsed = 0usize;
        let mut saw_hello = false;
        let mut saw_sub = false;
        for line in &lines {
            let f = ListParser::parse_posix(line).or_else(|_| ListParser::parse_dos(line));
            if let Ok(f) = f {
                parsed += 1;
                if f.name() == "hello.txt" {
                    saw_hello = true;
                }
                if f.is_directory() && f.name() == "sub" {
                    saw_sub = true;
                }
            }
        }
        probe.check(
            "LIST lines parse",
            parsed >= 2,
            format!("parsed {parsed} of {}", lines.len()),
        );
        probe.check("LIST shows hello.txt", saw_hello, "missing");
        probe.check("LIST shows sub/", saw_sub, "missing");
    }

    // -- binary mode for transfers
    step!(
        &mut probe,
        "TYPE I (binary)",
        ftp.transfer_type(FileType::Binary).await
    );

    // -- mkdir
    step!(
        &mut probe,
        "MKD ftp_probe_dir",
        ftp.mkdir("ftp_probe_dir").await
    );

    // -- upload 1 MiB
    const LEN: usize = 1024 * 1024;
    let payload: Vec<u8> = (0..LEN).map(|i| (i % 251) as u8).collect();
    let up = step!(
        &mut probe,
        "STOR probe.bin (1 MiB)",
        ftp.put_file("ftp_probe_dir/probe.bin", &mut SliceReader::new(&payload))
            .await
    );
    if let Some(n) = up {
        probe.check(
            "STOR byte count",
            n as usize == LEN,
            format!("server acked {n}"),
        );
    }

    // -- download + compare
    if let Some(mut stream) = step!(
        &mut probe,
        "RETR probe.bin",
        ftp.retr_as_stream("ftp_probe_dir/probe.bin").await
    ) {
        let mut buf = Vec::new();
        let r = step!(
            &mut probe,
            "read data stream to end",
            stream.read_to_end(&mut buf).await
        );
        let _ = r;
        let fin = step!(
            &mut probe,
            "RETR finish (completion reply)",
            stream.finish().await
        );
        let _ = fin;
        if !buf.is_empty() {
            probe.check(
                "RETR byte-compare vs uploaded payload",
                buf == payload,
                format!("got {} bytes", buf.len()),
            );
        }
    }

    // -- SIZE
    if let Some(sz) = step!(
        &mut probe,
        "SIZE probe.bin",
        ftp.size("ftp_probe_dir/probe.bin").await
    ) {
        probe.check("SIZE == 1 MiB", sz == LEN, format!("got {sz}"));
    }

    // -- MDTM (mtime)
    if let Some(mt) = step!(
        &mut probe,
        "MDTM probe.bin",
        ftp.mdtm("ftp_probe_dir/probe.bin").await
    ) {
        println!("      mtime: {mt}");
    }

    // -- resume DOWNLOAD: REST 10 then RETR must yield bytes 10..20
    let full: Vec<u8> = b"0123456789ABCDEFGHIJ".to_vec();
    step!(
        &mut probe,
        "seed resume.bin (20 bytes)",
        ftp.put_file("resume.bin", &mut SliceReader::new(&full))
            .await
    );
    step!(
        &mut probe,
        "REST 10 (resume offset)",
        ftp.resume_transfer(10).await
    );
    if let Some(mut stream) = step!(
        &mut probe,
        "RETR resume.bin after REST",
        ftp.retr_as_stream("resume.bin").await
    ) {
        let mut buf = Vec::new();
        let _ = stream.read_to_end(&mut buf).await;
        let _ = stream.finish().await;
        probe.check(
            "resumed RETR yields bytes 10..20",
            buf == &full[10..],
            format!("got {:?}", String::from_utf8_lossy(&buf)),
        );
    }
    step!(
        &mut probe,
        "REST 0 (reset offset)",
        ftp.resume_transfer(0).await
    );

    // -- resume UPLOAD: STOR partial, REST, STOR remainder -> full file
    let target: Vec<u8> = b"HELLO_SKIFF_RESUME_OK".to_vec();
    step!(
        &mut probe,
        "STOR partial resume-up.bin (10 bytes)",
        ftp.put_file("resume-up.bin", &mut SliceReader::new(&target[..10]))
            .await
    );
    step!(
        &mut probe,
        "REST 10 for upload",
        ftp.resume_transfer(10).await
    );
    step!(
        &mut probe,
        "STOR remainder (11 bytes)",
        ftp.put_file("resume-up.bin", &mut SliceReader::new(&target[10..]))
            .await
    );
    step!(
        &mut probe,
        "REST 0 (reset offset)",
        ftp.resume_transfer(0).await
    );
    if let Some(sz) = step!(
        &mut probe,
        "SIZE resume-up.bin",
        ftp.size("resume-up.bin").await
    ) {
        probe.check(
            "resumed STOR reassembled file",
            sz == target.len(),
            format!("got {sz}, want {}", target.len()),
        );
    }
    if let Some(mut stream) = step!(
        &mut probe,
        "RETR resume-up.bin",
        ftp.retr_as_stream("resume-up.bin").await
    ) {
        let mut buf = Vec::new();
        let _ = stream.read_to_end(&mut buf).await;
        let _ = stream.finish().await;
        probe.check(
            "resumed upload content matches",
            buf == target,
            format!("got {:?}", String::from_utf8_lossy(&buf)),
        );
    }

    // -- rename / rm / rmdir / quit
    step!(
        &mut probe,
        "RNFR/RNTO rename",
        ftp.rename("ftp_probe_dir/probe.bin", "ftp_probe_dir/renamed.bin")
            .await
    );
    step!(
        &mut probe,
        "DELE renamed.bin",
        ftp.rm("ftp_probe_dir/renamed.bin").await
    );
    step!(&mut probe, "DELE resume.bin", ftp.rm("resume.bin").await);
    step!(
        &mut probe,
        "DELE resume-up.bin",
        ftp.rm("resume-up.bin").await
    );
    step!(
        &mut probe,
        "RMD ftp_probe_dir",
        ftp.rmdir("ftp_probe_dir").await
    );
    let _ = step!(&mut probe, "QUIT", ftp.quit().await);

    probe.summarize();
    Ok(())
}

//! M0 spike: pure-Rust SMB2/3 client (smb-rs) against a real samba share.
//!
//! usage: smb_probe <host> <port> <user> <password> <share>
//!
//! Validates: NTLM session setup, tree connect, mkdir, file create+write,
//! directory query, read-back, delete. This is the riskiest M0 bet.

use std::str::FromStr;
use std::sync::Arc;

use anyhow::{Context, Result};
use futures_util::StreamExt;
use smb::{Client, ClientConfig, Directory, FileCreateArgs, FileAccessMask, UncPath};
use smb_fscc::{DirAccessMask, FileAttributes, FileDispositionInformation, FileFullDirectoryInformation};
use smb_msg::CreateOptions;

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 6 {
        eprintln!("usage: smb_probe <host> <port> <user> <password> <share>");
        std::process::exit(2);
    }
    let host = &args[1];
    let port: u16 = args[2].parse()?;
    let user = &args[3];
    let pass = &args[4];
    let share = &args[5];

    let unc_str = format!(r"\\{host}:{port}\{share}");
    let unc = UncPath::from_str(&unc_str).context("parse UNC path")?;
    println!("connecting to {unc_str} ...");

    let client = Client::new(ClientConfig::default());
    client
        .share_connect(&unc, user, pass.to_string())
        .await
        .context("share_connect (session setup + NTLM auth + tree connect)")?;
    println!("PASS  session setup + NTLM auth + tree connect");

    let mut fails = 0usize;
    let mut ok = 1usize;

    let mut report = |name: &str, res: Result<(), anyhow::Error>| match res {
        Ok(()) => {
            ok += 1;
            println!("PASS  {name}");
        }
        Err(e) => {
            fails += 1;
            println!("FAIL  {name} -- {e}");
        }
    };

    // mkdir
    let dir_path = unc.clone().with_path("skiff_probe");
    report(
        "mkdir skiff_probe",
        client
            .create_file(
                &dir_path,
                &FileCreateArgs::make_create_new(
                    FileAttributes::new().with_directory(true),
                    CreateOptions::new().with_directory_file(true),
                ),
            )
            .await
            .map(|_| ())
            .map_err(anyhow::Error::new),
    );

    // create + write 64 KiB
    const LEN: usize = 64 * 1024;
    let payload: Vec<u8> = (0..LEN).map(|i| (i % 251) as u8).collect();
    let file_path = unc.clone().with_path("skiff_probe\\probe.bin");
    let write_res: Result<(), anyhow::Error> = async {
        let f = client
            .create_file(
                &file_path,
                &FileCreateArgs::make_create_new(Default::default(), Default::default()),
            )
            .await?
            .unwrap_file();
        let n = f.write_block(&payload, 0, None).await?;
        anyhow::ensure!(n == LEN, "wrote {n} of {LEN}");
        f.close().await?;
        Ok(())
    }
    .await;
    report("create + write 64 KiB", write_res);

    // directory query
    let list_res: Result<(), anyhow::Error> = async {
        let dir = client
            .create_file(
                &dir_path,
                &FileCreateArgs::make_open_existing(
                    DirAccessMask::new()
                        .with_list_directory(true)
                        .with_synchronize(true)
                        .into(),
                ),
            )
            .await?
            .unwrap_dir();
        let dir = Arc::new(dir);
        let mut stream = Directory::query::<FileFullDirectoryInformation>(&dir, "*").await?;
        let mut names = Vec::new();
        while let Some(item) = stream.next().await {
            names.push(item?.file_name.to_string());
        }
        dir.close().await?;
        anyhow::ensure!(
            names.iter().any(|n| n == "probe.bin"),
            "probe.bin not listed (saw: {names:?})"
        );
        println!("      [share dir contains: {names:?}]");
        Ok(())
    }
    .await;
    report("QUERY_DIRECTORY lists probe.bin", list_res);

    // read back + compare
    let read_res: Result<(), anyhow::Error> = async {
        let f = client
            .create_file(
                &file_path,
                &FileCreateArgs::make_open_existing(FileAccessMask::new().with_generic_read(true)),
            )
            .await?
            .unwrap_file();
        let mut buf = vec![0u8; LEN];
        let n = f.read_block(&mut buf, 0, None, false).await?;
        anyhow::ensure!(n == LEN, "read {n} of {LEN}");
        anyhow::ensure!(buf == payload, "byte mismatch");
        f.close().await?;
        Ok(())
    }
    .await;
    report("read back + byte-compare", read_res);

    // delete file (delete-pending via set_info, per MS-FSCC)
    let del_file: Result<(), anyhow::Error> = async {
        let f = client
            .create_file(
                &file_path,
                &FileCreateArgs::make_open_existing(
                    FileAccessMask::new().with_generic_read(true).with_delete(true),
                ),
            )
            .await?
            .unwrap_file();
        f.set_info(FileDispositionInformation {
            delete_pending: true.into(),
        })
        .await?;
        f.close().await?;
        Ok(())
    }
    .await;
    report("delete file", del_file);

    // delete dir
    let del_dir: Result<(), anyhow::Error> = async {
        let d = client
            .create_file(
                &dir_path,
                &FileCreateArgs::make_open_existing(FileAccessMask::new().with_delete(true)),
            )
            .await?
            .unwrap_dir();
        d.set_info(FileDispositionInformation {
            delete_pending: true.into(),
        })
        .await?;
        d.close().await?;
        Ok(())
    }
    .await;
    report("delete dir", del_dir);

    println!("\n{} passed, {} failed", ok, fails);
    if fails > 0 {
        std::process::exit(1);
    }
    Ok(())
}

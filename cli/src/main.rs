//! skiff-cli — headless file transfers reusing skiff-core (roadmap 7.2).
//!
//! Session profiles are shared with the GUI: `sessions.json` from the
//! app config dir plus keyring secrets (service "skiff"). CLI-only
//! profiles live in `cli-profiles.json` beside it, and passwords fall
//! back to env vars (`SKIFF_PASSWORD_<ID>`, dots/dashes → underscores)
//! for headless boxes without a keyring daemon.
//!
//! Commands:
//!   skiff-cli [--config-dir DIR] profiles
//!   skiff-cli [--config-dir DIR] ls <session> [remote-dir]
//!   skiff-cli [--config-dir DIR] get <session> <remote> [local-dir]
//!   skiff-cli [--config-dir DIR] put <session> <local> [remote-dir]
//!   skiff-cli [--config-dir DIR] sync <session> <local-dir> <remote-dir>
//!       [--mode two-way|mirror-to-remote|mirror-to-local] [--dry-run]
//!
//! Sync convention: local dir = left, remote dir = right.
//! Exit codes: 0 ok, 1 error.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use skiff_core::adapters::ftp::{FtpConfig, FtpProto};
use skiff_core::adapters::sftp::{HostKeyMode, SftpConfig, SftpProto};
use skiff_core::adapters::smb::{SmbConfig, SmbProto};
use skiff_core::adapters::webdav::{WebdavConfig, WebdavProto};
use skiff_core::proto::{Proto, TransferOpts};
use skiff_core::sync::{plan, PlanDelete, Side, SyncEntry, SyncMode};

const KEYRING_SERVICE: &str = "skiff";
const APP_ID: &str = "app.skiff.desktop";

const USAGE: &str = "\
skiff-cli — headless Skiff transfers (profiles shared with the GUI)

Usage:
  skiff-cli [--config-dir DIR] <command>

Commands:
  profiles                          list known sessions
  ls <session> [remote-dir]         list a remote directory
  get <session> <remote> [local]    download a file or directory tree
  put <session> <local> [remote]    upload a file or directory tree
  sync <session> <local> <remote>   sync local (left) <-> remote (right)
      --mode two-way|mirror-to-remote|mirror-to-local
      --dry-run                     print the plan, copy nothing

Sessions come from sessions.json (the GUI's file) and cli-profiles.json
in the config dir. Passwords: SKIFF_PASSWORD_<ID> env var, then the OS
keyring (service \"skiff\"), then a \"password\" field (CLI profiles only).

Examples:
  skiff-cli profiles
  skiff-cli ls my-nas /var/www
  skiff-cli get my-nas /var/www/site.tar.gz ./
  skiff-cli sync my-nas ./backup /backups --mode mirror-to-remote --dry-run
";

// ---------- profiles ----------

#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Profile {
    pub id: String,
    pub protocol: String,
    pub host: String,
    pub port: Option<u16>,
    pub user: String,
    /// CLI profiles only — GUI sessions keep secrets in the keyring.
    pub password: Option<String>,
    pub key_path: Option<String>,
    pub start_dir: Option<String>,
    /// SMB share name (smb profiles).
    pub share: Option<String>,
    /// SMB NTLM domain/workgroup.
    pub domain: Option<String>,
}

fn home_dir() -> PathBuf {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

/// Config dir Tauri would use for the app identifier, or the override.
fn config_dir_from(override_dir: Option<&Path>) -> PathBuf {
    if let Some(d) = override_dir {
        return d.to_path_buf();
    }
    #[cfg(target_os = "macos")]
    {
        return home_dir()
            .join("Library")
            .join("Application Support")
            .join(APP_ID);
    }
    #[cfg(target_os = "windows")]
    {
        return PathBuf::from(std::env::var("APPDATA").unwrap_or_else(|_| "."))
            .join(APP_ID);
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Ok(x) = std::env::var("XDG_CONFIG_HOME") {
            if !x.is_empty() {
                return PathBuf::from(x).join(APP_ID);
            }
        }
        return home_dir().join(".config").join(APP_ID);
    }
}

/// GUI sessions first, then CLI-only profiles (GUI ids win on collision).
fn load_profiles(dir: &Path) -> Vec<Profile> {
    let mut out = Vec::new();
    if let Ok(text) = std::fs::read_to_string(dir.join("sessions.json")) {
        if let Ok(list) = serde_json::from_str::<Vec<Profile>>(&text) {
            out.extend(list);
        }
    }
    if let Ok(text) = std::fs::read_to_string(dir.join("cli-profiles.json")) {
        if let Ok(list) = serde_json::from_str::<Vec<Profile>>(&text) {
            for p in list {
                if !out.iter().any(|q| q.id == p.id) {
                    out.push(p);
                }
            }
        }
    }
    out
}

fn find<'a>(profiles: &'a [Profile], id: &str, dir: &Path) -> Result<&'a Profile, String> {
    profiles
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| format!("no session '{id}' — run 'skiff-cli profiles' (looked in {})", dir.display()))
}

fn secret_for(p: &Profile) -> Option<String> {
    let var = format!(
        "SKIFF_PASSWORD_{}",
        p.id.to_uppercase().replace(['.', '-'], "_")
    );
    if let Ok(v) = std::env::var(var) {
        return Some(v);
    }
    if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, &p.id) {
        if let Ok(v) = entry.get_password() {
            return Some(v);
        }
    }
    p.password.clone()
}

// ---------- connect ----------

async fn connect(p: &Profile) -> Result<Arc<dyn Proto>, String> {
    let secret = secret_for(p);
    let proto: Arc<dyn Proto> = match p.protocol.as_str() {
        "sftp" => {
            let cfg = SftpConfig {
                host: p.host.clone(),
                port: p.port.unwrap_or(22),
                user: p.user.clone(),
                password: secret,
                key_path: p.key_path.as_deref().map(PathBuf::from),
                key_passphrase: None,
                // Headless CLI has no prompt flow; the known-hosts
                // prompt lives in the GUI. Documented in the guide.
                host_key: HostKeyMode::AcceptAny,
                proxy: None,
                use_agent: false,
            };
            Arc::new(SftpProto::connect(&cfg).await.map_err(|e| e.to_string())?)
        }
        "ftp" => {
            let cfg = FtpConfig {
                host: p.host.clone(),
                port: p.port.unwrap_or(21),
                user: p.user.clone(),
                active: false,
                password: secret.unwrap_or_default(),
                encoding: None,
            };
            Arc::new(FtpProto::connect(&cfg).await.map_err(|e| e.to_string())?)
        }
        "webdav" => {
            let url = if p.host.contains("://") {
                p.host.clone()
            } else {
                let port = p.port.map(|x| format!(":{x}")).unwrap_or_default();
                format!("http://{}{}/", p.host, port)
            };
            let cfg = WebdavConfig {
                url,
                user: p.user.clone(),
                password: secret.unwrap_or_default(),
                proxy: None,
            };
            Arc::new(WebdavProto::new(&cfg).map_err(|e| e.to_string())?)
        }
        "smb" => {
            let share = p
                .share
                .clone()
                .ok_or_else(|| format!("profile '{}' (smb) needs a \"share\" field", p.id))?;
            let cfg = SmbConfig {
                host: p.host.clone(),
                port: p.port.unwrap_or(445),
                share,
                username: p.user.clone(),
                password: secret.unwrap_or_default(),
                domain: p.domain.clone().unwrap_or_default(),
            };
            Arc::new(SmbProto::connect(&cfg).await.map_err(|e| e.to_string())?)
        }
        other => {
            return Err(format!(
                "unknown protocol '{other}' (sftp/ftp/webdav/smb)"
            ))
        }
    };
    Ok(proto)
}

// ---------- helpers ----------

fn fmt_size(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

/// Slash-joined relative path (plan entries use '/').
fn rel_string(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn walk_local(root: &Path, cur: &Path, out: &mut Vec<SyncEntry>) -> Result<(), String> {
    for ent in std::fs::read_dir(cur).map_err(|e| e.to_string())? {
        let ent = ent.map_err(|e| e.to_string())?;
        let ft = ent.file_type().map_err(|e| e.to_string())?;
        if ft.is_symlink() {
            continue; // documented: symlinks are skipped
        }
        let rel = rel_string(root, &ent.path());
        if ft.is_dir() {
            out.push(SyncEntry { rel, is_dir: true, size: 0, modified_ms: 0 });
            walk_local(root, &ent.path(), out)?;
        } else {
            let md = ent.metadata().map_err(|e| e.to_string())?;
            let mms = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            out.push(SyncEntry { rel, is_dir: false, size: md.len(), modified_ms: mms });
        }
    }
    Ok(())
}

async fn walk_remote(proto: &dyn Proto, rdir: &Path, out: &mut Vec<SyncEntry>) -> Result<(), String> {
    walk_remote_rec(proto, rdir, "", out).await
}

/// Relative paths accumulate from entry NAMES, so the walk is independent
/// of how each adapter fills Entry.path (session-root-relative vs
/// listed-dir-relative). Live SMB test caught the earlier e.path-based
/// version collapsing deep paths to leaf names.
async fn walk_remote_rec(
    proto: &dyn Proto,
    dir: &Path,
    prefix: &str,
    out: &mut Vec<SyncEntry>,
) -> Result<(), String> {
    let entries = proto.list(dir).await.map_err(|e| e.to_string())?;
    for e in entries {
        if e.is_symlink {
            continue;
        }
        let rel = if prefix.is_empty() {
            e.name.clone()
        } else {
            format!("{prefix}/{}", e.name)
        };
        out.push(SyncEntry { rel: rel.clone(), is_dir: e.is_dir, size: e.size, modified_ms: 0 });
        if e.is_dir {
            Box::pin(walk_remote_rec(proto, &dir.join(&e.name), &rel, out)).await?;
        }
    }
    Ok(())
}

// ---------- commands ----------

async fn cmd_ls(proto: &dyn Proto, dir: &str) -> Result<(), String> {
    let path = Path::new(if dir.is_empty() { "/" } else { dir });
    let mut entries = proto.list(path).await.map_err(|e| e.to_string())?;
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    if entries.is_empty() {
        println!("(empty)");
        return Ok(());
    }
    for e in &entries {
        let kind = if e.is_dir { "d" } else if e.is_symlink { "l" } else { "-" };
        let size = if e.is_dir { "-".to_string() } else { fmt_size(e.size) };
        let slash = if e.is_dir { "/" } else { "" };
        println!("{kind} {size:>10}  {}{}", e.name, slash);
    }
    Ok(())
}

async fn download_tree(
    proto: &dyn Proto,
    rdir: &Path,
    ldir: &Path,
    opts: &TransferOpts,
    count: &mut u64,
) -> Result<(), String> {
    std::fs::create_dir_all(ldir).map_err(|e| e.to_string())?;
    let entries = proto.list(rdir).await.map_err(|e| e.to_string())?;
    for e in entries {
        if e.is_symlink {
            continue;
        }
        let rp = rdir.join(&e.name);
        let lp = ldir.join(&e.name);
        if e.is_dir {
            Box::pin(download_tree(proto, &rp, &lp, opts, count)).await?;
        } else {
            proto.download(&rp, &lp, opts).await.map_err(|e| e.to_string())?;
            *count += 1;
            println!("  ↓ {} ({})", lp.display(), fmt_size(e.size));
        }
    }
    Ok(())
}

async fn upload_tree(
    proto: &dyn Proto,
    ldir: &Path,
    rdir: &Path,
    opts: &TransferOpts,
    count: &mut u64,
) -> Result<(), String> {
    let entries = std::fs::read_dir(ldir).map_err(|e| e.to_string())?;
    for ent in entries {
        let ent = ent.map_err(|e| e.to_string())?;
        let ft = ent.file_type().map_err(|e| e.to_string())?;
        if ft.is_symlink() {
            continue;
        }
        let lp = ent.path();
        let rp = rdir.join(ent.file_name());
        if ft.is_dir() {
            proto.mkdir(&rp).await.map_err(|e| e.to_string())?;
            Box::pin(upload_tree(proto, &lp, &rp, opts, count)).await?;
        } else {
            let md = ent.metadata().map_err(|e| e.to_string())?;
            proto.upload(&lp, &rp, opts).await.map_err(|e| e.to_string())?;
            *count += 1;
            println!("  ↑ {} ({})", rp.display(), fmt_size(md.len()));
        }
    }
    Ok(())
}

async fn cmd_get(proto: &dyn Proto, remote: &str, local: &str) -> Result<(), String> {
    let rpath = Path::new(remote);
    let lroot = Path::new(if local.is_empty() { "." } else { local });
    let st = proto.stat(rpath).await.map_err(|e| e.to_string())?;
    let opts = TransferOpts::default();
    if st.is_dir {
        let mut count = 0u64;
        download_tree(proto, rpath, lroot, &opts, &mut count).await?;
        println!("downloaded {count} file(s) -> {}", lroot.display());
    } else {
        std::fs::create_dir_all(lroot).map_err(|e| e.to_string())?;
        let dest = lroot.join(&st.name);
        let n = proto.download(rpath, &dest, &opts).await.map_err(|e| e.to_string())?;
        println!("downloaded {} ({})", dest.display(), fmt_size(n));
    }
    Ok(())
}

async fn cmd_put(proto: &dyn Proto, local: &str, remote: &str) -> Result<(), String> {
    let lpath = Path::new(local);
    let rroot = Path::new(if remote.is_empty() { "/" } else { remote });
    let md = std::fs::metadata(lpath).map_err(|e| e.to_string())?;
    let opts = TransferOpts::default();
    if md.is_dir() {
        proto.mkdir(rroot).await.map_err(|e| e.to_string())?;
        let mut count = 0u64;
        upload_tree(proto, lpath, rroot, &opts, &mut count).await?;
        println!("uploaded {count} file(s) -> {remote}");
    } else {
        let n = proto.upload(lpath, rroot, &opts).await.map_err(|e| e.to_string())?;
        println!("uploaded {} ({})", rroot.display(), fmt_size(n));
    }
    Ok(())
}

/// Copy one plan entry (recursively expanding directories) between the
/// two sides. Local = left, remote = right.
async fn copy_entry(
    proto: &dyn Proto,
    lroot: &Path,
    rroot: &Path,
    from: Side,
    to: Side,
    rel: &str,
    opts: &TransferOpts,
) -> Result<u64, String> {
    let from_left = matches!(from, Side::Left);
    let to_left = matches!(to, Side::Left);
    if from_left {
        let sp = lroot.join(rel);
        let md = std::fs::symlink_metadata(&sp).map_err(|e| e.to_string())?;
        if md.is_dir() {
            let dp = if to_left { lroot.join(rel) } else { rroot.join(rel) };
            std::fs::create_dir_all(&dp).map_err(|e| e.to_string())?;
            let mut total = 0u64;
            for child in std::fs::read_dir(&sp).map_err(|e| e.to_string())? {
                let child = child.map_err(|e| e.to_string())?;
                let rel2 = format!("{rel}/{}", child.file_name().to_string_lossy());
                total += Box::pin(copy_entry(proto, lroot, rroot, from, to, &rel2, opts)).await?;
            }
            Ok(total)
        } else {
            let dp = if to_left { lroot.join(rel) } else { rroot.join(rel) };
            if let Some(parent) = dp.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            if to_left {
                // local->local never happens across sides; be safe
                std::fs::copy(&sp, &dp).map_err(|e| e.to_string())?;
                Ok(md.len())
            } else {
                let n = proto.upload(&sp, &dp, opts).await.map_err(|e| e.to_string())?;
                Ok(n)
            }
        }
    } else {
        let rp = rroot.join(rel);
        let st = proto.stat(&rp).await.map_err(|e| e.to_string())?;
        if st.is_dir {
            let dp = if to_left { lroot.join(rel) } else { rroot.join(rel) };
            std::fs::create_dir_all(&dp).map_err(|e| e.to_string())?;
            let mut total = 0u64;
            for e in proto.list(&rp).await.map_err(|e| e.to_string())? {
                if e.is_symlink {
                    continue;
                }
                let rel2 = format!("{rel}/{}", e.name);
                total += Box::pin(copy_entry(proto, lroot, rroot, from, to, &rel2, opts)).await?;
            }
            Ok(total)
        } else {
            let dp = if to_left { lroot.join(rel) } else { rroot.join(rel) };
            if let Some(parent) = dp.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let n = proto.download(&rp, &dp, opts).await.map_err(|e| e.to_string())?;
            Ok(n)
        }
    }
}

async fn cmd_sync(
    proto: &dyn Proto,
    ldir: &Path,
    rdir: &Path,
    mode: SyncMode,
    dry: bool,
) -> Result<(), String> {
    let mut left = Vec::new();
    walk_local(ldir, ldir, &mut left)?;
    let mut right = Vec::new();
    walk_remote(proto, rdir, &mut right).await?;
    if left.len() > 5000 || right.len() > 5000 {
        return Err("sync supports up to 5000 entries per side".into());
    }
    let plan = plan(&left, &right, mode);
    println!(
        "plan: {} copy/copy-dir, {} delete(s)  (local {} entries, remote {} entries)",
        plan.copies.len(),
        plan.deletes.len(),
        left.len(),
        right.len()
    );
    if dry {
        for c in &plan.copies {
            let from = if matches!(c.from, Side::Left) { "local" } else { "remote" };
            let to = if matches!(c.to, Side::Left) { "local" } else { "remote" };
            let kind = if c.is_dir { "dir " } else { "file" };
            println!("  copy {kind} {from} -> {to}: {}", c.rel);
        }
        for d in &plan.deletes {
            let side = if matches!(d.side, Side::Left) { "local" } else { "remote" };
            println!("  delete {side}: {}", d.rel);
        }
        return Ok(());
    }
    let opts = TransferOpts::default();
    let mut bytes = 0u64;
    for c in &plan.copies {
        let n = copy_entry(proto, ldir, rdir, c.from, c.to, &c.rel, &opts).await?;
        bytes += n;
        let from = if matches!(c.from, Side::Left) { "local" } else { "remote" };
        let to = if matches!(c.to, Side::Left) { "local" } else { "remote" };
        println!("  {} -> {} : {} ({})", from, to, c.rel, fmt_size(n));
    }
    // Deletes deepest-first so directory removals never hit non-empty dirs.
    let mut dels: Vec<&PlanDelete> = plan.deletes.iter().collect();
    dels.sort_by(|a, b| {
        b.rel.split('/').count().cmp(&a.rel.split('/').count()).then(b.rel.cmp(&a.rel))
    });
    for d in dels.iter() {
        if matches!(d.side, Side::Left) {
            let p = ldir.join(&d.rel);
            if p.is_dir() {
                std::fs::remove_dir_all(&p).map_err(|e| e.to_string())?;
            } else {
                std::fs::remove_file(&p).map_err(|e| e.to_string())?;
            }
        } else {
            proto.remove(&rdir.join(&d.rel)).await.map_err(|e| e.to_string())?;
        }
        println!("  deleted: {}", d.rel);
    }
    println!("sync done: {} copied item(s), {} deleted, {} transferred", plan.copies.len(), dels.len(), fmt_size(bytes));
    Ok(())
}

// ---------- args ----------

#[derive(Debug, PartialEq)]
enum Cmd {
    Profiles,
    Ls { session: String, path: String },
    Get { session: String, remote: String, local: String },
    Put { session: String, local: String, remote: String },
    Sync { session: String, local: String, remote: String, mode: SyncMode, dry: bool },
    Help,
}

fn parse_mode(s: &str) -> Result<SyncMode, String> {
    match s {
        "two-way" => Ok(SyncMode::TwoWayUpdate),
        "mirror-to-remote" => Ok(SyncMode::MirrorLeftToRight),
        "mirror-to-local" => Ok(SyncMode::MirrorRightToLeft),
        other => Err(format!(
            "unknown sync mode '{other}' (two-way | mirror-to-remote | mirror-to-local)"
        )),
    }
}

fn next_arg(argv: &[String], i: &mut usize, what: &str) -> Result<String, String> {
    let v = argv.get(*i).cloned().ok_or_else(|| format!("{what} — see 'skiff-cli help'"))?;
    *i += 1;
    Ok(v)
}

fn parse_args(argv: &[String]) -> Result<(Option<PathBuf>, Cmd), String> {
    let mut i = 0;
    let mut cfg: Option<PathBuf> = None;
    while i < argv.len() && argv[i].starts_with("--") {
        match argv[i].as_str() {
            "--config-dir" => {
                i += 1;
                cfg = Some(PathBuf::from(next_arg(argv, &mut i, "--config-dir needs a path")?));
            }
            "--help" | "-h" => {
                return Ok((cfg, Cmd::Help));
            }
            other => return Err(format!("unknown option '{other}'")),
        }
    }
    let cmd = match argv.get(i).map(|s| s.as_str()) {
        None => return Err(USAGE.to_string()),
        Some("help") => Cmd::Help,
        Some("profiles") => {
            i += 1;
            if i < argv.len() {
                return Err("profiles takes no arguments".into());
            }
            Cmd::Profiles
        }
        Some("ls") => {
            i += 1;
            let session = next_arg(argv, &mut i, "ls needs a session id")?;
            let path = argv.get(i).cloned().unwrap_or_default();
            Cmd::Ls { session, path }
        }
        Some("get") => {
            i += 1;
            let session = next_arg(argv, &mut i, "get needs a session id")?;
            let remote = next_arg(argv, &mut i, "get needs a remote path")?;
            let local = argv.get(i).cloned().unwrap_or_default();
            Cmd::Get { session, remote, local }
        }
        Some("put") => {
            i += 1;
            let session = next_arg(argv, &mut i, "put needs a session id")?;
            let local = next_arg(argv, &mut i, "put needs a local path")?;
            let remote = argv.get(i).cloned().unwrap_or_default();
            Cmd::Put { session, local, remote }
        }
        Some("sync") => {
            i += 1;
            let session = next_arg(argv, &mut i, "sync needs a session id")?;
            let local = next_arg(argv, &mut i, "sync needs a local dir")?;
            let remote = next_arg(argv, &mut i, "sync needs a remote dir")?;
            let mut mode = SyncMode::TwoWayUpdate;
            let mut dry = false;
            while i < argv.len() {
                match argv[i].as_str() {
                    "--dry-run" => dry = true,
                    "--mode" => {
                        i += 1;
                        mode = parse_mode(&next_arg(argv, &mut i, "--mode needs a value")?)?;
                        continue;
                    }
                    other => return Err(format!("unknown sync option '{other}'")),
                }
                i += 1;
            }
            Cmd::Sync { session, local, remote, mode, dry }
        }
        Some(other) => return Err(format!("unknown command '{other}' — see 'skiff-cli help'")),
    };
    Ok((cfg, cmd))
}

// ---------- main ----------

async fn run() -> Result<(), String> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let (cfg_override, cmd) = parse_args(&argv)?;
    if cmd == Cmd::Help {
        print!("{USAGE}");
        return Ok(());
    }
    let dir = config_dir_from(cfg_override.as_deref());
    let profiles = load_profiles(&dir);
    match cmd {
        Cmd::Help => Ok(()),
        Cmd::Profiles => {
            if profiles.is_empty() {
                println!("no sessions found (looked in {})", dir.display());
                println!("save one in the Skiff GUI, or add cli-profiles.json beside it");
            } else {
                for p in &profiles {
                    let port = p.port.map(|x| format!(":{x}")).unwrap_or_default();
                    println!("{:<16} {:<7} {}{}", p.id, p.protocol, p.host, port);
                }
            }
            Ok(())
        }
        Cmd::Ls { session, path } => {
            let p = find(&profiles, &session, &dir)?;
            let proto = connect(p).await?;
            cmd_ls(&*proto, &path).await
        }
        Cmd::Get { session, remote, local } => {
            let p = find(&profiles, &session, &dir)?;
            let proto = connect(p).await?;
            cmd_get(&*proto, &remote, &local).await
        }
        Cmd::Put { session, local, remote } => {
            let p = find(&profiles, &session, &dir)?;
            let proto = connect(p).await?;
            cmd_put(&*proto, &local, &remote).await
        }
        Cmd::Sync { session, local, remote, mode, dry } => {
            let ldir = Path::new(&local);
            if !ldir.is_dir() {
                return Err(format!("local directory not found: {local}"));
            }
            let p = find(&profiles, &session, &dir)?;
            let proto = connect(p).await?;
            cmd_sync(&*proto, ldir, Path::new(&remote), mode, dry).await
        }
    }
}

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("skiff-cli: {e}");
        std::process::exit(1);
    }
}

// ---------- tests ----------

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> Vec<String> {
        s.split_whitespace().map(|x| x.to_string()).collect()
    }

    #[test]
    fn parse_basic_commands() {
        let (_, c) = parse_args(&a("profiles")).unwrap();
        assert_eq!(c, Cmd::Profiles);
        let (_, c) = parse_args(&a("help")).unwrap();
        assert_eq!(c, Cmd::Help);
        let (_, c) = parse_args(&a("--help")).unwrap();
        assert_eq!(c, Cmd::Help);
        let (_, c) = parse_args(&a("ls my-nas")).unwrap();
        assert_eq!(c, Cmd::Ls { session: "my-nas".into(), path: String::new() });
        let (_, c) = parse_args(&a("ls my-nas /var/www")).unwrap();
        assert_eq!(c, Cmd::Ls { session: "my-nas".into(), path: "/var/www".into() });
        let (_, c) = parse_args(&a("get s r ./out")).unwrap();
        assert_eq!(c, Cmd::Get { session: "s".into(), remote: "r".into(), local: "./out".into() });
        let (_, c) = parse_args(&a("put s ./f")).unwrap();
        assert_eq!(c, Cmd::Put { session: "s".into(), local: "./f".into(), remote: String::new() });
    }

    #[test]
    fn parse_sync_flags() {
        let (_, c) = parse_args(&a("sync s ./l /r --dry-run")).unwrap();
        assert_eq!(c, Cmd::Sync { session: "s".into(), local: "./l".into(), remote: "/r".into(), mode: SyncMode::TwoWayUpdate, dry: true });
        let (_, c) = parse_args(&a("sync s ./l /r --mode mirror-to-remote")).unwrap();
        assert_eq!(c, Cmd::Sync { session: "s".into(), local: "./l".into(), remote: "/r".into(), mode: SyncMode::MirrorLeftToRight, dry: false });
        let (_, c) = parse_args(&a("sync s ./l /r --mode mirror-to-local --dry-run")).unwrap();
        assert_eq!(c, Cmd::Sync { session: "s".into(), local: "./l".into(), remote: "/r".into(), mode: SyncMode::MirrorRightToLeft, dry: true });
        let err = parse_args(&a("sync s ./l /r --mode bogus")).unwrap_err();
        assert!(err.contains("unknown sync mode"), "{err}");
    }

    #[test]
    fn parse_config_dir_and_errors() {
        let (cfg, c) = parse_args(&a("--config-dir /tmp/x profiles")).unwrap();
        assert_eq!(cfg, Some(PathBuf::from("/tmp/x")));
        assert_eq!(c, Cmd::Profiles);
        assert!(parse_args(&a("bogus")).unwrap_err().contains("unknown command"));
        assert!(parse_args(&a("ls")).unwrap_err().contains("session"));
        assert!(parse_args(&a("--nope x")).unwrap_err().contains("unknown option"));
        assert!(parse_args(&a("profiles extra")).unwrap_err().contains("no arguments"));
    }

    #[test]
    fn config_dir_override_wins() {
        assert_eq!(config_dir_from(Some(Path::new("/tmp/xdg"))), PathBuf::from("/tmp/xdg"));
    }

    #[test]
    fn profiles_merge_gui_first() {
        let dir = std::env::temp_dir().join(format!("skiff-cli-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("sessions.json"),
            r#"[{"id":"gui","protocol":"sftp","host":"h1","user":"u"},{"id":"shared","protocol":"ftp","host":"h2"}]"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("cli-profiles.json"),
            r#"[{"id":"cli","protocol":"webdav","host":"http://h3/dav/"},{"id":"shared","protocol":"smb","host":"h9","share":"x"}]"#,
        )
        .unwrap();
        let ps = load_profiles(&dir);
        assert_eq!(ps.len(), 3);
        assert_eq!(ps[0].id, "gui"); // GUI order first
        assert_eq!(ps[1].id, "shared"); // GUI wins the collision
        assert_eq!(ps[1].protocol, "ftp");
        assert_eq!(ps[2].id, "cli");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn secret_falls_back_to_profile_field() {
        // No env var set, no keyring daemon in CI/containers: the plain
        // profile field is the last resort.
        let p = Profile { id: "skiff-cli-test-nonce".into(), password: Some("password".into()), ..Default::default() };
        assert_eq!(secret_for(&p).as_deref(), Some("password"));
        let p2 = Profile { id: "skiff-cli-test-nonce2".into(), ..Default::default() };
        assert_eq!(secret_for(&p2), None);
    }

    #[test]
    fn fmt_sizes() {
        assert_eq!(fmt_size(0), "0 B");
        assert_eq!(fmt_size(1023), "1023 B");
        assert_eq!(fmt_size(1024), "1.0 KiB");
        assert_eq!(fmt_size(1536), "1.5 KiB");
        assert_eq!(fmt_size(1048576), "1.0 MiB");
    }

    #[test]
    fn walk_local_relative_slashes() {
        let dir = std::env::temp_dir().join(format!("skiff-cli-walk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.txt"), b"hello").unwrap();
        std::fs::write(dir.join("sub/b.txt"), b"x").unwrap();
        let mut out = Vec::new();
        walk_local(&dir, &dir, &mut out).unwrap();
        let mut rels: Vec<&str> = out.iter().map(|e| e.rel.as_str()).collect();
        rels.sort();
        assert_eq!(rels, vec!["a.txt", "sub", "sub/b.txt"]);
        assert!(out.iter().any(|e| e.rel == "a.txt" && !e.is_dir && e.size == 5));
        std::fs::remove_dir_all(&dir).ok();
    }
}

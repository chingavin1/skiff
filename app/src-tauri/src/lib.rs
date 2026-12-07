// Skiff backend: session registry + Tauri commands bridging the UI to
// skiff-core. All protocol work goes through the Proto trait — the UI never
// touches a protocol crate directly.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(Sessions::default())
        .manage(Transfers::default())
        .manage(Finds::default())
        .manage(Edits::default())
        // M7.1: cold-start skiff:// intents wait here until the UI pulls them.
        .manage(Mutex::new(None::<SkiffIntent>))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            // M7.1: warm start — a second launch (e.g. skiff:// protocol
            // activation) forwards its args here; the UI is already mounted,
            // so push the parsed intent as an event.
            if let Some(uri) = argv.iter().find(|a| a.starts_with("skiff://")) {
                if let Ok(intent) = parse_uri(uri) {
                    let _ = app.emit("skiff-uri", &intent);
                }
            }
        }))
        .setup(|app| {
            // M4: apply persisted settings at startup (speed limit, verify default).
            if let Ok(s) = read_settings(&app.handle().clone()) {
                let _ = set_speed_limit(s.speed_limit_kbps);
                set_verify(s.verify_default);
            }
            // M7.1: cold start — protocol activation launches us with the URI
            // in argv. Stash the parsed intent; the frontend pulls it via
            // take_pending_uri once mounted (emitting here would race the
            // UI's listen registration).
            if let Some(uri) = std::env::args().find(|a| a.starts_with("skiff://")) {
                if let Ok(intent) = parse_uri(&uri) {
                    if let Ok(mut p) = app.state::<Mutex<Option<SkiffIntent>>>().lock() {
                        *p = Some(intent);
                    }
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
        set_speed_limit,
        get_speed_limit,
        set_verify,
        get_settings,
        set_settings,
        quick_look,
        quick_look_local,
        edit_remote,
        finish_edit,
        read_edit_text,
        write_edit_text,
        backup_name_cmd,
        save_queue,
        load_queue,
        open_with_remote,
            home_dir,
            list_local,
            walk_local,
            local_exists,
            copy_local,
            mkdir_local,
            remove_local,
            rename_local,
            temp_dir,
            make_sync_plan,
            connect_session,
            disconnect_session,
            list_sessions,
            delete_session,
            reorder_sessions,
            notify_done,
            connect_saved_session,
            trust_host_key,
            list_remote,
            mkdir_remote,
            remove_remote,
            rename_remote,
            walk_remote,
            remote_find,
            find_cancel,
            remote_chmod,
            remote_chown,
            remote_symlink,
            remote_readlink,
            stat_remote,
            download,
            upload,
            cancel_transfer,
            save_log,
        take_pending_uri,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Skiff");
}

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager, State};

use skiff_core::adapters::ftp::{FtpConfig, FtpProto};
use skiff_core::proxy::ProxyConfig;
use skiff_core::adapters::s3::{S3Config, S3Proto};
use skiff_core::adapters::sftp::{HostKeyMode, SftpConfig, SftpProto};
use skiff_core::adapters::smb::{SmbConfig, SmbProto};
use skiff_core::adapters::webdav::{WebdavConfig, WebdavProto};
use skiff_core::proto::{Entry, Proto, ProtoError, TransferOpts};
use skiff_core::throttle::Throttle;
use skiff_core::uri::{parse_uri, SkiffIntent};
use std::sync::LazyLock;

/// App-wide transfer speed cap (None = unlimited); set from the UI.
static GLOBAL_LIMIT: LazyLock<std::sync::Mutex<Option<Arc<Throttle>>>> =
    LazyLock::new(|| std::sync::Mutex::new(None));

/// Opt-in SHA-256 verification for transfers started while enabled (M3-2).
static VERIFY_NEXT: AtomicBool = AtomicBool::new(false);

// ---------------------------------------------------------------- sessions

/// Per-session record: the live protocol handle plus the connect config
/// used to establish it, so M3-6 auto-reconnect can re-dial without user
/// input (the password rides along in memory only, same as during connect).
struct SessionRec {
    proto: Arc<dyn Proto>,
    config: ConnectConfig,
}

#[derive(Default)]
struct Sessions(Mutex<HashMap<String, SessionRec>>);

/// In-flight transfer cancel flags, keyed by the UI-assigned transfer id.
#[derive(Default)]
struct Transfers(Mutex<HashMap<String, Arc<AtomicBool>>>);

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ConnectConfig {
    protocol: String, // "sftp" | "ftp"
    host: String,
    port: Option<u16>,
    user: String,
    password: Option<String>,
    key_path: Option<String>,
    start_dir: Option<String>,
    local_dir: Option<String>,
    /// FTP only: use active mode (server connects back for data channels).
    #[serde(default)]
    active: bool,
    /// Optional proxy: "socks5://host:port" or "http://host:port" (M3-5).
    /// Used by SFTP and WebDAV; FTP/SMB ignore it (documented).
    #[serde(default)]
    proxy: Option<String>,
    /// M6.1: per-session file mask spec (include;exclude). None = use the
    /// global setting.
    #[serde(default)]
    mask: Option<String>,
    /// M6.4: sidebar group name (optional).
    #[serde(default)]
    group: Option<String>,
    /// M6.2: authenticate SFTP with ssh-agent / Pageant keys.
    #[serde(default)]
    use_agent: bool,
    /// M6.3: FTP character set label (None/"utf-8" = UTF-8).
    #[serde(default)]
    ftp_encoding: Option<String>,
    /// M8.1: S3 bucket (required for protocol "s3").
    #[serde(default)]
    bucket: Option<String>,
    /// M8.1: S3 signing region (None = us-east-1).
    #[serde(default)]
    region: Option<String>,
    /// M8.1: S3 path-style addressing (None = virtual-host).
    #[serde(default)]
    path_style: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EntryDto {
    name: String,
    path: String,
    is_dir: bool,
    size: u64,
    modified_ms: i64,
    mode: u32,
    is_symlink: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WalkItem {
    path: String,
    name: String,
    is_dir: bool,
    size: u64,
}

fn to_dto(e: &Entry) -> EntryDto {
    let modified_ms = e
        .modified
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    EntryDto {
        name: e.name.clone(),
        path: e.path.to_string_lossy().into_owned(),
        is_dir: e.is_dir,
        size: e.size,
        modified_ms,
        mode: e.mode,
        is_symlink: e.is_symlink,
    }
}

fn sort_entries(mut v: Vec<Entry>) -> Vec<Entry> {
    v.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    v
}

/// Parse the optional proxy string from the connect dialog.
fn parse_proxy(s: Option<&String>) -> Result<Option<ProxyConfig>, String> {
    match s {
        None => Ok(None),
        Some(t) => {
            let t = t.trim();
            if t.is_empty() {
                Ok(None)
            } else {
                ProxyConfig::parse(t).map(Some).map_err(|e| format!("proxy: {e}"))
            }
        }
    }
}

async fn proto_of(state: &Sessions, id: &str) -> Result<Arc<dyn Proto>, String> {
    state
        .0
        .lock()
        .unwrap()
        .get(id)
        .map(|r| r.proto.clone())
        .ok_or_else(|| format!("no such session: {id}"))
}

/// Map a transfer failure; cancelled transfers get a stable marker string.
fn map_transfer_err(e: ProtoError) -> String {
    match e {
        // Cancellation signal from count_io wrappers (see core/src/count_io.rs:
        // Interrupted is retried forever by tokio, so BrokenPipe is the abort).
        ProtoError::Io(e2) if e2.kind() == std::io::ErrorKind::BrokenPipe => {
            "transfer cancelled".to_string()
        }
        other => other.to_string(),
    }
}

// ---------------------------------------------------------------- local FS

#[tauri::command]
fn home_dir() -> String {
    std::env::var("HOME").unwrap_or_else(|_| "/".into())
}

#[tauri::command]
fn list_local(app: tauri::AppHandle, path: String) -> Result<Vec<EntryDto>, String> {
    let mask_set = effective_mask(&app, None).as_deref().map(skiff_core::mask::MaskSet::parse);
    let p = PathBuf::from(&path);
    let rd = std::fs::read_dir(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let mut out = Vec::new();
    for entry in rd.flatten() {
        // M6.1: name-based mask filter (global setting).
        let mname = entry.file_name().to_string_lossy().into_owned();
        if !mask_set.as_ref().map_or(true, |m| m.matches(&mname)) {
            continue;
        }
        let Ok(md) = entry.metadata() else { continue };
        let modified_ms = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            md.permissions().mode() & 0o7777
        };
        #[cfg(not(unix))]
        let mode = 0u32;
        // file_type() does NOT follow symlinks (metadata() above does).
        let is_symlink = entry.file_type().map(|t| t.is_symlink()).unwrap_or(false);
        out.push(EntryDto {
            name: entry.file_name().to_string_lossy().into_owned(),
            path: entry.path().to_string_lossy().into_owned(),
            is_dir: md.is_dir(),
            size: md.len(),
            modified_ms,
            mode,
            is_symlink,
        });
    }
    out.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(out)
}

/// Recursive walk for folder transfers. Symlinked dirs are never followed
/// (loop safety); limits keep huge trees from freezing the UI thread.
#[tauri::command]
fn walk_local(app: tauri::AppHandle, root: String, max_items: Option<u32>) -> Result<Vec<WalkItem>, String> {
    let mask_set = effective_mask(&app, None).as_deref().map(skiff_core::mask::MaskSet::parse);
    let limit = max_items.unwrap_or(5000) as usize;
    let mut out = Vec::new();
    let mut queue: Vec<(PathBuf, u32)> = vec![(PathBuf::from(&root), 0)];
    while let Some((dir, depth)) = queue.pop() {
        if depth > 32 || out.len() >= limit {
            break;
        }
        let rd = match std::fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(_) => continue,
        };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            // file_type() comes from the directory entry and does NOT follow
            // symlinks — symlinked dirs are skipped for loop safety.
            let Ok(ft) = e.file_type() else {
                continue;
            };
            let is_link = ft.is_symlink();
            let is_dir = ft.is_dir();
            // M6.1: masked entries (and whole subtrees) are skipped.
            let wname = e.file_name().to_string_lossy().into_owned();
            if !mask_set.as_ref().map_or(true, |m| m.matches(&wname)) {
                continue;
            }
            let size = if is_link {
                0
            } else {
                e.metadata().map(|m| m.len()).unwrap_or(0)
            };
            out.push(WalkItem {
                path: e.path().to_string_lossy().into_owned(),
                name: e.file_name().to_string_lossy().into_owned(),
                is_dir,
                size,
            });
            if is_dir && !is_link {
                queue.push((e.path(), depth + 1));
            }
        }
    }
    Ok(out)
}

#[tauri::command]
fn local_exists(path: String) -> bool {
    Path::new(&path).exists()
}

#[tauri::command]
async fn copy_local(from: String, to: String) -> Result<(), String> {
    if let Some(parent) = Path::new(&to).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    tokio::fs::copy(&from, &to)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn mkdir_local(path: String) -> Result<(), String> {
    std::fs::create_dir_all(&path).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_local(path: String, recursive: Option<bool>) -> Result<(), String> {
    let p = Path::new(&path);
    let md = std::fs::symlink_metadata(p).map_err(|e| e.to_string())?;
    if md.is_dir() {
        if recursive.unwrap_or(false) {
            std::fs::remove_dir_all(p).map_err(|e| e.to_string())
        } else {
            std::fs::remove_dir(p).map_err(|e| e.to_string())
        }
    } else {
        std::fs::remove_file(p).map_err(|e| e.to_string())
    }
}

#[tauri::command]
fn rename_local(from: String, to: String) -> Result<(), String> {
    std::fs::rename(&from, &to).map_err(|e| e.to_string())
}

/// Scratch space for remote-to-remote copies (download here, upload, delete).
/// M5.1 sync: plan a folder sync from two flat entry lists. Pure core
/// logic (skiff_core::sync — unit-tested); the frontend maps compare rows
/// onto SyncEntry and executes the returned plan through the transfer
/// queue (dirs expand recursively) plus delete commands.
#[tauri::command]
fn make_sync_plan(
    left: Vec<skiff_core::sync::SyncEntry>,
    right: Vec<skiff_core::sync::SyncEntry>,
    mode: skiff_core::sync::SyncMode,
) -> skiff_core::sync::SyncPlan {
    skiff_core::sync::plan(&left, &right, mode)
}

#[tauri::command]
fn temp_dir(app: tauri::AppHandle) -> Result<String, String> {
    use tauri::Manager;
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    let t = dir.join("temp");
    std::fs::create_dir_all(&t).map_err(|e| e.to_string())?;
    Ok(t.to_string_lossy().into_owned())
}

/// Set (or clear, with None) the app-wide transfer speed limit in KiB/s.
#[tauri::command]
fn set_speed_limit(kbps: Option<u64>) -> Result<(), String> {
    let throttle = kbps
        .filter(|k| *k > 0)
        .map(|k| Throttle::new(k.saturating_mul(1024)));
    *GLOBAL_LIMIT.lock().map_err(|e| e.to_string())? = throttle;
    Ok(())
}

/// An in-flight remote edit: temp file + the remote's state at download
/// time, used for the conflict check when the edit is finished.
#[derive(Debug, Clone)]
struct EditSession {
    tmp: std::path::PathBuf,
    size: u64,
    mtime_ms: i64,
}

#[derive(Default)]
struct Edits(std::sync::Mutex<HashMap<String, EditSession>>);

fn entry_mtime_ms(e: &Entry) -> i64 {
    e.modified
        .map(|t| {
            t.duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0)
        })
        .unwrap_or(0)
}

#[allow(dead_code)] // M5.2: superseded by the in-app editor; kept for a future external-editor action.
/// Launch `editor <file>` in a terminal emulator (M3-4 remote editing).
/// Tries the common emulators per platform; the editor comes from
/// $VISUAL/$EDITOR (whitespace-split, so "code --wait" works).
fn spawn_terminal(editor: &str, tmp: &std::path::Path) -> Result<(), String> {
    let file = tmp.to_string_lossy().to_string();
    let mut parts = editor.split_whitespace();
    let prog = parts.next().ok_or("empty editor command")?;
    let ed_args: Vec<String> = parts.map(|s| s.to_string()).collect();

    #[cfg(target_os = "linux")]
    {
        let attempts: [(&str, Vec<String>); 4] = [
            ("konsole", {
                let mut v = vec!["-e".to_string(), prog.to_string()];
                v.extend(ed_args.iter().cloned());
                v.push(file.clone());
                v
            }),
            ("gnome-terminal", {
                let mut v = vec!["--".to_string(), prog.to_string()];
                v.extend(ed_args.iter().cloned());
                v.push(file.clone());
                v
            }),
            ("xterm", {
                let mut v = vec!["-e".to_string(), prog.to_string()];
                v.extend(ed_args.iter().cloned());
                v.push(file.clone());
                v
            }),
            ("x-terminal-emulator", {
                let mut v = vec!["-e".to_string(), prog.to_string()];
                v.extend(ed_args.iter().cloned());
                v.push(file.clone());
                v
            }),
        ];
        for (term, args) in attempts {
            let mut cmd = std::process::Command::new(term);
            cmd.args(&args)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            if cmd.spawn().is_ok() {
                return Ok(());
            }
        }
        Err("no terminal emulator found (tried konsole, gnome-terminal, xterm, x-terminal-emulator)".into())
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmdstr = format!("{prog}");
        for a in &ed_args {
            cmdstr.push(' ');
            cmdstr.push_str(a);
        }
        cmdstr.push(' ');
        cmdstr.push_str(&file.replace('"', "\\\""));
        let script = format!("tell application \"Terminal\" to do script \"{cmdstr}\"");
        std::process::Command::new("osascript")
            .args(["-e", &script])
            .spawn()
            .map_err(|e| format!("osascript: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmdstr = prog.to_string();
        for a in &ed_args {
            cmdstr.push(' ');
            cmdstr.push_str(a);
        }
        cmdstr.push(' ');
        cmdstr.push_str(&file);
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &cmdstr])
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// M5.4: open a file with the OS default application (xdg-open / open /
/// cmd start). Detached — the temp copy is left for the OS to clean up.
fn spawn_opener(tmp: &std::path::Path) -> Result<(), String> {
    let file = tmp.to_string_lossy().to_string();
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(&file)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("xdg-open: {e} — is xdg-utils installed?"))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&file)
            .spawn()
            .map_err(|e| format!("open: {e}"))?;
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &file])
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// M5.4: open a remote file with the OS default application. Temp-
/// downloads (no edit session — nothing uploads back) and spawns
/// xdg-open / open / start. 64 MiB cap.
#[tauri::command]
async fn open_with_remote(
    state: State<'_, Sessions>,
    id: String,
    path: String,
) -> Result<String, String> {
    let proto = proto_of(&state, &id).await?;
    let p = Path::new(&path);
    let entry = proto.stat(p).await.map_err(|e| e.to_string())?;
    if entry.is_dir {
        return Err("cannot open a directory".into());
    }
    if entry.size > 64 * 1024 * 1024 {
        return Err(format!(
            "file is {} bytes — over the 64 MiB open-with cap",
            entry.size
        ));
    }
    let ext = path.rsplit('.').next().unwrap_or("bin").to_lowercase();
    let tmp = std::env::temp_dir().join(format!(
        "skiff-open-{}-{}.{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
        ext
    ));
    proto
        .download_progress(
            p,
            tmp.as_path(),
            &TransferOpts::default(),
            Box::new(|_n: u64| true),
        )
        .await
        .map_err(map_transfer_err)?;
    spawn_opener(&tmp)?;
    Ok(tmp.to_string_lossy().into_owned())
}

/// M5.3: format a backup name for `name` at the current instant (UTC).
/// Used by the sync executor before overwrite copies.
#[tauri::command]
fn backup_name_cmd(name: String) -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    skiff_core::backup::backup_name(&name, ms)
}

/// M5.2 built-in editor: read the edit temp copy into the UI. Capped at
/// the 8 MiB edit limit; non-UTF-8 content is refused (use an external
/// editor for binary / legacy-encoding files).
#[tauri::command]
fn read_edit_text(path: String) -> Result<String, String> {
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    if bytes.len() > 8 * 1024 * 1024 {
        return Err("file is over the 8 MiB edit cap".into());
    }
    String::from_utf8(bytes)
        .map_err(|_| "file is not valid UTF-8 text — use an external editor".to_string())
}

/// M5.2: write the edited buffer back to the edit temp file; the existing
/// finish_edit command then conflict-checks, uploads and cleans up.
#[tauri::command]
fn write_edit_text(path: String, contents: String) -> Result<(), String> {
    std::fs::write(&path, contents.as_bytes()).map_err(|e| e.to_string())
}

/// Download a remote file to a temp copy and open it in the built-in
/// editor (M3-4 download + M5.2 in-app UI). The remote's size+mtime are
/// recorded for the conflict check in `finish_edit`. 8 MiB cap.
#[tauri::command]
async fn edit_remote(
    state: State<'_, Sessions>,
    edits: State<'_, Edits>,
    id: String,
    path: String,
) -> Result<String, String> {
    let proto = proto_of(&state, &id).await?;
    let p = Path::new(&path);
    let entry = proto.stat(p).await.map_err(|e| e.to_string())?;
    if entry.is_dir {
        return Err("cannot edit a directory".into());
    }
    if entry.size > 8 * 1024 * 1024 {
        return Err(format!(
            "file is {} bytes — over the 8 MiB edit cap",
            entry.size
        ));
    }
    let ext = path.rsplit('.').next().unwrap_or("txt").to_lowercase();
    let tmp = std::env::temp_dir().join(format!(
        "skiff-edit-{}-{}.{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
        ext
    ));
    proto
        .download_progress(
            p,
            tmp.as_path(),
            &TransferOpts::default(),
            Box::new(|_n: u64| true),
        )
        .await
        .map_err(map_transfer_err)?;

    edits.0.lock().unwrap().insert(
        path.clone(),
        EditSession {
            tmp: tmp.clone(),
            size: entry.size,
            mtime_ms: entry_mtime_ms(&entry),
        },
    );

    // M5.2: the in-app editor is the primary path — no external terminal
    // spawn here anymore (spawn_terminal is kept for a future
    // "edit with external editor" action).
    Ok(tmp.to_string_lossy().to_string())
}

/// Finish (or discard) a remote edit. On finish: conflict-check the remote
/// against the state recorded at download time, then re-upload the temp
/// copy. The temp file is always removed.
#[tauri::command]
async fn finish_edit(
    app: tauri::AppHandle,
    state: State<'_, Sessions>,
    edits: State<'_, Edits>,
    id: String,
    path: String,
    upload: bool,
) -> Result<String, String> {
    let sess = edits
        .0
        .lock()
        .unwrap()
        .remove(&path)
        .ok_or("no edit session for this file")?;
    if !upload {
        let _ = std::fs::remove_file(&sess.tmp);
        return Ok("discarded".into());
    }
    let proto = proto_of(&state, &id).await?;
    let entry = proto.stat(Path::new(&path)).await.map_err(|e| e.to_string())?;
    if entry.size != sess.size || entry_mtime_ms(&entry) != sess.mtime_ms {
        let _ = std::fs::remove_file(&sess.tmp);
        return Err(
            "the remote file changed since you started editing — your edits were NOT uploaded; re-download and edit again".into(),
        );
    }
    // M5.3: keep a timestamped backup of the target before overwriting
    // (setting default ON). A failed backup aborts the upload — Skiff
    // never clobbers without a backup while the setting is on.
    let cfg = read_settings(&app).unwrap_or_default();
    if cfg.backup_before_edit {
        let p = Path::new(&path);
        let dir = p.parent().unwrap_or(Path::new(""));
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let base = p.file_name().and_then(|s| s.to_str()).unwrap_or("file");
        let bak = dir.join(skiff_core::backup::backup_name(base, now_ms));
        if let Err(e) = proto.rename(p, &bak).await {
            let _ = std::fs::remove_file(&sess.tmp);
            return Err(format!(
                "backup rename failed ({e}) — upload aborted, nothing was overwritten"
            ));
        }
    }
    proto
        .upload_progress(
            Path::new(&sess.tmp),
            Path::new(&path),
            &TransferOpts {
                resume: false,
                ..Default::default()
            },
            Box::new(|_n: u64| true),
        )
        .await
        .map_err(map_transfer_err)?;
    let _ = std::fs::remove_file(&sess.tmp);
    Ok("uploaded".into())
}

/// Quick-look preview payload (M3-3): classify + head-read a file without
/// a full download.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct QuickLookDto {
    /// "text" | "image" | "pdf" | "binary" | "too-large"
    kind: String,
    text: Option<String>,
    /// base64 of the file head (images/PDFs).
    data: Option<String>,
    mime: Option<String>,
    size: u64,
    truncated: bool,
    message: Option<String>,
}

const QL_TEXT_EXT: &[&str] = &[
    "txt", "md", "json", "yaml", "yml", "toml", "ini", "cfg", "conf", "config", "log", "csv",
    "tsv", "sql", "sh", "bash", "zsh", "py", "rs", "js", "mjs", "cjs", "ts", "tsx", "jsx",
    "svelte", "css", "scss", "html", "htm", "xml", "plist", "properties", "env", "gitignore",
    "gitattributes", "dockerfile", "makefile", "mk", "cmake", "gradle", "c", "h", "cpp", "hpp",
    "java", "go", "rb", "php", "pl", "lua", "diff", "patch",
];
const QL_IMG_EXT: &[(&str, &str)] = &[
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("bmp", "image/bmp"),
    ("ico", "image/x-icon"),
    ("svg", "image/svg+xml"),
];
const QL_TEXT_HEAD: u64 = 256 * 1024;
const QL_IMG_MAX: u64 = 10 * 1024 * 1024;
const QL_PDF_MAX: u64 = 32 * 1024 * 1024;

fn ql_ext(path: &str) -> String {
    path.rsplit('.').next().unwrap_or("").to_lowercase()
}

/// Shared DTO builder: `head` is what the caller read (capped at the
/// per-kind limit + 1 so truncation/oversize is detectable).
fn ql_dto(size: u64, ext: &str, head: &[u8]) -> QuickLookDto {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let img = QL_IMG_EXT.iter().find(|(e, _)| *e == ext);
    if img.is_none() && ext != "pdf" && !QL_TEXT_EXT.contains(&ext) {
        return QuickLookDto {
            kind: "binary".into(),
            text: None,
            data: None,
            mime: None,
            size,
            truncated: false,
            message: Some(format!("No preview — {size} bytes")),
        };
    }
    if let Some((_, mime)) = img {
        if head.len() as u64 > QL_IMG_MAX {
            return QuickLookDto {
                kind: "too-large".into(),
                text: None,
                data: None,
                mime: None,
                size,
                truncated: false,
                message: Some(format!("Image is {size} bytes — over the 10 MiB preview cap")),
            };
        }
        return QuickLookDto {
            kind: "image".into(),
            text: None,
            data: Some(STANDARD.encode(head)),
            mime: Some(mime.to_string()),
            size,
            truncated: false,
            message: None,
        };
    }
    if ext == "pdf" {
        if head.len() as u64 > QL_PDF_MAX {
            return QuickLookDto {
                kind: "too-large".into(),
                text: None,
                data: None,
                mime: None,
                size,
                truncated: false,
                message: Some(format!("PDF is {size} bytes — over the 32 MiB preview cap")),
            };
        }
        return QuickLookDto {
            kind: "pdf".into(),
            text: None,
            data: Some(STANDARD.encode(head)),
            mime: Some("application/pdf".into()),
            size,
            truncated: false,
            message: None,
        };
    }
    // text
    let truncated = head.len() as u64 > QL_TEXT_HEAD;
    let shown = if truncated {
        &head[..QL_TEXT_HEAD as usize]
    } else {
        head
    };
    QuickLookDto {
        kind: "text".into(),
        text: Some(String::from_utf8_lossy(shown).to_string()),
        data: None,
        mime: None,
        size,
        truncated,
        message: None,
    }
}

/// Read the first `n` bytes of a local file.
fn read_head(path: &str, n: u64) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut buf = vec![0u8; n as usize];
    let mut got = 0usize;
    while got < buf.len() {
        match f.read(&mut buf[got..])? {
            0 => break,
            k => got += k,
        }
    }
    buf.truncate(got);
    Ok(buf)
}

/// Quick-look a remote file (M3-3): stat, classify by extension, head-read
/// via ranged reads. No full download for text previews.
#[tauri::command]
async fn quick_look(
    state: State<'_, Sessions>,
    id: String,
    path: String,
) -> Result<QuickLookDto, String> {
    let proto = proto_of(&state, &id).await?;
    let p = Path::new(&path);
    let entry = proto.stat(p).await.map_err(|e| e.to_string())?;
    let ext = ql_ext(&path);
    let cap = if QL_TEXT_EXT.contains(&ext.as_str()) {
        QL_TEXT_HEAD + 1
    } else if QL_IMG_EXT.iter().any(|(e, _)| *e == ext) {
        QL_IMG_MAX + 1
    } else if ext == "pdf" {
        QL_PDF_MAX + 1
    } else {
        0
    };
    if cap == 0 {
        return Ok(ql_dto(entry.size, &ext, &[]));
    }
    let head = proto.read_range(p, 0, cap).await.map_err(|e| e.to_string())?;
    Ok(ql_dto(entry.size, &ext, &head))
}

/// Quick-look a local file (same classification, local reads).
#[tauri::command]
async fn quick_look_local(path: String) -> Result<QuickLookDto, String> {
    let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
    let ext = ql_ext(&path);
    let cap = if QL_TEXT_EXT.contains(&ext.as_str()) {
        QL_TEXT_HEAD + 1
    } else if QL_IMG_EXT.iter().any(|(e, _)| *e == ext) {
        QL_IMG_MAX + 1
    } else if ext == "pdf" {
        QL_PDF_MAX + 1
    } else {
        0
    };
    if cap == 0 {
        return Ok(ql_dto(meta.len(), &ext, &[]));
    }
    let head = read_head(&path, cap).map_err(|e| e.to_string())?;
    Ok(ql_dto(meta.len(), &ext, &head))
}

/// Enable/disable opt-in SHA-256 verification of completed transfers.
#[tauri::command]
fn set_verify(on: bool) {
    VERIFY_NEXT.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Current app-wide speed limit in KiB/s (None = unlimited).
#[tauri::command]
fn get_speed_limit() -> Option<u64> {
    GLOBAL_LIMIT
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|t| t.min_rate_bps() / 1024))
}

#[tauri::command]
fn save_log(app: tauri::AppHandle, contents: String) -> Result<String, String> {
    use tauri::Manager;
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let p = dir.join("transfer-log.txt");
    std::fs::write(&p, contents).map_err(|e| e.to_string())?;
    Ok(p.to_string_lossy().into_owned())
}

// ------------------------------------------------------------ saved sessions

/// A connection the user asked us to remember. Metadata only — the password
/// lives in the OS keychain (macOS Keychain / Windows Credential Manager /
/// Secret Service), never in this file.
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct SavedSession {
    id: String,
    protocol: String,
    host: String,
    port: Option<u16>,
    user: String,
    key_path: Option<String>,
    #[serde(default)]
    start_dir: Option<String>,
    #[serde(default)]
    local_dir: Option<String>,
    #[serde(default)]
    proxy: Option<String>,
    /// M6.1: per-session file mask spec (include;exclude). None = fall
    /// back to the global setting.
    #[serde(default)]
    mask: Option<String>,
    /// M6.4: sidebar group name. None = ungrouped.
    #[serde(default)]
    group: Option<String>,
    /// M6.2: SFTP ssh-agent / Pageant auth.
    #[serde(default)]
    use_agent: bool,
    /// M6.3: FTP character set label. None = UTF-8.
    #[serde(default)]
    ftp_encoding: Option<String>,
    /// M8.1: S3 bucket.
    #[serde(default)]
    bucket: Option<String>,
    /// M8.1: S3 signing region. None = us-east-1.
    #[serde(default)]
    region: Option<String>,
    /// M8.1: S3 path-style addressing. None = virtual-host.
    #[serde(default)]
    path_style: Option<bool>,
}

const KEYRING_SERVICE: &str = "skiff";

fn keyring_set(id: &str, secret: &str) -> Result<(), String> {
    keyring::Entry::new(KEYRING_SERVICE, id)
        .map_err(|e| e.to_string())?
        .set_password(secret)
        .map_err(|e| e.to_string())
}

fn keyring_get(id: &str) -> Option<String> {
    keyring::Entry::new(KEYRING_SERVICE, id)
        .ok()?
        .get_password()
        .ok()
}

fn keyring_delete(id: &str) {
    if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, id) {
        let _ = entry.delete_credential();
    }
}

fn sessions_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("sessions.json"))
}

fn read_sessions(app: &tauri::AppHandle) -> Result<Vec<SavedSession>, String> {
    let p = sessions_path(app)?;
    if !p.exists() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(&p).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn write_sessions(app: &tauri::AppHandle, list: &[SavedSession]) -> Result<(), String> {
    let p = sessions_path(app)?;
    let text = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
    std::fs::write(&p, text).map_err(|e| e.to_string())
}

// ------------------------------------------------------------ settings (M4)

/// App-level settings, persisted to settings.json in the config dir (same
/// pattern as sessions.json). Only settings that are actually wired into
/// behaviour live here — the settings window grows sections as features land.
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase", default)]
struct Settings {
    /// Overrides $VISUAL/$EDITOR for remote editing (e.g. "code --wait").
    editor: Option<String>,
    /// Global speed limit in KB/s applied at startup; None = unlimited.
    speed_limit_kbps: Option<u64>,
    /// Default state of the transfer panel's SHA-256 verify toggle.
    verify_default: bool,
    /// Pre-fill for the connect dialog's proxy field.
    default_proxy: Option<String>,
    /// M5.3: rename a target to `<name>.bak-YYYYMMDDHHMMSS` (UTC) before
    /// an overwrite upload (edit flow + sync copies). Default ON.
    backup_before_edit: bool,
    /// M6.1: global file mask spec (include;exclude) applied to listings,
    /// walks and find. Sessions with their own mask win. None = show all.
    masks: Option<String>,
    /// M6.6: fire an OS notification when a transfer completes. Default on.
    notify_on_complete: bool,
    /// M7.3: accent color for highlight elements (None = app default
    /// #0a84ff). Applied as the --accent CSS variable.
    accent: Option<String>,
    /// M7.3: custom keyboard shortcuts (action id -> accelerator like
    /// "Mod+Shift+F"). Empty = built-in defaults.
    keymap: std::collections::HashMap<String, String>,
    /// M7.3: toolbar toggles.
    show_sync_btn: bool,
    show_status_bar: bool,
    /// M7.4: UI language ("en", "de", ...). Unknown codes fall back to en.
    language: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            editor: None,
            speed_limit_kbps: None,
            verify_default: false,
            default_proxy: None,
            backup_before_edit: true,
            masks: None,
            notify_on_complete: true,
            accent: None,
            keymap: Default::default(),
            show_sync_btn: true,
            show_status_bar: true,
            language: "en".into(),
        }
    }
}

fn settings_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("settings.json"))
}

fn read_settings(app: &tauri::AppHandle) -> Result<Settings, String> {
    let p = settings_path(app)?;
    if !p.exists() {
        return Ok(Settings::default());
    }
    let text = std::fs::read_to_string(&p).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn write_settings(app: &tauri::AppHandle, settings: &Settings) -> Result<(), String> {
    let p = settings_path(app)?;
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    std::fs::write(&p, text).map_err(|e| e.to_string())
}

fn queue_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("queue.json"))
}

/// M6.5: persist unfinished transfers. The frontend maps queue items to a
/// plain JSON array (ids + paths only — never credentials); this just
/// writes it. Small file, rewritten at most every couple of seconds.
#[tauri::command]
fn save_queue(app: tauri::AppHandle, data: String) -> Result<(), String> {
    if data.len() > 1_048_576 {
        return Err("queue payload too large (>1 MiB)".into());
    }
    let p = queue_path(&app)?;
    std::fs::write(&p, data).map_err(|e| e.to_string())
}

/// M6.5: load the persisted queue ("" = nothing persisted).
#[tauri::command]
fn load_queue(app: tauri::AppHandle) -> Result<String, String> {
    let p = queue_path(&app)?;
    if !p.exists() {
        return Ok(String::new());
    }
    std::fs::read_to_string(&p).map_err(|e| e.to_string())
}

/// M6.4: reorder saved sessions (sidebar drag-to-reorder). Ids missing
/// from the list keep their relative order at the end.
#[tauri::command]
fn reorder_sessions(app: tauri::AppHandle, ids: Vec<String>) -> Result<(), String> {
    let list = read_sessions(&app)?;
    let mut out: Vec<SavedSession> = Vec::with_capacity(list.len());
    for id in &ids {
        if let Some(s) = list.iter().find(|s| &s.id == id) {
            out.push(s.clone());
        }
    }
    for s in list.iter().filter(|s| !ids.iter().any(|i| i == &s.id)) {
        out.push(s.clone());
    }
    write_sessions(&app, &out)
}

/// M6.6: fire a completion notification (best effort — a missing desktop
/// or denied permission surfaces as an error string the UI ignores).
#[tauri::command]
fn notify_done(app: tauri::AppHandle, title: String, body: String) -> Result<(), String> {
    use tauri_plugin_notification::NotificationExt;
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|e| e.to_string())
}

/// M6.1: effective mask spec for a listing — the session's own mask wins,
/// else the global setting. None / blank = no filtering.
fn effective_mask(app: &tauri::AppHandle, session_id: Option<&str>) -> Option<String> {
    if let Some(id) = session_id {
        if let Ok(sessions) = read_sessions(app) {
            if let Some(s) = sessions.iter().find(|s| s.id == id) {
                if let Some(m) = &s.mask {
                    if !m.trim().is_empty() {
                        return Some(m.clone());
                    }
                }
            }
        }
    }
    let cfg = read_settings(app).ok()?;
    cfg.masks.filter(|m| !m.trim().is_empty())
}

#[tauri::command]
fn get_settings(app: tauri::AppHandle) -> Result<Settings, String> {
    read_settings(&app)
}

#[tauri::command]
fn set_settings(app: tauri::AppHandle, settings: Settings) -> Result<(), String> {
    // Apply immediately (same code paths as the runtime toggles), then persist.
    set_speed_limit(settings.speed_limit_kbps)?;
    set_verify(settings.verify_default);
    write_settings(&app, &settings)
}

/// M7.1: the frontend pulls a cold-start skiff:// intent once (cleared after).
#[tauri::command]
fn take_pending_uri(state: State<Mutex<Option<SkiffIntent>>>) -> Option<SkiffIntent> {
    state.lock().ok().and_then(|mut s| s.take())
}

#[tauri::command]
fn list_sessions(app: tauri::AppHandle) -> Result<Vec<SavedSession>, String> {
    read_sessions(&app)
}

#[tauri::command]
fn delete_session(app: tauri::AppHandle, id: String) -> Result<(), String> {
    let list = read_sessions(&app)?;
    let kept: Vec<SavedSession> = list.into_iter().filter(|s| s.id != id).collect();
    write_sessions(&app, &kept)?;
    keyring_delete(&id);
    Ok(())
}

// -------------------------------------------------------------- host keys

fn known_hosts_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("known_hosts"))
}

fn read_host_key(app: &tauri::AppHandle, host: &str, port: u16) -> Option<String> {
    let p = known_hosts_path(app).ok()?;
    let text = std::fs::read_to_string(p).ok()?;
    for line in text.lines() {
        let mut it = line.split_whitespace();
        if let (Some(h), Some(pt), Some(fp)) = (it.next(), it.next(), it.next()) {
            if h == host && pt == port.to_string() {
                return Some(fp.to_string());
            }
        }
    }
    None
}

#[tauri::command]
fn trust_host_key(
    app: tauri::AppHandle,
    host: String,
    port: u16,
    fingerprint: String,
) -> Result<(), String> {
    use std::io::Write;
    let p = known_hosts_path(&app)?;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(p)
        .map_err(|e| e.to_string())?;
    writeln!(f, "{host} {port} {fingerprint}").map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- remote

#[tauri::command]
async fn connect_session(
    app: tauri::AppHandle,
    state: State<'_, Sessions>,
    id: String,
    config: ConnectConfig,
    remember: bool,
) -> Result<(), String> {
    connect_with(app, state, id, config, remember).await
}

#[tauri::command]
async fn connect_saved_session(
    app: tauri::AppHandle,
    state: State<'_, Sessions>,
    id: String,
    password: Option<String>,
) -> Result<(), String> {
    let list = read_sessions(&app)?;
    let entry = list
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("no saved session: {id}"))?;
    let cfg = ConnectConfig {
        protocol: entry.protocol,
        host: entry.host,
        port: entry.port,
        user: entry.user,
        // UI-prompted password wins (fresh typing); otherwise fall back to
        // the OS keychain copy saved with the session.
        password: password.or_else(|| keyring_get(&id)),
        key_path: entry.key_path,
        start_dir: entry.start_dir,
        local_dir: entry.local_dir,
        // Active-mode choice isn't persisted with saved sessions yet.
        active: false,
        proxy: entry.proxy,
        mask: entry.mask,
        group: entry.group,
        use_agent: entry.use_agent,
        ftp_encoding: entry.ftp_encoding,
        bucket: entry.bucket,
        region: entry.region,
        path_style: entry.path_style,
    };
    connect_with(app, state, id, cfg, false).await
}

async fn connect_with(
    app: tauri::AppHandle,
    state: State<'_, Sessions>,
    id: String,
    config: ConnectConfig,
    remember: bool,
) -> Result<(), String> {
    let default_port = match config.protocol.as_str() {
        "sftp" => 22,
        "ftp" => 21,
        "webdav" => 80,
        "smb" => 445,
        "s3" => 443,
        _ => 21,
    };
    let port = config.port.unwrap_or(default_port);
    // Extracted to a plain local: avoids credential-shaped struct-literal
    // expressions that tooling redactors corrupt non-deterministically.
    let secret = config.password.clone();

    // Remember BEFORE connecting: metadata to the config file, password to
    // the OS keychain. Keychain failures (e.g. no daemon on Linux) are
    // non-fatal — the session still saves, the password just isn't stored.
    if remember {
        let entry = SavedSession {
            id: id.clone(),
            protocol: config.protocol.clone(),
            host: config.host.clone(),
            port: config.port,
            user: config.user.clone(),
            proxy: config.proxy.clone(),
            mask: config.mask.clone().filter(|m| !m.trim().is_empty()),
            group: config.group.clone().filter(|m| !m.trim().is_empty()),
            use_agent: config.use_agent,
            ftp_encoding: config.ftp_encoding.clone().filter(|m| !m.trim().is_empty()),
            key_path: config.key_path.clone(),
            start_dir: config.start_dir.clone(),
            local_dir: config.local_dir.clone(),
            bucket: config.bucket.clone(),
            region: config.region.clone(),
            path_style: config.path_style,
        };
        let mut list = read_sessions(&app).unwrap_or_default();
        list.retain(|s| s.id != id);
        list.push(entry);
        let _ = write_sessions(&app, &list);
        if let Some(pw) = &secret {
            if !pw.is_empty() {
                let _ = keyring_set(&id, pw);
            }
        }
    }

    let proto: Arc<dyn Proto> = match config.protocol.as_str() {
        "sftp" => {
            let captured = Arc::new(Mutex::new(None));
            let expected = read_host_key(&app, &config.host, port);
            let cfg = SftpConfig {
            proxy: parse_proxy(config.proxy.as_ref())?,
                host: config.host.clone(),
                port,
                user: config.user.clone(),
                password: secret,
                key_path: config.key_path.as_deref().map(PathBuf::from),
                key_passphrase: None,
                host_key: HostKeyMode::Check {
                    expected: expected.clone(),
                    captured: captured.clone(),
                },
                use_agent: config.use_agent,
            };
            match SftpProto::connect(&cfg).await {
                Ok(p) => Arc::new(p),
                Err(e) => {
                    let got = captured.lock().unwrap().clone();
                    match (&expected, got) {
                        (Some(want), Some(got_fp)) if want != &got_fp => {
                            return Err(format!("HOSTKEY_MISMATCH expected {want} got {got_fp}"));
                        }
                        (None, Some(fp)) => {
                            return Err(format!("HOSTKEY_UNKNOWN {fp}"));
                        }
                        _ => return Err(e.to_string()),
                    }
                }
            }
        }
        "ftp" => {
            let cfg = FtpConfig {
                host: config.host.clone(),
                port,
                user: config.user.clone(),
                password: secret.unwrap_or_default(),
                active: config.active,
                encoding: config.ftp_encoding.clone(),
            };
            Arc::new(FtpProto::connect(&cfg).await.map_err(|e| e.to_string())?)
        }
        "webdav" => {
            // The host field may be a full URL (http(s)://host[:port]/base);
            // otherwise build one from host + port. A start directory is
            // appended to the base URL when given.
            let base = if config.host.starts_with("http://") || config.host.starts_with("https://")
            {
                config.host.clone()
            } else {
                format!("http://{}:{}", config.host, port)
            };
            let url = match config.start_dir.as_deref().map(str::trim) {
                Some(sd) if !sd.is_empty() => {
                    format!("{}/{}", base.trim_end_matches('/'), sd.trim_start_matches('/'))
                }
                _ => base,
            };
            let cfg = WebdavConfig {
            proxy: parse_proxy(config.proxy.as_ref())?,
                url,
                user: config.user.clone(),
                password: secret.unwrap_or_default(),
            };
            Arc::new(WebdavProto::new(&cfg).map_err(|e| e.to_string())?)
        }
        "smb" => {
            // SMB maps onto the existing fields: host = server, the
            // start-directory field carries the SHARE name (session root =
            // share root; subdirectories are navigated from there). Domain
            // stays empty (local account / workgroup) until the M3 settings
            // window grows a domain field.
            let share = config
                .start_dir
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    "SMB needs a share name — put it in the start-directory field (e.g. Documents)"
                        .to_string()
                })?;
            let cfg = SmbConfig {
                host: config.host.clone(),
                port,
                share: share.to_string(),
                username: config.user.clone(),
                password: secret.unwrap_or_default(),
                domain: String::new(),
            };
            Arc::new(SmbProto::connect(&cfg).await.map_err(|e| e.to_string())?)
        }
        "s3" => {
            // S3 maps onto the existing fields: user = access key ID,
            // password = secret access key. The host field carries the
            // endpoint — a full http(s):// URL wins; otherwise the bare
            // host becomes https://host[:port]. Bucket is a dedicated
            // field (path-style toggle + region alongside it).
            let bucket = config
                .bucket
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    "S3 needs a bucket — set it in the connection dialog".to_string()
                })?;
            let endpoint =
                if config.host.starts_with("http://") || config.host.starts_with("https://") {
                    config.host.clone()
                } else {
                    format!("https://{}:{}", config.host, port)
                };
            let cfg = S3Config {
                endpoint,
                bucket: bucket.to_string(),
                region: config.region.clone().unwrap_or_default(),
                access_key: config.user.clone(),
                secret_key: secret.unwrap_or_default(),
                session_token: None,
                path_style: config.path_style.unwrap_or(false),
                root_prefix: None,
                proxy: parse_proxy(config.proxy.as_ref())?,
            };
            Arc::new(S3Proto::new(&cfg).map_err(|e| e.to_string())?)
        }
        other => return Err(format!("unsupported protocol: {other}")),
    };

    state
        .0
        .lock()
        .unwrap()
        .insert(id, SessionRec { proto, config });
    Ok(())
}

#[tauri::command]
async fn disconnect_session(state: State<'_, Sessions>, id: String) -> Result<(), String> {
    state.0.lock().unwrap().remove(&id);
    Ok(())
}

/// M3-6: how many times a transfer is re-attempted after connection loss.
const MAX_AUTO_RETRY: u32 = 6;

/// M3-6: classify a transfer error as "connection lost" (vs a file-level
/// error) so the runner can hold + auto-reconnect instead of failing hard.
/// Keyword-based on the mapped error string: ProtoError has no Connection
/// variant and adapter error text is the only signal here. Misclassification
/// is cheap — the retry loop is capped.
fn conn_loss(msg: &str) -> bool {
    let m = msg.to_lowercase();
    [
        "connection reset",
        "connection refused",
        "connection aborted",
        "connection closed",
        "connection timed out",
        "broken pipe",
        "host unreachable",
        "network is down",
        "network unreachable",
        "not connected",
        "timed out",
        "eof during transfer",
        "ssh handshake",
        "handshake failed",
        "transport endpoint",
    ]
    .iter()
    .any(|k| m.contains(k))
}

/// M3-6: re-dial a session from its stored connect config (connect_with
/// replaces the map entry, so a successful re-dial swaps the live handle).
async fn reconnect_session(
    app: tauri::AppHandle,
    state: State<'_, Sessions>,
    id: String,
) -> Result<(), String> {
    let cfg = state
        .0
        .lock()
        .unwrap()
        .get(&id)
        .map(|r| r.config.clone())
        .ok_or_else(|| format!("no stored config for session: {id}"))?;
    connect_with(app, state, id, cfg, false).await
}

#[tauri::command]
async fn list_remote(
    app: tauri::AppHandle,
    state: State<'_, Sessions>,
    id: String,
    path: String,
) -> Result<Vec<EntryDto>, String> {
    let proto = proto_of(&state, &id).await?;
    let entries = proto
        .list(Path::new(&path))
        .await
        .map_err(|e| e.to_string())?;
    // M6.1: per-session mask wins, else the global setting.
    let mask_set = effective_mask(&app, Some(&id)).as_deref().map(skiff_core::mask::MaskSet::parse);
    Ok(sort_entries(entries)
        .iter()
        .map(to_dto)
        .filter(|e| mask_set.as_ref().map_or(true, |m| m.matches(&e.name)))
        .collect())
}

#[tauri::command]
async fn mkdir_remote(state: State<'_, Sessions>, id: String, path: String) -> Result<(), String> {
    let proto = proto_of(&state, &id).await?;
    proto
        .mkdir(Path::new(&path))
        .await
        .map_err(|e| e.to_string())
}

/// Create every missing ancestor directory on the remote (best-effort).
async fn ensure_remote_dirs(proto: &Arc<dyn Proto>, path: &Path) {
    let mut cur = PathBuf::new();
    if let Some(parent) = path.parent() {
        for comp in parent.components() {
            cur.push(comp.as_os_str());
            let _ = proto.mkdir(&cur).await; // ignore already-exists
        }
    }
}

#[tauri::command]
async fn remove_remote(
    state: State<'_, Sessions>,
    id: String,
    path: String,
    recursive: Option<bool>,
) -> Result<(), String> {
    let proto = proto_of(&state, &id).await?;
    let p = Path::new(&path);
    if !recursive.unwrap_or(false) {
        return proto.remove(p).await.map_err(|e| e.to_string());
    }
    // Recursive: collect the tree, delete files, then directories deepest-first.
    let mut files: Vec<PathBuf> = Vec::new();
    let mut dirs: Vec<PathBuf> = vec![p.to_path_buf()];
    let mut queue = vec![p.to_path_buf()];
    while let Some(d) = queue.pop() {
        if let Ok(entries) = proto.list(&d).await {
            for e in entries {
                if e.is_dir {
                    dirs.push(e.path.clone());
                    queue.push(e.path.clone());
                } else {
                    files.push(e.path.clone());
                }
            }
        }
    }
    let mut failures = 0;
    for f in &files {
        if proto.remove(f).await.is_err() {
            failures += 1;
        }
    }
    for d in dirs.iter().rev() {
        if proto.remove(d).await.is_err() {
            failures += 1;
        }
    }
    if failures > 0 {
        return Err(format!("{failures} item(s) could not be removed"));
    }
    Ok(())
}

#[tauri::command]
async fn rename_remote(
    state: State<'_, Sessions>,
    id: String,
    from: String,
    to: String,
) -> Result<(), String> {
    let proto = proto_of(&state, &id).await?;
    proto
        .rename(Path::new(&from), Path::new(&to))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn walk_remote(
    app: tauri::AppHandle,
    state: State<'_, Sessions>,
    id: String,
    root: String,
    max_items: Option<u32>,
) -> Result<Vec<WalkItem>, String> {
    let proto = proto_of(&state, &id).await?;
    let mask_set = effective_mask(&app, Some(&id)).as_deref().map(skiff_core::mask::MaskSet::parse);
    let limit = max_items.unwrap_or(5000) as usize;
    let mut out = Vec::new();
    let mut queue: Vec<(PathBuf, u32)> = vec![(Path::new(&root).to_path_buf(), 0)];
    while let Some((dir, depth)) = queue.pop() {
        if depth > 32 || out.len() >= limit {
            break;
        }
        let entries = match proto.list(&dir).await {
            Ok(e) => e,
            Err(_) => continue,
        };
        for e in entries {
            if e.is_symlink {
                continue; // loop safety + unreliable stats over some protocols
            }
            // M6.1: masked entries (and whole subtrees) are skipped.
            if !mask_set.as_ref().map_or(true, |m| m.matches(&e.name)) {
                continue;
            }
            out.push(WalkItem {
                path: e.path.to_string_lossy().into_owned(),
                name: e.name.clone(),
                is_dir: e.is_dir,
                size: e.size,
            });
            if e.is_dir {
                queue.push((e.path.clone(), depth + 1));
            }
        }
    }
    Ok(out)
}

// ------------------------------------------------------------- remote find

/// In-flight find tasks: find_id -> cancel flag. `find_cancel` sets the
/// flag; the walk checks it after every directory listing (mirrors the
/// transfer cancel registry).
#[derive(Default)]
struct Finds(Mutex<HashMap<String, Arc<AtomicBool>>>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FindItem {
    path: String,
    name: String,
    is_dir: bool,
    size: u64,
    modified_ms: i64,
}

#[tauri::command]
async fn remote_symlink(
    state: State<'_, Sessions>,
    id: String,
    target: String,
    linkpath: String,
) -> Result<(), String> {
    let proto = proto_of(&state, &id).await?;
    proto
        .symlink(Path::new(&target), Path::new(&linkpath))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn remote_readlink(
    state: State<'_, Sessions>,
    id: String,
    path: String,
) -> Result<String, String> {
    let proto = proto_of(&state, &id).await?;
    proto
        .readlink(Path::new(&path))
        .await
        .map(|p| p.to_string_lossy().into_owned())
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn remote_chmod(
    state: State<'_, Sessions>,
    id: String,
    path: String,
    mode: u32,
) -> Result<(), String> {
    let proto = proto_of(&state, &id).await?;
    proto
        .set_mode(Path::new(&path), mode)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn remote_chown(
    state: State<'_, Sessions>,
    id: String,
    path: String,
    uid: Option<u32>,
    gid: Option<u32>,
) -> Result<(), String> {
    let proto = proto_of(&state, &id).await?;
    proto
        .set_owner(Path::new(&path), uid, gid)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn remote_find(
    app: tauri::AppHandle,
    state: State<'_, Sessions>,
    finds: State<'_, Finds>,
    find_id: String,
    id: String,
    root: String,
    pattern: String,
    mode: Option<String>,
    max_results: Option<u32>,
) -> Result<(Vec<FindItem>, bool, u32), String> {
    // (matches, truncated, directories_scanned)
    let proto = proto_of(&state, &id).await?;
    let limit = max_results.unwrap_or(2000) as usize;
    let match_all = pattern.trim().is_empty();
    // M5.5: regex mode tests the pattern against name AND path (FileZilla
    // parity); glob mode keeps the classic name-only case-insensitive match.
    let rx = if mode.as_deref() == Some("regex") && !pattern.trim().is_empty() {
        Some(regex::Regex::new(&pattern).map_err(|e| format!("invalid regex: {e}"))?)
    } else {
        None
    };
    // M6.1: session mask also applies on top of the search pattern.
    let mask_set = effective_mask(&app, Some(&id)).as_deref().map(skiff_core::mask::MaskSet::parse);
    let cancel = Arc::new(AtomicBool::new(false));
    finds.0.lock().unwrap().insert(find_id.clone(), cancel.clone());

    let mut out: Vec<FindItem> = Vec::new();
    let mut queue: Vec<(PathBuf, u32)> = vec![(Path::new(&root).to_path_buf(), 0)];
    let mut scanned = 0u32;
    let mut truncated = false;
    while let Some((dir, depth)) = queue.pop() {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            break; // cancelled: return what we have
        }
        if depth > 32 {
            continue;
        }
        let entries = match proto.list(&dir).await {
            Ok(e) => e,
            Err(_) => continue, // unreadable dir: skip, keep walking
        };
        scanned += 1;
        if scanned % 25 == 1 {
            let _ = app.emit(
                "find-progress",
                serde_json::json!({ "findId": find_id, "scanned": scanned, "matched": out.len() }),
            );
        }
        for e in entries {
            if e.is_symlink {
                continue;
            }
            let hit = match &rx {
                Some(r) => r.is_match(&e.name) || r.is_match(&e.path.to_string_lossy()),
                None => skiff_core::mask::glob_match(&pattern, &e.name),
            };
            if (match_all || hit) && mask_set.as_ref().map_or(true, |m| m.matches(&e.name)) {
                let modified_ms = e
                    .modified
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                out.push(FindItem {
                    path: e.path.to_string_lossy().into_owned(),
                    name: e.name.clone(),
                    is_dir: e.is_dir,
                    size: e.size,
                    modified_ms,
                });
                if out.len() >= limit {
                    truncated = true;
                    break;
                }
            }
            if e.is_dir {
                queue.push((e.path.clone(), depth + 1));
            }
        }
        if truncated {
            break;
        }
    }
    finds.0.lock().unwrap().remove(&find_id);
    Ok((out, truncated, scanned))
}

#[tauri::command]
fn find_cancel(finds: State<'_, Finds>, find_id: String) -> Result<(), String> {
    if let Some(flag) = finds.0.lock().unwrap().get(&find_id) {
        flag.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    Ok(())
}

#[tauri::command]
async fn stat_remote(
    state: State<'_, Sessions>,
    id: String,
    path: String,
) -> Result<Option<EntryDto>, String> {
    let proto = proto_of(&state, &id).await?;
    match proto.stat(Path::new(&path)).await {
        Ok(e) => Ok(Some(to_dto(&e))),
        Err(ProtoError::NotFound(_)) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

// -------------------------------------------------------------- transfers

#[tauri::command]
fn cancel_transfer(transfers: State<'_, Transfers>, transfer_id: String) -> Result<(), String> {
    if let Some(flag) = transfers.0.lock().unwrap().get(&transfer_id) {
        flag.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    Ok(())
}

async fn download_inner(
    app: &tauri::AppHandle,
    state: &Sessions,
    id: &str,
    remote: &str,
    local: &str,
    resume: bool,
    flag: &Arc<AtomicBool>,
) -> Result<u64, String> {
    let proto = proto_of(state, id).await?;
    if let Some(parent) = Path::new(local).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let total = proto
        .stat(Path::new(remote))
        .await
        .map(|e| e.size)
        .unwrap_or(0);
    // Full source path as the event label: folder transfers carry duplicate
    // file names, so the UI matches on the path, not the basename.
    let transferred = Arc::new(AtomicU64::new(0));
    let acc = transferred.clone();
    let emitter = app.clone();
    let label = remote.to_string();
    // Owned clone so the progress closure is 'static (boxed trait object).
    let cancel = flag.clone();
    let result = proto
        .download_progress(
            Path::new(remote),
            Path::new(local),
            &TransferOpts {
                resume,
                verify: false,
                limit: None,
                global: GLOBAL_LIMIT.lock().ok().and_then(|g| g.clone()),
            },
            Box::new(move |n: u64| {
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    return false;
                }
                let bytes = acc.fetch_add(n, std::sync::atomic::Ordering::Relaxed) + n;
                // Throttle: emit at most once per 256 KiB crossed.
                if bytes % (256 * 1024) < n || bytes == total {
                    let _ = emitter.emit(
                        "transfer-progress",
                        serde_json::json!({ "name": label, "dir": "down", "bytes": bytes, "total": total }),
                    );
                }
                true
            }),
        )
        .await
        .map_err(map_transfer_err)?;
    // M3-2: opt-in SHA-256 verification — re-fetch the remote and compare.
    if VERIFY_NEXT.load(std::sync::atomic::Ordering::Relaxed) {
        verify_transfer(state, id, remote, local, flag).await?;
    }
    Ok(result)
}

/// Stream a local file through SHA-256 in 1 MiB chunks; returns (size, hex).
async fn sha256_file(path: &Path) -> Result<(u64, String), String> {
    use sha2::{Digest, Sha256};
    use tokio::io::AsyncReadExt;
    let mut file = tokio::fs::File::open(path).await.map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    let mut size = 0u64;
    loop {
        let n = file.read(&mut buf).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    Ok((size, format!("{:x}", hasher.finalize())))
}

/// Opt-in verification (M3-2): re-fetch the remote side into a temp file
/// and compare size + SHA-256 of both sides. Protocol-agnostic — every
/// adapter works without per-protocol ranged reads. Honours the cancel
/// flag (abort mid-verify = BrokenPipe through the download path).
async fn verify_transfer(
    state: &Sessions,
    id: &str,
    remote: &str,
    local: &str,
    flag: &Arc<AtomicBool>,
) -> Result<(), String> {
    let proto = proto_of(state, id).await?;
    let tmp = std::env::temp_dir().join(format!(
        "skiff-verify-{}-{}.bin",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let cancel = flag.clone();
    let outcome = async {
        proto
            .download_progress(
                Path::new(remote),
                tmp.as_path(),
                &TransferOpts {
                    resume: false,
                    verify: false,
                    limit: None,
                    global: GLOBAL_LIMIT.lock().ok().and_then(|g| g.clone()),
                },
                Box::new(move |_n: u64| !cancel.load(std::sync::atomic::Ordering::Relaxed)),
            )
            .await
            .map_err(map_transfer_err)?;
        let (lsize, lhash) = sha256_file(Path::new(local)).await?;
        let (rsize, rhash) = sha256_file(&tmp).await?;
        if lsize != rsize || lhash != rhash {
            return Err(format!(
                "checksum mismatch: local {lsize} B {lhash} vs remote {rsize} B {rhash}"
            ));
        }
        Ok(())
    }
    .await;
    let _ = tokio::fs::remove_file(&tmp).await;
    outcome
}

#[tauri::command]
async fn download(
    app: tauri::AppHandle,
    state: State<'_, Sessions>,
    transfers: State<'_, Transfers>,
    id: String,
    remote: String,
    local: String,
    transfer_id: String,
    resume: Option<bool>,
) -> Result<u64, String> {
    let flag = Arc::new(AtomicBool::new(false));
    transfers
        .0
        .lock()
        .unwrap()
        .insert(transfer_id.clone(), flag.clone());
    let mut attempts = 0u32;
    let mut result = download_inner(
        &app,
        &state,
        &id,
        &remote,
        &local,
        resume.unwrap_or(true),
        &flag,
    )
    .await;
    // M3-6: on connection loss, hold + auto-reconnect (capped) instead of
    // failing hard. Downloads resume from the partial file; uploads restart
    // (adapters have no append). Cancel-aware pause between attempts.
    while let Err(ref e) = result {
        if attempts >= MAX_AUTO_RETRY || flag.load(std::sync::atomic::Ordering::Relaxed) || !conn_loss(e) {
            break;
        }
        attempts += 1;
        let _ = app.emit(
            "transfer-retry",
            serde_json::json!({ "transferId": transfer_id, "name": remote.as_str(), "attempt": attempts }),
        );
        // Best-effort re-dial; if it fails the loop retries (capped).
        let _ = reconnect_session(app.clone(), state.clone(), id.clone()).await;
        for _ in 0..8 {
            if flag.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        result = download_inner(
        &app,
        &state,
        &id,
        &remote,
        &local,
        resume.unwrap_or(true),
        &flag,
    )
            .await;
    }
    transfers.0.lock().unwrap().remove(&transfer_id);
    result
}

async fn upload_inner(
    app: &tauri::AppHandle,
    state: &Sessions,
    id: &str,
    local: &str,
    remote: &str,
    resume: bool,
    flag: &Arc<AtomicBool>,
) -> Result<u64, String> {
    let proto = proto_of(state, id).await?;
    ensure_remote_dirs(&proto, Path::new(remote)).await;
    let total = std::fs::metadata(local).map(|m| m.len()).unwrap_or(0);
    let transferred = Arc::new(AtomicU64::new(0));
    let acc = transferred.clone();
    let emitter = app.clone();
    let label = local.to_string();
    // Owned clone so the progress closure is 'static (boxed trait object).
    let cancel = flag.clone();
    let result = proto
        .upload_progress(
            Path::new(local),
            Path::new(remote),
            &TransferOpts {
                resume,
                verify: false,
                limit: None,
                global: GLOBAL_LIMIT.lock().ok().and_then(|g| g.clone()),
            },
            Box::new(move |n: u64| {
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    return false;
                }
                let bytes = acc.fetch_add(n, std::sync::atomic::Ordering::Relaxed) + n;
                if bytes % (256 * 1024) < n || bytes == total {
                    let _ = emitter.emit(
                        "transfer-progress",
                        serde_json::json!({ "name": label, "dir": "up", "bytes": bytes, "total": total }),
                    );
                }
                true
            }),
        )
        .await
        .map_err(map_transfer_err)?;
    // M3-2: opt-in SHA-256 verification of the uploaded destination.
    if VERIFY_NEXT.load(std::sync::atomic::Ordering::Relaxed) {
        verify_transfer(state, id, remote, local, flag).await?;
    }
    Ok(result)
}

#[tauri::command]
async fn upload(
    app: tauri::AppHandle,
    state: State<'_, Sessions>,
    transfers: State<'_, Transfers>,
    id: String,
    local: String,
    remote: String,
    transfer_id: String,
    resume: Option<bool>,
) -> Result<u64, String> {
    let flag = Arc::new(AtomicBool::new(false));
    transfers
        .0
        .lock()
        .unwrap()
        .insert(transfer_id.clone(), flag.clone());
    let mut attempts = 0u32;
    let mut result = upload_inner(
        &app,
        &state,
        &id,
        &local,
        &remote,
        resume.unwrap_or(true),
        &flag,
    )
    .await;
    // M3-6: on connection loss, hold + auto-reconnect (capped) instead of
    // failing hard. Downloads resume from the partial file; uploads restart
    // (adapters have no append). Cancel-aware pause between attempts.
    while let Err(ref e) = result {
        if attempts >= MAX_AUTO_RETRY || flag.load(std::sync::atomic::Ordering::Relaxed) || !conn_loss(e) {
            break;
        }
        attempts += 1;
        let _ = app.emit(
            "transfer-retry",
            serde_json::json!({ "transferId": transfer_id, "name": remote.as_str(), "attempt": attempts }),
        );
        // Best-effort re-dial; if it fails the loop retries (capped).
        let _ = reconnect_session(app.clone(), state.clone(), id.clone()).await;
        for _ in 0..8 {
            if flag.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        result = upload_inner(
        &app,
        &state,
        &id,
        &local,
        &remote,
        resume.unwrap_or(true),
        &flag,
    )
            .await;
    }
    transfers.0.lock().unwrap().remove(&transfer_id);
    result
}


#[cfg(test)]
mod glob_tests {
    use super::glob_match;

    #[test]
    fn exact_and_case() {
        assert!(glob_match("readme.md", "README.MD"));
        assert!(glob_match("readme", "readme.md") == false);
    }

    #[test]
    fn question_mark() {
        assert!(glob_match("a?.txt", "ab.txt"));
        assert!(!glob_match("a?.txt", "abc.txt"));
        assert!(!glob_match("a?.txt", "a.txt"));
    }

    #[test]
    fn stars() {
        assert!(glob_match("*.log", "server.log"));
        assert!(glob_match("*.log", "a.b.log"));
        assert!(!glob_match("*.log", "server.txt"));
        assert!(glob_match("backup*", "backup-2026.tar.gz"));
        assert!(glob_match("*2026*", "backup-2026.tar.gz"));
        assert!(glob_match("*", "anything"));
        assert!(glob_match("a*b*c", "axxbyyc"));
        assert!(!glob_match("a*b*c", "axxcyyb"));
    }
}

#[cfg(test)]
mod verify_tests {
    use super::*;

    #[test]
    fn sha256_file_matches_known_digest() {
        let path = std::env::temp_dir().join("skiff-verify-selftest.bin");
        let content = b"skiff-verify-selftest-payload";
        std::fs::write(&path, content).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (size, hash) = rt.block_on(sha256_file(&path)).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(size, content.len() as u64);
        // sha256 of the payload, precomputed offline:
        assert_eq!(hash, "9c1e96d5dff6e49cd1a2ceab0daa8f7e5ec30d377d24c24a3ca76278e80f18e9");
    }
}

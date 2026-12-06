// Skiff backend: session registry + Tauri commands bridging the UI to
// skiff-core. All protocol work goes through the Proto trait — the UI never
// touches a protocol crate directly.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(Sessions::default())
        .invoke_handler(tauri::generate_handler![
            home_dir,
            list_local,
            mkdir_local,
            remove_local,
            rename_local,
            connect_session,
            disconnect_session,
            list_remote,
            mkdir_remote,
            remove_remote,
            rename_remote,
            download,
            upload,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Skiff");
}

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::{Emitter, State};

use skiff_core::adapters::ftp::{FtpConfig, FtpProto};
use skiff_core::adapters::sftp::{SftpConfig, SftpProto};
use skiff_core::proto::{Entry, Proto, TransferOpts};

// ---------------------------------------------------------------- sessions

#[derive(Default)]
struct Sessions(Mutex<HashMap<String, Arc<dyn Proto>>>);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConnectConfig {
    protocol: String, // "sftp" | "ftp"
    host: String,
    port: Option<u16>,
    user: String,
    password: Option<String>,
    key_path: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EntryDto {
    name: String,
    path: String,
    is_dir: bool,
    size: u64,
    modified_ms: i64,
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

async fn proto_of(state: &Sessions, id: &str) -> Result<Arc<dyn Proto>, String> {
    state
        .0
        .lock()
        .unwrap()
        .get(id)
        .cloned()
        .ok_or_else(|| format!("no such session: {id}"))
}

// ---------------------------------------------------------------- local FS

#[tauri::command]
fn home_dir() -> String {
    std::env::var("HOME").unwrap_or_else(|_| "/".into())
}

#[tauri::command]
fn list_local(path: String) -> Result<Vec<EntryDto>, String> {
    let p = PathBuf::from(&path);
    let rd = std::fs::read_dir(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let Ok(md) = entry.metadata() else { continue };
        let modified_ms = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        out.push(EntryDto {
            name: entry.file_name().to_string_lossy().into_owned(),
            path: entry.path().to_string_lossy().into_owned(),
            is_dir: md.is_dir(),
            size: md.len(),
            modified_ms,
        });
    }
    out.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(out)
}

#[tauri::command]
fn mkdir_local(path: String) -> Result<(), String> {
    std::fs::create_dir_all(&path).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_local(path: String) -> Result<(), String> {
    let p = Path::new(&path);
    let md = std::fs::symlink_metadata(p).map_err(|e| e.to_string())?;
    if md.is_dir() {
        std::fs::remove_dir(p).map_err(|e| e.to_string())
    } else {
        std::fs::remove_file(p).map_err(|e| e.to_string())
    }
}

#[tauri::command]
fn rename_local(from: String, to: String) -> Result<(), String> {
    std::fs::rename(&from, &to).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- remote

#[tauri::command]
async fn connect_session(
    state: State<'_, Sessions>,
    id: String,
    config: ConnectConfig,
) -> Result<(), String> {
    let default_port = if config.protocol == "sftp" { 22 } else { 21 };
    let port = config.port.unwrap_or(default_port);
    // Extracted to a plain local: avoids credential-shaped struct-literal
    // expressions that tooling redactors corrupt non-deterministically.
    let secret = config.password.clone();

    let proto: Arc<dyn Proto> = match config.protocol.as_str() {
        "sftp" => {
            let cfg = SftpConfig {
                host: config.host.clone(),
                port,
                user: config.user.clone(),
                password: secret,
                key_path: config.key_path.as_deref().map(PathBuf::from),
                key_passphrase: None,
                // RC: trust-on-first-use. known_hosts store lands after RC.
                accept_any_host_key: true,
            };
            Arc::new(SftpProto::connect(&cfg).await.map_err(|e| e.to_string())?)
        }
        "ftp" => {
            let cfg = FtpConfig {
                host: config.host.clone(),
                port,
                user: config.user.clone(),
                password: secret.unwrap_or_default(),
            };
            Arc::new(FtpProto::connect(&cfg).await.map_err(|e| e.to_string())?)
        }
        other => return Err(format!("unsupported protocol: {other}")),
    };

    state.0.lock().unwrap().insert(id, proto);
    Ok(())
}

#[tauri::command]
async fn disconnect_session(state: State<'_, Sessions>, id: String) -> Result<(), String> {
    state.0.lock().unwrap().remove(&id);
    Ok(())
}

#[tauri::command]
async fn list_remote(
    state: State<'_, Sessions>,
    id: String,
    path: String,
) -> Result<Vec<EntryDto>, String> {
    let proto = proto_of(&state, &id).await?;
    let entries = proto
        .list(Path::new(&path))
        .await
        .map_err(|e| e.to_string())?;
    Ok(sort_entries(entries).iter().map(to_dto).collect())
}

#[tauri::command]
async fn mkdir_remote(state: State<'_, Sessions>, id: String, path: String) -> Result<(), String> {
    let proto = proto_of(&state, &id).await?;
    proto
        .mkdir(Path::new(&path))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn remove_remote(state: State<'_, Sessions>, id: String, path: String) -> Result<(), String> {
    let proto = proto_of(&state, &id).await?;
    proto
        .remove(Path::new(&path))
        .await
        .map_err(|e| e.to_string())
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
async fn download(
    app: tauri::AppHandle,
    state: State<'_, Sessions>,
    id: String,
    remote: String,
    local: String,
) -> Result<u64, String> {
    let proto = proto_of(&state, &id).await?;
    let total = proto
        .stat(Path::new(&remote))
        .await
        .map(|e| e.size)
        .unwrap_or(0);
    let name = Path::new(&remote)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| remote.clone());
    let transferred = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let acc = transferred.clone();
    let emitter = app.clone();
    let label = name.clone();
    proto
        .download_progress(
            Path::new(&remote),
            Path::new(&local),
            &TransferOpts::default(),
            &mut move |n: u64| {
                let bytes = acc.fetch_add(n, std::sync::atomic::Ordering::Relaxed) + n;
                // Throttle: emit at most once per 256 KiB crossed.
                if bytes % (256 * 1024) < n || bytes == total {
                    let _ = emitter.emit(
                        "transfer-progress",
                        serde_json::json!({ "name": label, "dir": "down", "bytes": bytes, "total": total }),
                    );
                }
            },
        )
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn upload(
    app: tauri::AppHandle,
    state: State<'_, Sessions>,
    id: String,
    local: String,
    remote: String,
) -> Result<u64, String> {
    let proto = proto_of(&state, &id).await?;
    let total = std::fs::metadata(&local).map(|m| m.len()).unwrap_or(0);
    let name = Path::new(&local)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| local.clone());
    let transferred = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let acc = transferred.clone();
    let emitter = app.clone();
    let label = name.clone();
    proto
        .upload_progress(
            Path::new(&local),
            Path::new(&remote),
            &TransferOpts::default(),
            &mut move |n: u64| {
                let bytes = acc.fetch_add(n, std::sync::atomic::Ordering::Relaxed) + n;
                if bytes % (256 * 1024) < n || bytes == total {
                    let _ = emitter.emit(
                        "transfer-progress",
                        serde_json::json!({ "name": label, "dir": "up", "bytes": bytes, "total": total }),
                    );
                }
            },
        )
        .await
        .map_err(|e| e.to_string())
}

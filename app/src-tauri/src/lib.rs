#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![ping])
        .run(tauri::generate_context!())
        .expect("error while running Skiff");
}

/// Placeholder command — proves the UI↔core bridge wiring. Replaced by real
/// session/transfer commands in M1 (all protocol work goes through skiff-core).
#[tauri::command]
fn ping() -> String {
    "skiff".to_string()
}

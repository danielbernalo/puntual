pub mod adapters;
pub mod application;
pub mod desktop;
pub mod domain;
pub mod login;
pub mod ports;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .setup(desktop::setup)
        .invoke_handler(tauri::generate_handler![
            login::open_woffu_login,
            login::session_status,
            login::logout
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

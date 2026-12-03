pub mod adapters;
pub mod application;
pub mod desktop;
pub mod domain;
pub mod login;
pub mod ports;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Must be registered first, so a second launch exits before anything
        // else starts and only focuses the running instance.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            desktop::show_main_window(app);
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .setup(desktop::setup)
        .on_window_event(desktop::on_window_event)
        .invoke_handler(tauri::generate_handler![
            login::open_woffu_login,
            login::session_status,
            login::logout,
            login::open_woffu,
            desktop::commands::status_snapshot,
            desktop::commands::pending_decisions,
            desktop::commands::resolve_decision,
            desktop::commands::sign_now,
            desktop::commands::set_paused_today,
            desktop::commands::get_settings,
            desktop::commands::update_settings,
            desktop::calendar::calendar_month,
            desktop::calendar::day_detail
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

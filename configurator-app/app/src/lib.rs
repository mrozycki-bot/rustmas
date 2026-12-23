//! The native core of the configurator app: the HTTP client, the capture driver and what the web
//! view cannot do. The UI (`../ui`) is a Yew app in the web view and talks to this through the
//! commands in [`commands`].

mod commands;
mod jpeg;
mod rig;
mod settings;
mod state;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_rustmas_device::init())
        .setup(|app| {
            let directory = app.path().app_data_dir()?;
            app.manage(state::AppState::new(directory.join("settings.json")));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::system_language,
            commands::settings_get,
            commands::settings_set,
            commands::local_network_permission,
            commands::sessions_list,
            commands::session_status,
            commands::session_delete,
            commands::session_release,
            commands::session_result,
            commands::session_apply,
            commands::view_detections,
            commands::view_reference_raw,
            commands::view_light_picture,
            commands::view_reject,
            commands::view_restore,
            commands::view_trunk,
            commands::capture_start,
            commands::capture_reply,
            commands::capture_picture,
            commands::capture_cancel,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the configurator app");
}

pub mod commands;
pub mod http;
pub mod song;
pub mod sources;
pub mod updater;
pub mod util;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            commands::list_sources,
            commands::search,
            commands::download,
            commands::default_dir,
            commands::pick_dir,
            commands::reveal,
            updater::app_version,
            updater::check_update,
            updater::download_update,
            updater::install_update,
            updater::list_releases,
            updater::open_url
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

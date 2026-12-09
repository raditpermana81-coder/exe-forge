pub mod commands;
pub mod db;
pub mod installer;
pub mod launcher;
pub mod metadata;
pub mod paths;
pub mod runner;
pub mod scanner;

use tauri::Manager;

use crate::db::Database;
use crate::launcher::ProcessTracker;
use crate::paths::AppPaths;

pub struct AppState {
    pub db: Database,
    pub paths: AppPaths,
    pub tracker: ProcessTracker,
}

pub fn run_headless_launch(game_id: &str) -> i32 {
    match launcher::launch_game_headless(game_id) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("ExeForge headless launch error: {}", err);
            1
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let paths = AppPaths::resolve();
    if let Err(err) = paths.ensure_dirs() {
        eprintln!("Gagal menyiapkan direktori ExeForge: {}", err);
    }

    let db = Database::open(&paths.db_path).expect("Gagal menginisialisasi database SQLite ExeForge");
    let _ = runner::discover_local_runners(&db, &paths);

    let asset_dir = paths.base_dir.clone();
    let app_state = AppState {
        db,
        paths,
        tracker: ProcessTracker::default(),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(app_state)
        .setup(move |app| {
            let scope = app.asset_protocol_scope();
            let _ = scope.allow_directory(&asset_dir, true);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_games,
            commands::get_game,
            commands::update_game_settings,
            commands::delete_game,
            commands::launch_game,
            commands::stop_game,
            commands::get_running_games,
            commands::start_exe_installer,
            commands::inspect_portable_exe,
            commands::finalize_game_install,
            commands::run_game_winetricks,
            commands::refresh_game_metadata,
            commands::toggle_desktop_shortcut,
            commands::get_system_capabilities,
            commands::get_bootstrap_status,
            commands::bootstrap_runners,
            commands::list_installed_runners,
            commands::fetch_remote_releases,
            commands::install_remote_release,
            commands::set_default_runner,
            commands::delete_runner,
            commands::get_app_settings,
            commands::save_app_settings,
            commands::read_game_log,
            commands::open_prefix_folder,
            commands::cancel_install_cleanup,
            commands::set_custom_game_cover,
            commands::run_prefix_tool,
            commands::preview_launch_plan,
            commands::apply_recommended_boost,
            commands::clear_shader_cache,
            commands::scan_game_dependencies,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ExeForge Tauri application");
}

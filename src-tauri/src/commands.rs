use std::fs;
use std::path::Path;

use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use crate::db::{AppSettings, Game, GameSettingsUpdate, Runner};
use crate::installer::pe_analyzer::extract_best_icon_png;
use crate::installer::{
    finalize_install, inspect_portable_exe as do_inspect_portable, run_exe_installer,
    run_winetricks_blocking, FinalizeInstallRequest, InstallerInspection,
};
use crate::launcher::{
    apply_recommended_boost as do_apply_recommended_boost,
    clear_game_shader_cache as do_clear_shader_cache, detect_system_capabilities,
    launch_game_async, preview_game_launch, stop_game_process, LaunchPlanPreview,
    SystemCapabilities,
};
use crate::scanner::{self, PreLaunchScanReport};
use crate::metadata::{self, desktop_entry};
use crate::runner::{
    self, bootstrap_missing_runners, check_bootstrap_status, download_and_install_release,
    fetch_available_releases, RemoteRelease, RunnerBootstrapStatus,
};
use crate::AppState;

#[tauri::command]
pub fn list_games(state: State<'_, AppState>) -> Result<Vec<Game>, String> {
    state.db.list_games()
}

#[tauri::command]
pub fn get_game(state: State<'_, AppState>, id: String) -> Result<Option<Game>, String> {
    state.db.get_game(&id)
}

#[tauri::command]
pub fn update_game_settings(
    state: State<'_, AppState>,
    update: GameSettingsUpdate,
) -> Result<Game, String> {
    let updated = state.db.update_game_settings(&update)?;
    if let Some(ref existing_desktop) = updated.desktop_entry_path {
        if !existing_desktop.is_empty() {
            if let Ok(new_path) = desktop_entry::create_desktop_entry(&updated, &state.paths) {
                let path_str = new_path.to_string_lossy().to_string();
                let _ = state.db.update_desktop_entry_path(&updated.id, Some(&path_str));
            }
        }
    }
    state
        .db
        .get_game(&updated.id)?
        .ok_or_else(|| "Game tidak ditemukan".to_string())
}

#[tauri::command]
pub fn delete_game(
    state: State<'_, AppState>,
    id: String,
    delete_prefix: bool,
) -> Result<(), String> {
    if state.tracker.is_running(&id) {
        let _ = stop_game_process(&state.tracker, &id);
    }
    if let Some(game) = state.db.get_game(&id)? {
        if let Some(desktop) = game.desktop_entry_path {
            let _ = desktop_entry::remove_desktop_entry(&desktop);
        }
        if let Some(cover) = game.cover_path {
            let cover_p = Path::new(&cover);
            if cover_p.starts_with(&state.paths.covers_dir) {
                let _ = fs::remove_file(cover_p);
            }
        }
        metadata::remove_old_covers(&state.paths.covers_dir, &id);
        if let Some(icon) = game.icon_path {
            let icon_p = Path::new(&icon);
            if icon_p.starts_with(&state.paths.icons_dir) {
                let _ = fs::remove_file(icon_p);
            }
        }
        for suffix in ["log", "install.log", "winetricks.log"] {
            let log_file = if suffix == "log" {
                state.paths.logs_dir.join(format!("{}.log", id))
            } else {
                state.paths.logs_dir.join(format!("{}-{}", id, suffix))
            };
            if log_file.is_file() {
                let _ = fs::remove_file(log_file);
            }
        }
        if delete_prefix {
            let prefix = Path::new(&game.prefix_path);
            if prefix.exists() && prefix.starts_with(&state.paths.prefixes_dir) {
                let _ = fs::remove_dir_all(prefix);
            }
        }
    }
    state.db.delete_game(&id)
}

#[tauri::command]
pub fn launch_game(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
) -> Result<(), String> {
    launch_game_async(app, &state.db, &state.paths, &state.tracker, &game_id)
}

#[tauri::command]
pub fn stop_game(state: State<'_, AppState>, game_id: String) -> Result<(), String> {
    stop_game_process(&state.tracker, &game_id)
}

#[tauri::command]
pub fn get_running_games(state: State<'_, AppState>) -> Vec<String> {
    state.tracker.list_running_ids()
}

#[tauri::command]
pub async fn start_exe_installer(
    app: AppHandle,
    state: State<'_, AppState>,
    installer_path: String,
    custom_name: Option<String>,
    runner_id: Option<String>,
) -> Result<InstallerInspection, String> {
    run_exe_installer(
        app,
        &state.db,
        &state.paths,
        installer_path,
        custom_name,
        runner_id,
    )
    .await
}

#[tauri::command]
pub async fn inspect_portable_exe(
    state: State<'_, AppState>,
    exe_path: String,
    custom_name: Option<String>,
    runner_id: Option<String>,
) -> Result<InstallerInspection, String> {
    do_inspect_portable(&state.db, &state.paths, exe_path, custom_name, runner_id).await
}

#[tauri::command]
pub async fn finalize_game_install(
    app: AppHandle,
    state: State<'_, AppState>,
    request: FinalizeInstallRequest,
) -> Result<Game, String> {
    finalize_install(app, &state.db, &state.paths, request).await
}

#[tauri::command]
pub async fn run_game_winetricks(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
    verbs: Vec<String>,
) -> Result<(), String> {
    if verbs.is_empty() {
        return Ok(());
    }
    let sanitized_verbs = scanner::sanitize_winetricks_verbs(&verbs);
    if sanitized_verbs.is_empty() {
        return Err("Kode winetricks tidak valid.".to_string());
    }

    let game = state
        .db
        .get_game(&game_id)?
        .ok_or_else(|| "Game tidak ditemukan".to_string())?;
    let runner = state
        .db
        .get_runner(&game.runner_id)?
        .or_else(|| state.db.get_default_runner("ge-proton").ok().flatten())
        .ok_or_else(|| "Runner GE-Proton tidak ditemukan".to_string())?;
    let umu_bin = runner::resolve_umu_binary(&state.db, &state.paths);
    let prefix = Path::new(&game.prefix_path).to_path_buf();
    let prefix_for_rec = prefix.clone();
    let verbs_for_run = sanitized_verbs.clone();
    let proton = Path::new(&runner.install_path).to_path_buf();
    let log_path = state.paths.logs_dir.join(format!("{}-winetricks.log", game_id));

    tokio::task::spawn_blocking(move || {
        run_winetricks_blocking(
            Some(&app),
            &game_id,
            umu_bin.as_deref(),
            &proton,
            &prefix,
            &verbs_for_run,
            &log_path,
        )
    })
    .await
    .map_err(|e| e.to_string())??;

    scanner::record_installed_verbs_in_prefix(&prefix_for_rec, &sanitized_verbs);
    Ok(())
}

#[tauri::command]
pub async fn refresh_game_metadata(
    state: State<'_, AppState>,
    game_id: String,
) -> Result<Game, String> {
    let game = state
        .db
        .get_game(&game_id)?
        .ok_or_else(|| "Game tidak ditemukan".to_string())?;
    let settings = state.db.get_settings()?;

    let icon_out = state.paths.icons_dir.join(format!("{}.png", game.id));
    let new_icon = match extract_best_icon_png(Path::new(&game.exe_path), &icon_out) {
        Ok(true) => Some(icon_out.to_string_lossy().to_string()),
        _ => None,
    };

    let new_cover = if !settings.steamgriddb_api_key.trim().is_empty() {
        metadata::fetch_steamgriddb_cover(
            &game.name,
            &settings.steamgriddb_api_key,
            &state.paths.covers_dir,
            &game.id,
        )
        .await?
    } else {
        None
    };

    state
        .db
        .update_game_media(&game.id, new_cover.as_deref(), new_icon.as_deref())?;

    state
        .db
        .get_game(&game.id)?
        .ok_or_else(|| "Game tidak ditemukan".to_string())
}

#[tauri::command]
pub fn toggle_desktop_shortcut(
    state: State<'_, AppState>,
    game_id: String,
    enable: bool,
) -> Result<Game, String> {
    let game = state
        .db
        .get_game(&game_id)?
        .ok_or_else(|| "Game tidak ditemukan".to_string())?;

    if enable {
        let entry_path = desktop_entry::create_desktop_entry(&game, &state.paths)?;
        let path_str = entry_path.to_string_lossy().to_string();
        state
            .db
            .update_desktop_entry_path(&game.id, Some(&path_str))?;
    } else {
        if let Some(ref existing) = game.desktop_entry_path {
            desktop_entry::remove_desktop_entry(existing)?;
        }
        state.db.update_desktop_entry_path(&game.id, None)?;
    }

    state
        .db
        .get_game(&game.id)?
        .ok_or_else(|| "Game tidak ditemukan".to_string())
}

#[tauri::command]
pub fn get_system_capabilities() -> SystemCapabilities {
    detect_system_capabilities()
}

#[tauri::command]
pub fn get_bootstrap_status(state: State<'_, AppState>) -> Result<RunnerBootstrapStatus, String> {
    check_bootstrap_status(&state.db, &state.paths)
}

#[tauri::command]
pub async fn bootstrap_runners(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<RunnerBootstrapStatus, String> {
    bootstrap_missing_runners(Some(&app), &state.db, &state.paths).await
}

#[tauri::command]
pub fn list_installed_runners(state: State<'_, AppState>) -> Result<Vec<Runner>, String> {
    runner::discover_local_runners(&state.db, &state.paths)?;
    let mut runners = state.db.list_runners()?;
    runner::annotate_managed_runners(&mut runners, &state.paths);
    Ok(runners)
}

#[tauri::command]
pub async fn fetch_remote_releases(kind: String) -> Result<Vec<RemoteRelease>, String> {
    fetch_available_releases(&kind).await
}

#[tauri::command]
pub async fn install_remote_release(
    app: AppHandle,
    state: State<'_, AppState>,
    release: RemoteRelease,
) -> Result<Runner, String> {
    download_and_install_release(Some(&app), &state.db, &state.paths, release).await
}

#[tauri::command]
pub fn set_default_runner(state: State<'_, AppState>, runner_id: String) -> Result<(), String> {
    state.db.set_default_runner(&runner_id)
}

#[tauri::command]
pub fn delete_runner(state: State<'_, AppState>, runner_id: String) -> Result<(), String> {
    let existing = state.db.get_runner(&runner_id)?;
    if let Some(ref r) = existing {
        let p = Path::new(&r.install_path);
        if p.exists() && !p.starts_with(&state.paths.runners_dir) {
            return Err(format!(
                "Runner '{}' terpasang di sistem ({}) dan tidak dapat dihapus dari ExeForge.",
                r.name, r.install_path
            ));
        }
        if p.exists() && p.starts_with(&state.paths.runners_dir) {
            if p.is_dir() {
                let _ = fs::remove_dir_all(p);
            } else if p.is_file() {
                let _ = fs::remove_file(p);
            }
        }
    }
    state.db.delete_runner(&runner_id)?;
    if let Some(deleted) = existing {
        if deleted.is_default {
            let remaining = state.db.list_runners()?;
            if let Some(next_default) = remaining.iter().find(|r| r.kind == deleted.kind) {
                let _ = state.db.set_default_runner(&next_default.id);
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub fn get_app_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    state.db.get_settings()
}

#[tauri::command]
pub fn save_app_settings(
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    state.db.save_settings(&settings)?;
    state.db.get_settings()
}

#[tauri::command]
pub fn read_game_log(state: State<'_, AppState>, game_id: String) -> Result<String, String> {
    let path = state.paths.logs_dir.join(format!("{}.log", game_id));
    if !path.exists() {
        return Ok("Belum ada log eksekusi untuk game ini.".to_string());
    }
    let bytes = fs::read(&path).map_err(|e| e.to_string())?;
    let content = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = content.lines().collect();
    let start = lines.len().saturating_sub(200);
    Ok(lines[start..].join("\n"))
}

#[tauri::command]
pub fn open_prefix_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
) -> Result<(), String> {
    let game = state
        .db
        .get_game(&game_id)?
        .ok_or_else(|| "Game tidak ditemukan".to_string())?;
    app.opener()
        .open_path(&game.prefix_path, None::<&str>)
        .map_err(|e| format!("Gagal membuka folder prefix: {}", e))
}

#[tauri::command]
pub fn cancel_install_cleanup(state: State<'_, AppState>, game_id: String) -> Result<(), String> {
    if state.db.get_game(&game_id)?.is_none() {
        crate::installer::cleanup_failed_install(&state.paths, &game_id);
    }
    Ok(())
}

#[tauri::command]
pub fn set_custom_game_cover(
    state: State<'_, AppState>,
    game_id: String,
    source_image_path: String,
) -> Result<Game, String> {
    let _game = state
        .db
        .get_game(&game_id)?
        .ok_or_else(|| "Game tidak ditemukan".to_string())?;

    let src = Path::new(&source_image_path);
    if !src.is_file() {
        return Err(format!(
            "File gambar cover tidak ditemukan: {}",
            source_image_path
        ));
    }

    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .filter(|e| matches!(e.as_str(), "png" | "jpg" | "jpeg" | "webp"))
        .unwrap_or_else(|| "png".to_string());

    fs::create_dir_all(&state.paths.covers_dir)
        .map_err(|e| format!("Gagal membuat folder cover: {}", e))?;

    metadata::remove_old_covers(&state.paths.covers_dir, &game_id);
    let dest = state.paths.covers_dir.join(format!(
        "{}-{}.{}",
        game_id,
        chrono::Utc::now().timestamp_millis(),
        ext
    ));
    fs::copy(src, &dest).map_err(|e| format!("Gagal menyalin gambar cover: {}", e))?;
    let dest_str = dest.to_string_lossy().to_string();

    state
        .db
        .update_game_media(&game_id, Some(&dest_str), None)?;

    state
        .db
        .get_game(&game_id)?
        .ok_or_else(|| "Game tidak ditemukan".to_string())
}

#[tauri::command]
pub fn run_prefix_tool(
    state: State<'_, AppState>,
    game_id: String,
    tool: String,
) -> Result<(), String> {
    crate::launcher::run_prefix_tool(&state.db, &state.paths, &game_id, &tool)
}

#[tauri::command]
pub fn preview_launch_plan(
    state: State<'_, AppState>,
    game_id: String,
    draft: Option<GameSettingsUpdate>,
) -> Result<LaunchPlanPreview, String> {
    preview_game_launch(&state.db, &state.paths, &game_id, draft.as_ref())
}

#[tauri::command]
pub fn apply_recommended_boost(
    state: State<'_, AppState>,
    game_id: String,
) -> Result<Game, String> {
    do_apply_recommended_boost(&state.db, &state.paths, &game_id)
}

#[tauri::command]
pub fn clear_shader_cache(
    state: State<'_, AppState>,
    game_id: String,
) -> Result<u64, String> {
    if state.tracker.is_running(&game_id) {
        return Err(
            "Hentikan game terlebih dahulu sebelum membersihkan cache shader.".to_string(),
        );
    }
    do_clear_shader_cache(&state.db, &state.paths, &game_id)
}

#[tauri::command]
pub fn scan_game_dependencies(
    state: State<'_, AppState>,
    game_id: String,
) -> Result<PreLaunchScanReport, String> {
    let game = state
        .db
        .get_game(&game_id)?
        .ok_or_else(|| "Game tidak ditemukan".to_string())?;
    let umu_bin = runner::resolve_umu_binary(&state.db, &state.paths);
    Ok(scanner::scan_for_launch(
        Path::new(&game.exe_path),
        Path::new(&game.working_dir),
        Path::new(&game.prefix_path),
        &game.dll_overrides_json,
        &game.custom_env_json,
        umu_bin.as_deref(),
    ))
}

pub mod iso_handler;
pub mod pe_analyzer;
pub mod snapshot;

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::db::{AppSettings, Database, Game};
use crate::launcher::SystemCapabilities;
use crate::metadata;
use crate::metadata::desktop_entry;
use crate::paths::AppPaths;
use crate::runner;
use crate::scanner;
use crate::scanner::dll_detector::{scan_directory_dlls, DetectedDll, DllOverridesConfig};
use crate::scanner::pe_scanner::{
    classify_pe_profile, detect_exe_profile, map_dlls_to_requirements, GameCompatProfile,
    RuntimeRequirement,
};

use self::pe_analyzer::{analyze_pe, extract_best_icon_png, PeAnalysis};
use self::snapshot::{diff_and_rank_exes, snapshot_exes, ExeCandidate};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallLogEvent {
    pub job_id: String,
    pub stage: String,
    pub line: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallerInspection {
    pub game_id: String,
    pub prefix_path: String,
    pub runner_id: String,
    pub suggested_name: String,
    pub candidates: Vec<ExeCandidate>,
    pub arch: String,
    #[serde(default)]
    pub graphics_api: String,
    #[serde(default)]
    pub compat_tier: String,
    #[serde(default)]
    pub compat_summary: String,
    pub recommended_verbs: Vec<String>,
    pub imported_dlls: Vec<String>,
    pub detected_dlls: Vec<DetectedDll>,
    pub runtime_requirements: Vec<RuntimeRequirement>,
    pub icon_path: Option<String>,
    pub installer_exit_code: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitialGameProfile {
    pub boost_profile: String,
    pub fps_limit: u32,
    pub cpu_limit: u32,
    pub use_nvapi: bool,
    pub use_fsr: bool,
    pub use_gamemode: bool,
    pub use_mangohud: bool,
    pub low_vram_mode: bool,
}

/// Computes universal, hardware- and architecture-aware initial settings for a newly added game.
pub fn compute_initial_game_profile(
    compat: &GameCompatProfile,
    caps: &SystemCapabilities,
    settings: &AppSettings,
) -> InitialGameProfile {
    let use_mangohud = settings.default_mangohud && caps.has_mangohud;
    if compat.is_legacy() {
        InitialGameProfile {
            boost_profile: "balanced".to_string(),
            fps_limit: 60,
            cpu_limit: if caps.cpu_threads > 8 { 8 } else { 0 },
            use_nvapi: false,
            use_fsr: false,
            use_gamemode: false,
            use_mangohud,
            low_vram_mode: false,
        }
    } else {
        InitialGameProfile {
            boost_profile: "balanced".to_string(),
            fps_limit: 0,
            cpu_limit: if caps.cpu_threads >= 24 { 16 } else { 0 },
            use_nvapi: caps.gpu_vendor == "nvidia",
            use_fsr: settings.default_fsr,
            use_gamemode: settings.default_gamemode && caps.has_gamemode,
            use_mangohud,
            low_vram_mode: false,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct FinalizeInstallRequest {
    pub game_id: String,
    pub name: String,
    pub exe_path: String,
    pub prefix_path: String,
    pub runner_id: String,
    pub install_type: String, // "installer" | "portable"
    pub winetricks_verbs: Vec<String>,
    #[serde(default)]
    pub dll_overrides_json: Option<String>,
    pub icon_path: Option<String>,
    pub create_desktop_shortcut: bool,
}

fn emit_install_log(app: Option<&AppHandle>, job_id: &str, stage: &str, line: impl Into<String>) {
    if let Some(handle) = app {
        let _ = handle.emit(
            "install-log",
            InstallLogEvent {
                job_id: job_id.to_string(),
                stage: stage.to_string(),
                line: line.into(),
            },
        );
    }
}

/// Removes temporary prefix and icon artifacts created for an aborted or failed install.
pub fn cleanup_failed_install(paths: &AppPaths, game_id: &str) {
    let prefix = paths.prefixes_dir.join(game_id);
    if prefix.exists() && prefix.starts_with(&paths.prefixes_dir) {
        let _ = fs::remove_dir_all(prefix);
    }
    let icon = paths.icons_dir.join(format!("{}.png", game_id));
    if icon.is_file() {
        let _ = fs::remove_file(icon);
    }
}

fn is_generic_stem(stem: &str) -> bool {
    matches!(
        stem.trim().to_lowercase().as_str(),
        "" | "game" | "start" | "play" | "launcher" | "main" | "client" | "app" | "bin"
    )
}

fn is_generic_product_name(name: &str) -> bool {
    let low = name.trim().to_lowercase();
    low.len() < 2
        || low.starts_with("todo:")
        || matches!(
            low.as_str(),
            "setup"
                | "installer"
                | "application"
                | "game"
                | "unity"
                | "unreal engine"
                | "unrealengine"
                | "bootstrappackagedgame"
                | "bootstrap"
                | "microsoft"
                | "windows"
                | "launcher"
        )
}

fn clean_name_tokens(raw: &str) -> String {
    raw.replace(['_', '.', '-'], " ")
        .split_whitespace()
        .filter(|tok| {
            let low = tok.to_lowercase();
            !matches!(
                low.as_str(),
                "setup"
                    | "install"
                    | "installer"
                    | "win64"
                    | "win32"
                    | "shipping"
                    | "x64"
                    | "x86"
                    | "gog"
                    | "iso"
                    | "dvd"
                    | "disc"
            ) && !(low.starts_with('v')
                && low[1..].chars().next().is_some_and(|c| c.is_ascii_digit()))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Cleans an installer/executable filename into a human-friendly game title,
/// falling back to the nearest meaningful parent folder when the `.exe` name is generic.
pub fn clean_game_name_from_path(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Windows Game");

    let cleaned = clean_name_tokens(stem);
    if !cleaned.is_empty() && !is_generic_stem(&cleaned) {
        return cleaned;
    }

    let mut cur = path.parent();
    while let Some(dir) = cur {
        if let Some(dir_name) = dir.file_name().and_then(|n| n.to_str()) {
            let low = dir_name.to_lowercase();
            if !matches!(
                low.as_str(),
                "bin" | "binaries" | "win64" | "win32" | "x64" | "x86" | "retail"
            ) {
                let cleaned_dir = clean_name_tokens(dir_name);
                if !cleaned_dir.is_empty() && !is_generic_stem(&cleaned_dir) {
                    return cleaned_dir;
                }
            }
        }
        cur = dir.parent();
    }

    if !cleaned.is_empty() {
        cleaned
    } else {
        stem.replace(['_', '.', '-'], " ")
    }
}

/// Heuristically detects whether an `.exe` is already a pre-installed/portable game
/// rather than a standalone setup installer (checking engine signatures like Unity/Godot/Unreal
/// or >= 3 DLLs alongside it).
pub fn looks_like_portable_game(exe_path: &Path) -> bool {
    let is_exe = exe_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    if !is_exe {
        return false;
    }

    let lower_name = exe_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_lowercase();
    let lower_stem = exe_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_lowercase();

    let installer_keywords = [
        "setup",
        "install",
        "unins",
        "redist",
        "vcredist",
        "dxsetup",
        "update",
        "patch",
        "autorun",
    ];
    if installer_keywords.iter().any(|kw| lower_name.contains(kw)) {
        return false;
    }

    let Some(parent) = exe_path.parent() else {
        return false;
    };
    let parent_norm = parent.to_string_lossy().replace('\\', "/").to_lowercase();
    if parent_norm.ends_with("/binaries/win64")
        || parent_norm.ends_with("/binaries/win32")
        || lower_name.contains("-win64-shipping")
        || lower_name.contains("-win32-shipping")
    {
        return true;
    }

    let Ok(entries) = fs::read_dir(parent) else {
        return false;
    };

    let expected_unity_data = format!("{}_data", lower_stem);
    let mut dll_count = 0usize;
    let mut has_engine_dir = false;
    let mut has_binaries_or_stem_dir = false;

    for entry in entries.flatten() {
        let p = entry.path();
        let Some(entry_name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower_entry = entry_name.to_lowercase();

        if p.is_dir() {
            if lower_entry == expected_unity_data
                || lower_entry == "monobleedingedge"
                || lower_entry == "renpy"
                || lower_entry == "steam_settings"
            {
                return true;
            }
            if lower_entry == "engine" {
                has_engine_dir = true;
            } else if lower_entry == "binaries" || (!lower_stem.is_empty() && lower_entry == lower_stem) {
                has_binaries_or_stem_dir = true;
            }
            if has_engine_dir && has_binaries_or_stem_dir {
                return true;
            }
            continue;
        }

        if p.is_file() {
            if matches!(
                lower_entry.as_str(),
                "unityplayer.dll"
                    | "gameassembly.dll"
                    | "data.win"
                    | "nw.dll"
                    | "steam_appid.txt"
                    | "onlinefix.ini"
                    | "smartsteamemu.ini"
                    | "eossdk-win64-shipping.dll"
            ) || (lower_entry.starts_with("goggame-") && lower_entry.ends_with(".info"))
            {
                return true;
            }
            if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                if ext.eq_ignore_ascii_case("pck") {
                    return true;
                }
                if ext.eq_ignore_ascii_case("dll") {
                    dll_count += 1;
                    if dll_count >= 3 {
                        return true;
                    }
                }
            }
        }
    }

    false
}

/// Runs a Windows installer `.exe` inside a fresh isolated Proton prefix via `umu-run`,
/// snapshots `drive_c` before and after, ranks candidate main executables, and runs PE analysis.
pub async fn run_exe_installer(
    app: AppHandle,
    db: &Database,
    paths: &AppPaths,
    installer_path: String,
    custom_name: Option<String>,
    runner_id: Option<String>,
) -> Result<InstallerInspection, String> {
    paths.ensure_dirs()?;
    let installer = PathBuf::from(&installer_path);
    if !installer.is_file() {
        return Err(format!("File installer tidak ditemukan: {}", installer_path));
    }

    let is_iso = installer
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("iso"));

    if !is_iso && looks_like_portable_game(&installer) {
        return inspect_portable_exe(db, paths, installer_path, custom_name, runner_id).await;
    }

    let runner = resolve_proton_runner(db, runner_id.as_deref())?;
    let umu_bin = runner::resolve_umu_binary(db, paths).ok_or_else(|| {
        "umu-run tidak ditemukan. Silakan unduh UMU-Launcher di menu Runner Manager terlebih dahulu.".to_string()
    })?;

    let game_id = Uuid::new_v4().to_string();
    let prefix_path = paths.prefixes_dir.join(&game_id);
    let drive_c = prefix_path.join("drive_c");
    fs::create_dir_all(&drive_c)
        .map_err(|e| format!("Gagal membuat folder prefix: {}", e))?;

    let mut _iso_session: Option<iso_handler::IsoSession> = None;
    let effective_installer: PathBuf = if is_iso {
        emit_install_log(
            Some(&app),
            &game_id,
            "mounting-iso",
            format!("Membuka file ISO {}...", installer.display()),
        );
        let iso_clone = installer.clone();
        let tmp_clone = paths.tmp_dir.clone();
        let job_clone = game_id.clone();
        let session = match tokio::task::spawn_blocking(move || {
            iso_handler::prepare_iso(&iso_clone, &tmp_clone, &job_clone)
        })
        .await
        {
            Ok(Ok(s)) => s,
            Ok(Err(err)) => {
                cleanup_failed_install(paths, &game_id);
                return Err(err);
            }
            Err(e) => {
                cleanup_failed_install(paths, &game_id);
                return Err(format!("Gagal menjalankan pembuka ISO: {}", e));
            }
        };

        let found_exe = match iso_handler::find_iso_installer(&session.root_dir) {
            Ok(found) => found,
            Err(err) => {
                drop(session);
                cleanup_failed_install(paths, &game_id);
                return Err(err);
            }
        };
        emit_install_log(
            Some(&app),
            &game_id,
            "mounting-iso",
            format!("Installer ditemukan di dalam ISO: {}", found_exe.display()),
        );
        _iso_session = Some(session);
        found_exe
    } else {
        installer.clone()
    };

    emit_install_log(
        Some(&app),
        &game_id,
        "preparing-prefix",
        format!("Prefix terisolasi dibuat: {}", prefix_path.display()),
    );

    let before_exes = snapshot_exes(&drive_c);
    emit_install_log(
        Some(&app),
        &game_id,
        "running-installer",
        format!(
            "Menjalankan installer {} via umu-run...",
            effective_installer.display()
        ),
    );

    let log_file_path = paths.logs_dir.join(format!("{}-install.log", game_id));
    let app_clone = app.clone();
    let job_clone = game_id.clone();
    let installer_clone = effective_installer.clone();
    let prefix_clone = prefix_path.clone();
    let runner_path = PathBuf::from(&runner.install_path);

    let is_msi = effective_installer
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("msi"));

    let exit_code = match tokio::task::spawn_blocking(move || -> Result<Option<i32>, String> {
        if is_msi {
            let msi_args = vec![
                "/i".to_string(),
                installer_clone.to_string_lossy().to_string(),
            ];
            run_umu_process_streaming(
                Some(&app_clone),
                &job_clone,
                "running-installer",
                &umu_bin,
                &runner_path,
                &prefix_clone,
                Path::new("msiexec"),
                &msi_args,
                &log_file_path,
            )
        } else {
            run_umu_process_streaming(
                Some(&app_clone),
                &job_clone,
                "running-installer",
                &umu_bin,
                &runner_path,
                &prefix_clone,
                &installer_clone,
                &[],
                &log_file_path,
            )
        }
    })
    .await
    {
        Ok(Ok(code)) => code,
        Ok(Err(err)) => {
            drop(_iso_session);
            cleanup_failed_install(paths, &game_id);
            return Err(err);
        }
        Err(e) => {
            drop(_iso_session);
            cleanup_failed_install(paths, &game_id);
            return Err(format!("Gagal menjalankan thread installer: {}", e));
        }
    };

    drop(_iso_session);

    emit_install_log(
        Some(&app),
        &game_id,
        "detecting-exe",
        "Memindai perubahan drive_c untuk mendeteksi executable game utama...",
    );

    let after_exes = snapshot_exes(&drive_c);
    let fallback_name = custom_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| clean_game_name_from_path(&installer));

    let candidates = diff_and_rank_exes(&drive_c, &before_exes, &after_exes, Some(&fallback_name));
    if candidates.is_empty() {
        cleanup_failed_install(paths, &game_id);
        return Err(format!(
            "Tidak ada file .exe baru yang terdeteksi di prefix setelah installer selesai (exit code: {:?}).",
            exit_code
        ));
    }

    let top_exe = PathBuf::from(&candidates[0].path);
    let analysis = analyze_pe(&top_exe).unwrap_or(PeAnalysis {
        arch: "unknown".to_string(),
        product_name: None,
        file_description: None,
        imported_dlls: Vec::new(),
        recommended_verbs: Vec::new(),
        has_icon: false,
    });

    let icon_out = paths.icons_dir.join(format!("{}.png", game_id));
    let icon_path = match extract_best_icon_png(&top_exe, &icon_out) {
        Ok(true) => Some(icon_out.to_string_lossy().to_string()),
        _ => None,
    };

    let suggested_name = analysis
        .product_name
        .clone()
        .map(|s| s.trim().to_string())
        .filter(|s| !is_generic_product_name(s))
        .unwrap_or(fallback_name);

    emit_install_log(
        Some(&app),
        &game_id,
        "ready-to-finalize",
        format!(
            "Terdeteksi kandidat utama: {} (Arsitektur: {}, saran winetricks: {})",
            candidates[0].relative_path,
            analysis.arch,
            if analysis.recommended_verbs.is_empty() {
                "tidak ada".to_string()
            } else {
                analysis.recommended_verbs.join(", ")
            }
        ),
    );

    let detected_dlls = top_exe
        .parent()
        .map(|dir| scan_directory_dlls(dir, &DllOverridesConfig::default()))
        .unwrap_or_default();
    let runtime_requirements = map_dlls_to_requirements(&analysis.imported_dlls);
    let compat = classify_pe_profile(&analysis.arch, &analysis.imported_dlls);

    Ok(InstallerInspection {
        game_id,
        prefix_path: prefix_path.to_string_lossy().to_string(),
        runner_id: runner.id,
        suggested_name,
        candidates,
        arch: analysis.arch,
        graphics_api: compat.graphics_api,
        compat_tier: compat.compat_tier,
        compat_summary: compat.summary,
        recommended_verbs: analysis.recommended_verbs,
        imported_dlls: analysis.imported_dlls,
        detected_dlls,
        runtime_requirements,
        icon_path,
        installer_exit_code: exit_code,
    })
}

/// Inspects a portable/pre-installed `.exe` and prepares an isolated prefix metadata payload.
pub async fn inspect_portable_exe(
    db: &Database,
    paths: &AppPaths,
    exe_path: String,
    custom_name: Option<String>,
    runner_id: Option<String>,
) -> Result<InstallerInspection, String> {
    paths.ensure_dirs()?;
    let exe = PathBuf::from(&exe_path);
    if !exe.is_file() {
        return Err(format!("File .exe tidak ditemukan: {}", exe_path));
    }

    let runner = resolve_proton_runner(db, runner_id.as_deref())?;
    let game_id = Uuid::new_v4().to_string();
    let prefix_path = paths.prefixes_dir.join(&game_id);
    fs::create_dir_all(prefix_path.join("drive_c"))
        .map_err(|e| format!("Gagal membuat folder prefix: {}", e))?;

    let analysis = analyze_pe(&exe).unwrap_or(PeAnalysis {
        arch: "unknown".to_string(),
        product_name: None,
        file_description: None,
        imported_dlls: Vec::new(),
        recommended_verbs: Vec::new(),
        has_icon: false,
    });

    let icon_out = paths.icons_dir.join(format!("{}.png", game_id));
    let icon_path = match extract_best_icon_png(&exe, &icon_out) {
        Ok(true) => Some(icon_out.to_string_lossy().to_string()),
        _ => None,
    };

    let fallback_name = custom_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| clean_game_name_from_path(&exe));

    let suggested_name = analysis
        .product_name
        .clone()
        .map(|s| s.trim().to_string())
        .filter(|s| !is_generic_product_name(s))
        .unwrap_or(fallback_name);

    let size_bytes = fs::metadata(&exe).map(|m| m.len()).unwrap_or(0);
    let candidate = ExeCandidate {
        path: exe.to_string_lossy().to_string(),
        file_name: exe
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("game.exe")
            .to_string(),
        relative_path: exe.to_string_lossy().to_string(),
        size_bytes,
        score: 100,
        reason: "Game portable pilihan pengguna".to_string(),
    };

    let detected_dlls = exe
        .parent()
        .map(|dir| scan_directory_dlls(dir, &DllOverridesConfig::default()))
        .unwrap_or_default();
    let runtime_requirements = map_dlls_to_requirements(&analysis.imported_dlls);
    let compat = classify_pe_profile(&analysis.arch, &analysis.imported_dlls);

    Ok(InstallerInspection {
        game_id,
        prefix_path: prefix_path.to_string_lossy().to_string(),
        runner_id: runner.id,
        suggested_name,
        candidates: vec![candidate],
        arch: analysis.arch,
        graphics_api: compat.graphics_api,
        compat_tier: compat.compat_tier,
        compat_summary: compat.summary,
        recommended_verbs: analysis.recommended_verbs,
        imported_dlls: analysis.imported_dlls,
        detected_dlls,
        runtime_requirements,
        icon_path,
        installer_exit_code: Some(0),
    })
}

/// Finalizes installation: installs selected winetricks verbs, fetches SteamGridDB cover art,
/// creates optional XDG `.desktop` shortcut, and inserts the game into SQLite.
pub async fn finalize_install(
    app: AppHandle,
    db: &Database,
    paths: &AppPaths,
    req: FinalizeInstallRequest,
) -> Result<Game, String> {
    if req.name.trim().is_empty() {
        return Err("Nama game tidak boleh kosong.".to_string());
    }
    let settings: AppSettings = db.get_settings()?;
    let exe_path = PathBuf::from(&req.exe_path);
    let prefix_path = PathBuf::from(&req.prefix_path);
    let working_dir = exe_path
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| req.prefix_path.clone());

    // Re-extract icon if user picked a different candidate executable than the #1 default
    let mut icon_path = req.icon_path.clone();
    let icon_target = paths.icons_dir.join(format!("{}.png", req.game_id));
    if let Ok(true) = extract_best_icon_png(&exe_path, &icon_target) {
        icon_path = Some(icon_target.to_string_lossy().to_string());
    }

    // Install selected winetricks verbs if any
    if !req.winetricks_verbs.is_empty() {
        emit_install_log(
            Some(&app),
            &req.game_id,
            "installing-deps",
            format!("Memasang dependensi winetricks: {}", req.winetricks_verbs.join(", ")),
        );
        let runner = resolve_proton_runner(db, Some(&req.runner_id))?;
        let umu_bin = runner::resolve_umu_binary(db, paths);
        let verbs_clone = req.winetricks_verbs.clone();
        let prefix_clone = prefix_path.clone();
        let proton_path = PathBuf::from(&runner.install_path);
        let app_clone = app.clone();
        let job_clone = req.game_id.clone();
        let log_path = paths.logs_dir.join(format!("{}-winetricks.log", req.game_id));

        let wt_res = tokio::task::spawn_blocking(move || {
            run_winetricks_blocking(
                Some(&app_clone),
                &job_clone,
                umu_bin.as_deref(),
                &proton_path,
                &prefix_clone,
                &verbs_clone,
                &log_path,
            )
        })
        .await
        .map_err(|e| format!("Winetricks task error: {}", e))?;

        if let Err(err) = wt_res {
            emit_install_log(
                Some(&app),
                &req.game_id,
                "installing-deps",
                format!("Peringatan winetricks: {}", err),
            );
        } else {
            scanner::record_installed_verbs_in_prefix(&prefix_path, &req.winetricks_verbs);
        }
    }

    emit_install_log(
        Some(&app),
        &req.game_id,
        "fetching-metadata",
        "Mengambil cover art & membuat entri library...",
    );

    let cover_path = if !settings.steamgriddb_api_key.trim().is_empty() {
        metadata::fetch_steamgriddb_cover(
            &req.name,
            &settings.steamgriddb_api_key,
            &paths.covers_dir,
            &req.game_id,
        )
        .await
        .ok()
        .flatten()
    } else {
        None
    };

    let caps = crate::launcher::detect_system_capabilities();
    let compat = detect_exe_profile(&exe_path);
    let initial = compute_initial_game_profile(&compat, &caps, &settings);

    if compat.compat_tier != "unknown" {
        emit_install_log(
            Some(&app),
            &req.game_id,
            "fetching-metadata",
            format!(
                "Profil universal terdeteksi: {} (FPS: {}, CPU: {})",
                compat.summary,
                if initial.fps_limit > 0 {
                    format!("{} FPS", initial.fps_limit)
                } else {
                    "Tanpa Batas".to_string()
                },
                if initial.cpu_limit > 0 {
                    format!("{} Thread", initial.cpu_limit)
                } else {
                    "Semua".to_string()
                }
            ),
        );
    }

    let mut game = Game {
        id: req.game_id.clone(),
        name: req.name.trim().to_string(),
        install_type: req.install_type,
        exe_path: req.exe_path,
        working_dir,
        prefix_path: req.prefix_path,
        runner_id: req.runner_id,
        cover_path,
        icon_path,
        launch_args: String::new(),
        use_gamemode: initial.use_gamemode,
        use_mangohud: initial.use_mangohud,
        use_fsr: initial.use_fsr,
        dxvk_async: false,
        use_esync: true,
        use_fsync: true,
        use_nvapi: initial.use_nvapi,
        boost_profile: initial.boost_profile,
        fps_limit: initial.fps_limit,
        cpu_limit: initial.cpu_limit,
        low_vram_mode: initial.low_vram_mode,
        custom_env_json: "{}".to_string(),
        dll_overrides_json: req.dll_overrides_json.unwrap_or_else(|| "{}".to_string()),
        auto_install_deps: true,
        desktop_entry_path: None,
        created_at: Utc::now().timestamp(),
        last_played_at: None,
    };

    if req.create_desktop_shortcut {
        if let Ok(entry_path) = desktop_entry::create_desktop_entry(&game, paths) {
            game.desktop_entry_path = Some(entry_path.to_string_lossy().to_string());
        }
    }

    db.insert_game(&game)?;

    emit_install_log(
        Some(&app),
        &req.game_id,
        "completed",
        format!("{} berhasil ditambahkan ke Library!", game.name),
    );

    Ok(game)
}

pub fn run_winetricks_blocking(
    app: Option<&AppHandle>,
    job_id: &str,
    umu_bin: Option<&Path>,
    proton_path: &Path,
    prefix_path: &Path,
    verbs: &[String],
    log_path: &Path,
) -> Result<(), String> {
    if verbs.is_empty() {
        return Ok(());
    }

    let sanitized = scanner::sanitize_winetricks_verbs(verbs);
    if sanitized.is_empty() {
        return Err(
            "Daftar komponen winetricks tidak valid (gunakan kode alfanumerik seperti vcrun2022)."
                .to_string(),
        );
    }

    // Prefer `umu-run winetricks` inside steamrt4 so Proton prefix initialization is consistent;
    // fall back to system `winetricks` if `umu-run` is unavailable or fails.
    let mut last_err: Option<String> = None;
    if let Some(umu) = umu_bin {
        let mut args = vec!["-q".to_string()];
        args.extend(sanitized.iter().cloned());
        match run_umu_process_streaming(
            app,
            job_id,
            "installing-deps",
            umu,
            proton_path,
            prefix_path,
            Path::new("winetricks"),
            &args,
            log_path,
        ) {
            Ok(Some(0)) => return Ok(()),
            Ok(code) => {
                last_err = Some(format!(
                    "umu-run winetricks gagal dijalankan (exit code: {:?})",
                    code
                ));
            }
            Err(err) => {
                last_err = Some(err);
            }
        }
    }

    if let Some(wt) = runner::find_executable_in_path("winetricks") {
        let mut args = vec!["-q".to_string()];
        args.extend(sanitized);

        let mut cmd = Command::new(wt);
        cmd.args(&args)
            .env("WINEPREFIX", prefix_path)
            .env("PROTONPATH", proton_path)
            .env("WINETRICKS_SUPER_QUIET", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let wine_bin = proton_path.join("files/bin/wine");
        if wine_bin.exists() {
            cmd.env("WINE", wine_bin);
        }

        let code = stream_command(app, job_id, "installing-deps", cmd, log_path)?;
        if code == Some(0) {
            return Ok(());
        }
        return Err(format!("Winetricks gagal dijalankan (exit code: {:?})", code));
    }

    Err(last_err.unwrap_or_else(|| {
        "Binary `umu-run` maupun `winetricks` tidak ditemukan di sistem.".to_string()
    }))
}

fn resolve_proton_runner(db: &Database, runner_id: Option<&str>) -> Result<crate::db::Runner, String> {
    if let Some(id) = runner_id {
        if let Some(r) = db.get_runner(id)? {
            return Ok(r);
        }
    }
    db.get_default_runner("ge-proton")?.ok_or_else(|| {
        "Belum ada runner GE-Proton terpasang. Buka Runner Manager untuk mengunduh GE-Proton terlebih dahulu.".to_string()
    })
}

#[allow(clippy::too_many_arguments)]
fn run_umu_process_streaming(
    app: Option<&AppHandle>,
    job_id: &str,
    stage: &str,
    umu_bin: &Path,
    proton_path: &Path,
    prefix_path: &Path,
    target_exe: &Path,
    extra_args: &[String],
    log_path: &Path,
) -> Result<Option<i32>, String> {
    let mut cmd = Command::new(umu_bin);
    cmd.arg(target_exe).args(extra_args);

    cmd.env("WINEPREFIX", prefix_path)
        .env("PROTONPATH", proton_path)
        .env("GAMEID", "umu-0")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if let Some(dir) = target_exe.parent().filter(|d| d.exists()) {
        cmd.current_dir(dir);
    }

    stream_command(app, job_id, stage, cmd, log_path)
}

fn stream_command(
    app: Option<&AppHandle>,
    job_id: &str,
    stage: &str,
    mut cmd: Command,
    log_path: &Path,
) -> Result<Option<i32>, String> {
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let shared_log = Arc::new(Mutex::new(File::create(log_path).ok()));

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Gagal menjalankan proses: {}", e))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let app_out = app.cloned();
    let job_out = job_id.to_string();
    let stage_out = stage.to_string();
    let log_out = Arc::clone(&shared_log);
    let out_handle = std::thread::spawn(move || {
        if let Some(pipe) = stdout {
            crate::launcher::drain_pipe_lossy(pipe, |line| {
                if let Ok(mut guard) = log_out.lock() {
                    if let Some(ref mut f) = *guard {
                        let _ = writeln!(f, "[OUT] {}", line);
                        let _ = f.flush();
                    }
                }
                emit_install_log(app_out.as_ref(), &job_out, &stage_out, line);
            });
        }
    });

    let app_err = app.cloned();
    let job_err = job_id.to_string();
    let stage_err = stage.to_string();
    let log_err = Arc::clone(&shared_log);
    let err_handle = std::thread::spawn(move || {
        if let Some(pipe) = stderr {
            crate::launcher::drain_pipe_lossy(pipe, |line| {
                if let Ok(mut guard) = log_err.lock() {
                    if let Some(ref mut f) = *guard {
                        let _ = writeln!(f, "[ERR] {}", line);
                        let _ = f.flush();
                    }
                }
                emit_install_log(app_err.as_ref(), &job_err, &stage_err, line);
            });
        }
    });

    let status = child
        .wait()
        .map_err(|e| format!("Gagal menunggu proses selesai: {}", e))?;

    let _ = out_handle.join();
    let _ = err_handle.join();

    Ok(status.code())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cleanup_failed_install_removes_prefix_and_icon() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_dir(tmp.path());
        paths.ensure_dirs().unwrap();

        let game_id = "aborted-job-123";
        let prefix = paths.prefixes_dir.join(game_id);
        fs::create_dir_all(prefix.join("drive_c")).unwrap();
        let icon = paths.icons_dir.join(format!("{}.png", game_id));
        fs::write(&icon, b"png").unwrap();

        cleanup_failed_install(&paths, game_id);

        assert!(!prefix.exists());
        assert!(!icon.exists());
    }

    #[test]
    fn test_looks_like_portable_game() {
        let tmp = tempfile::tempdir().unwrap();
        let setup_dir = tmp.path().join("installer_only");
        fs::create_dir_all(&setup_dir).unwrap();
        let setup_exe = setup_dir.join("Setup_Game.exe");
        File::create(&setup_exe).unwrap();
        File::create(setup_dir.join("a.dll")).unwrap();
        File::create(setup_dir.join("b.dll")).unwrap();
        File::create(setup_dir.join("c.dll")).unwrap();
        assert!(!looks_like_portable_game(&setup_exe));

        let game_dir = tmp.path().join("portable_game");
        fs::create_dir_all(&game_dir).unwrap();
        let game_exe = game_dir.join("FC27.exe");
        File::create(&game_exe).unwrap();
        File::create(game_dir.join("version.dll")).unwrap();
        File::create(game_dir.join("steam_api64.dll")).unwrap();
        assert!(!looks_like_portable_game(&game_exe));

        File::create(game_dir.join("oo2core_9_win64.dll")).unwrap();
        assert!(looks_like_portable_game(&game_exe));

        let unity_dir = tmp.path().join("unity_game");
        fs::create_dir_all(unity_dir.join("Nunholy_Data")).unwrap();
        let unity_exe = unity_dir.join("Nunholy.exe");
        File::create(&unity_exe).unwrap();
        File::create(unity_dir.join("UnityPlayer.dll")).unwrap();
        assert!(looks_like_portable_game(&unity_exe));

        let ue_dir = tmp.path().join("CoolGame/Game/Binaries/Win64");
        fs::create_dir_all(&ue_dir).unwrap();
        let ue_exe = ue_dir.join("CoolGame-Win64-Shipping.exe");
        File::create(&ue_exe).unwrap();
        assert!(looks_like_portable_game(&ue_exe));

        let steam_dir = tmp.path().join("steam_portable");
        fs::create_dir_all(&steam_dir).unwrap();
        let steam_exe = steam_dir.join("Indy.exe");
        File::create(&steam_exe).unwrap();
        File::create(steam_dir.join("steam_appid.txt")).unwrap();
        assert!(looks_like_portable_game(&steam_exe));
    }

    #[test]
    fn test_clean_game_name_and_generic_product_filter() {
        assert_eq!(
            clean_game_name_from_path(Path::new(
                "/Games/Lies of P/LiesofP/Binaries/Win64/LiesofP-Win64-Shipping.exe"
            )),
            "LiesofP"
        );
        assert_eq!(
            clean_game_name_from_path(Path::new("/Games/Hollow_Knight/Game.exe")),
            "Hollow Knight"
        );
        assert!(is_generic_product_name("BootstrapPackagedGame"));
        assert!(is_generic_product_name("TODO: <Product name>"));
        assert!(!is_generic_product_name("Hollow Knight"));
    }

    #[test]
    fn test_compute_initial_game_profile_legacy_vs_modern() {
        let caps = SystemCapabilities {
            has_gamemode: true,
            has_mangohud: true,
            has_gamescope: false,
            has_vulkaninfo: true,
            has_winetricks: true,
            has_umu_system: true,
            has_iso_tools: true,
            has_ntsync: true,
            gpu_vendor: "nvidia".to_string(),
            gpu_name: Some("NVIDIA GeForce GTX 1650".to_string()),
            gpu_vram_mb: Some(4096),
            cpu_threads: 32,
            cpu_core_order: Vec::new(),
            is_low_vram: true,
        };
        let settings = AppSettings::default();

        let legacy = classify_pe_profile("x86", &["d3d9.dll".to_string()]);
        let legacy_init = compute_initial_game_profile(&legacy, &caps, &settings);
        assert_eq!(legacy_init.boost_profile, "balanced");
        assert_eq!(legacy_init.fps_limit, 60);
        assert_eq!(legacy_init.cpu_limit, 8);
        assert!(!legacy_init.use_nvapi);
        assert!(!legacy_init.use_fsr);
        assert!(!legacy_init.use_gamemode);
        assert!(!legacy_init.low_vram_mode);

        let modern = classify_pe_profile("x64", &["d3d11.dll".to_string(), "dxgi.dll".to_string()]);
        let modern_init = compute_initial_game_profile(&modern, &caps, &settings);
        assert_eq!(modern_init.boost_profile, "balanced");
        assert_eq!(modern_init.fps_limit, 0);
        assert_eq!(modern_init.cpu_limit, 16);
        assert!(modern_init.use_nvapi);
        assert_eq!(modern_init.use_fsr, settings.default_fsr);
        assert!(modern_init.use_gamemode);
        assert!(!modern_init.low_vram_mode);

        let mut low_thread_caps = caps;
        low_thread_caps.cpu_threads = 8;
        let legacy_8t = compute_initial_game_profile(&legacy, &low_thread_caps, &settings);
        assert_eq!(legacy_8t.cpu_limit, 0);
    }
}

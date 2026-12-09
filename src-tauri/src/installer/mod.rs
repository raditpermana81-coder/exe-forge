pub mod iso_handler;
pub mod pe_analyzer;
pub mod snapshot;

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::db::{AppSettings, Database, Game};
use crate::metadata;
use crate::metadata::desktop_entry;
use crate::paths::AppPaths;
use crate::runner;
use crate::scanner;
use crate::scanner::dll_detector::{scan_directory_dlls, DetectedDll, DllOverridesConfig};
use crate::scanner::pe_scanner::{map_dlls_to_requirements, RuntimeRequirement};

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
    pub recommended_verbs: Vec<String>,
    pub imported_dlls: Vec<String>,
    pub detected_dlls: Vec<DetectedDll>,
    pub runtime_requirements: Vec<RuntimeRequirement>,
    pub icon_path: Option<String>,
    pub installer_exit_code: Option<i32>,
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

/// Cleans an installer/executable filename into a human-friendly game title.
pub fn clean_game_name_from_path(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Windows Game");

    let tokens: Vec<String> = stem
        .replace(['_', '.'], " ")
        .split_whitespace()
        .filter(|tok| {
            let low = tok.to_lowercase();
            !matches!(
                low.as_str(),
                "setup" | "install" | "installer" | "win64" | "win32" | "x64" | "x86" | "gog" | "iso" | "dvd" | "disc"
            ) && !(low.starts_with('v') && low[1..].chars().next().is_some_and(|c| c.is_ascii_digit()))
        })
        .map(|s| s.to_string())
        .collect();

    if tokens.is_empty() {
        stem.replace(['_', '.'], " ")
    } else {
        tokens.join(" ")
    }
}

/// Heuristically detects whether an `.exe` is already a pre-installed/portable game
/// rather than a standalone setup installer (by checking non-installer name and >= 3 DLLs alongside it).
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
    let Ok(entries) = fs::read_dir(parent) else {
        return false;
    };

    let dll_count = entries
        .flatten()
        .filter(|e| {
            let p = e.path();
            p.is_file()
                && p.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("dll"))
        })
        .take(3)
        .count();

    dll_count >= 3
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
        let session = tokio::task::spawn_blocking(move || {
            iso_handler::prepare_iso(&iso_clone, &tmp_clone, &job_clone)
        })
        .await
        .map_err(|e| format!("Gagal menjalankan pembuka ISO: {}", e))??;

        let found_exe = iso_handler::find_iso_installer(&session.root_dir)?;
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

    let exit_code = match tokio::task::spawn_blocking(move || -> Result<Option<i32>, String> {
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
        .filter(|s| s.len() >= 2 && !s.eq_ignore_ascii_case("setup"))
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

    Ok(InstallerInspection {
        game_id,
        prefix_path: prefix_path.to_string_lossy().to_string(),
        runner_id: runner.id,
        suggested_name,
        candidates,
        arch: analysis.arch,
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
        .filter(|s| s.len() >= 2)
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

    Ok(InstallerInspection {
        game_id,
        prefix_path: prefix_path.to_string_lossy().to_string(),
        runner_id: runner.id,
        suggested_name,
        candidates: vec![candidate],
        arch: analysis.arch,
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
        use_gamemode: settings.default_gamemode && caps.has_gamemode,
        use_mangohud: settings.default_mangohud,
        use_fsr: settings.default_fsr,
        dxvk_async: false,
        use_esync: true,
        use_fsync: true,
        use_nvapi: caps.gpu_vendor == "nvidia",
        boost_profile: "balanced".to_string(),
        fps_limit: 0,
        cpu_limit: 0,
        low_vram_mode: false,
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

    // Prefer system `winetricks` if installed, else try `umu-run winetricks`
    if let Some(wt) = runner::find_executable_in_path("winetricks") {
        let mut args = vec!["-q".to_string()];
        args.extend(verbs.iter().cloned());

        let mut cmd = Command::new(wt);
        cmd.args(&args)
            .env("WINEPREFIX", prefix_path)
            .env("PROTONPATH", proton_path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let wine_bin = proton_path.join("files/bin/wine");
        if wine_bin.exists() {
            cmd.env("WINE", wine_bin);
        }

        let code = stream_command(app, job_id, "installing-deps", cmd, log_path)?;
        if code != Some(0) {
            return Err(format!("Winetricks gagal dijalankan (exit code: {:?})", code));
        }
        return Ok(());
    }

    if let Some(umu) = umu_bin {
        let mut args = vec!["winetricks".to_string(), "-q".to_string()];
        args.extend(verbs.iter().cloned());
        let code = run_umu_process_streaming(
            app,
            job_id,
            "installing-deps",
            umu,
            proton_path,
            prefix_path,
            Path::new("winetricks"),
            &args[1..],
            log_path,
        )?;
        if code != Some(0) {
            return Err(format!("Winetricks gagal dijalankan (exit code: {:?})", code));
        }
        return Ok(());
    }

    if let Some(pt) = runner::find_executable_in_path("protontricks") {
        let joined_verbs = verbs.join(" ");
        let mut cmd = Command::new(pt);
        cmd.args(["--no-bwrap", "-c", &format!("winetricks -q {}", joined_verbs)])
            .env("WINEPREFIX", prefix_path)
            .env("PROTONPATH", proton_path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let code = stream_command(app, job_id, "installing-deps", cmd, log_path)?;
        if code != Some(0) {
            return Err(format!(
                "Protontricks gagal dijalankan (exit code: {:?})",
                code
            ));
        }
        return Ok(());
    }

    Err(
        "Binary `winetricks`, `protontricks`, maupun `umu-run` tidak ditemukan di sistem."
            .to_string(),
    )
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
    if target_exe == Path::new("winetricks") {
        cmd.arg("winetricks").args(extra_args);
    } else {
        cmd.arg(target_exe).args(extra_args);
    }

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
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                if let Ok(mut guard) = log_out.lock() {
                    if let Some(ref mut f) = *guard {
                        let _ = writeln!(f, "[OUT] {}", line);
                        let _ = f.flush();
                    }
                }
                emit_install_log(app_out.as_ref(), &job_out, &stage_out, line);
            }
        }
    });

    let app_err = app.cloned();
    let job_err = job_id.to_string();
    let stage_err = stage.to_string();
    let log_err = Arc::clone(&shared_log);
    let err_handle = std::thread::spawn(move || {
        if let Some(pipe) = stderr {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                if let Ok(mut guard) = log_err.lock() {
                    if let Some(ref mut f) = *guard {
                        let _ = writeln!(f, "[ERR] {}", line);
                        let _ = f.flush();
                    }
                }
                emit_install_log(app_err.as_ref(), &job_err, &stage_err, line);
            }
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
    }
}

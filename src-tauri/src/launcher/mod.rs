use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::db::{Database, Game, Runner};
use crate::paths::AppPaths;
use crate::runner::{find_executable_in_path, resolve_umu_binary};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemCapabilities {
    pub has_gamemode: bool,
    pub has_mangohud: bool,
    pub has_vulkaninfo: bool,
    pub has_winetricks: bool,
    pub has_umu_system: bool,
    pub has_iso_tools: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchPlan {
    pub program: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub working_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameStatusEvent {
    pub game_id: String,
    pub running: bool,
    pub exit_code: Option<i32>,
    pub error: Option<String>,
}

#[derive(Debug, Default)]
pub struct ProcessTracker {
    running_pids: Mutex<HashMap<String, u32>>,
}

impl ProcessTracker {
    pub fn list_running_ids(&self) -> Vec<String> {
        self.running_pids
            .lock()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default()
    }

    pub fn is_running(&self, game_id: &str) -> bool {
        self.running_pids
            .lock()
            .is_ok_and(|m| m.contains_key(game_id))
    }

    pub fn insert(&self, game_id: String, pid: u32) {
        if let Ok(mut map) = self.running_pids.lock() {
            map.insert(game_id, pid);
        }
    }

    pub fn remove(&self, game_id: &str) -> Option<u32> {
        self.running_pids
            .lock()
            .ok()
            .and_then(|mut map| map.remove(game_id))
    }
}

/// Detects optional Linux gaming utilities installed on the host.
pub fn detect_system_capabilities() -> SystemCapabilities {
    SystemCapabilities {
        has_gamemode: find_executable_in_path("gamemoderun").is_some(),
        has_mangohud: find_executable_in_path("mangohud").is_some(),
        has_vulkaninfo: find_executable_in_path("vulkaninfo").is_some(),
        has_winetricks: find_executable_in_path("winetricks").is_some(),
        has_umu_system: find_executable_in_path("umu-run").is_some(),
        has_iso_tools: crate::installer::iso_handler::has_iso_support(),
    }
}

/// Splits CLI launch arguments supporting single and double quotes.
pub fn split_shell_args(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escape = false;

    for ch in input.chars() {
        if escape {
            current.push(ch);
            escape = false;
            continue;
        }
        match ch {
            '\\' if !in_single => escape = true,
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            c if c.is_whitespace() && !in_single && !in_double => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
}

/// Composes the exact command + environment variables for launching a game via `umu-run`.
pub fn build_launch_command(
    game: &Game,
    runner: &Runner,
    umu_bin: &Path,
    caps: &SystemCapabilities,
) -> LaunchPlan {
    let mut env = BTreeMap::new();
    env.insert("WINEPREFIX".to_string(), game.prefix_path.clone());
    env.insert("PROTONPATH".to_string(), runner.install_path.clone());
    env.insert("GAMEID".to_string(), "umu-0".to_string());
    env.insert("DXVK_STATE_CACHE".to_string(), "1".to_string());

    if game.use_fsr {
        env.insert("WINE_FULLSCREEN_FSR".to_string(), "1".to_string());
    }
    if game.dxvk_async {
        env.insert("DXVK_ASYNC".to_string(), "1".to_string());
    }
    if !game.use_esync {
        env.insert("PROTON_NO_ESYNC".to_string(), "1".to_string());
    }
    if !game.use_fsync {
        env.insert("PROTON_NO_FSYNC".to_string(), "1".to_string());
    }
    if game.use_nvapi {
        env.insert("PROTON_ENABLE_NVAPI".to_string(), "1".to_string());
        env.insert("DXVK_ENABLE_NVAPI".to_string(), "1".to_string());
    }

    if let Ok(serde_json::Value::Object(map)) =
        serde_json::from_str::<serde_json::Value>(&game.custom_env_json)
    {
        for (k, v) in map {
            if let Some(val_str) = v.as_str() {
                env.insert(k, val_str.to_string());
            } else if !v.is_null() {
                env.insert(k, v.to_string());
            }
        }
    }

    let mut chain = Vec::new();
    if game.use_gamemode && caps.has_gamemode {
        chain.push("gamemoderun".to_string());
    }
    if game.use_mangohud && caps.has_mangohud {
        chain.push("mangohud".to_string());
    }
    chain.push(umu_bin.to_string_lossy().to_string());
    chain.push(game.exe_path.clone());
    chain.extend(split_shell_args(&game.launch_args));

    let program = chain.remove(0);

    LaunchPlan {
        program,
        args: chain,
        env,
        working_dir: game.working_dir.clone(),
    }
}

/// Launches a game asynchronously from the GUI, tracking its PID and writing logs.
pub fn launch_game_async(
    app: AppHandle,
    db: &Database,
    paths: &AppPaths,
    tracker: &ProcessTracker,
    game_id: &str,
) -> Result<(), String> {
    if tracker.is_running(game_id) {
        return Err("Game ini sedang berjalan.".to_string());
    }

    let game = db
        .get_game(game_id)?
        .ok_or_else(|| format!("Game '{}' tidak ditemukan", game_id))?;

    if !Path::new(&game.exe_path).exists() {
        return Err(format!("Executable game tidak ditemukan: {}", game.exe_path));
    }

    let runner = db
        .get_runner(&game.runner_id)?
        .or_else(|| db.get_default_runner("ge-proton").ok().flatten())
        .ok_or_else(|| {
            "Runner GE-Proton untuk game ini tidak ditemukan. Pilih runner di Game Settings."
                .to_string()
        })?;

    let umu_bin = resolve_umu_binary(db, paths).ok_or_else(|| {
        "Binary umu-run tidak ditemukan. Unduh UMU-Launcher di Runner Manager.".to_string()
    })?;

    let caps = detect_system_capabilities();
    let plan = build_launch_command(&game, &runner, &umu_bin, &caps);

    db.touch_last_played(game_id, Utc::now().timestamp())?;

    let log_path = paths.logs_dir.join(format!("{}.log", game.id));
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let log_cmd_summary = format!("{} {:?}", plan.program, plan.args);

    let mut cmd = Command::new(&plan.program);
    cmd.args(&plan.args)
        .envs(&plan.env)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if Path::new(&plan.working_dir).is_dir() {
        cmd.current_dir(&plan.working_dir);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Gagal menjalankan '{}': {}", plan.program, e))?;

    let pid = child.id();
    tracker.insert(game.id.clone(), pid);

    let _ = app.emit(
        "game-status",
        GameStatusEvent {
            game_id: game.id.clone(),
            running: true,
            exit_code: None,
            error: None,
        },
    );

    let game_id_owned = game.id.clone();
    let db_path = paths.db_path.clone();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    std::thread::spawn(move || {
        let mut log_file = File::create(&log_path).ok();
        if let Some(ref mut f) = log_file {
            let _ = writeln!(f, "=== ExeForge Launch ===");
            let _ = writeln!(f, "Command: {}", log_cmd_summary);
        }

        let out_t = std::thread::spawn(move || -> Vec<String> {
            let mut lines = Vec::new();
            if let Some(pipe) = stdout {
                for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                    lines.push(line);
                }
            }
            lines
        });
        let err_t = std::thread::spawn(move || -> Vec<String> {
            let mut lines = Vec::new();
            if let Some(pipe) = stderr {
                for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                    lines.push(line);
                }
            }
            lines
        });

        let wait_res = child.wait();
        if let Some(ref mut f) = log_file {
            if let Ok(lines) = out_t.join() {
                for l in lines {
                    let _ = writeln!(f, "[OUT] {}", l);
                }
            }
            if let Ok(lines) = err_t.join() {
                for l in lines {
                    let _ = writeln!(f, "[ERR] {}", l);
                }
            }
        }

        // Remove from state via global app handle manager
        use tauri::Manager;
        if let Some(state) = app.try_state::<crate::AppState>() {
            state.tracker.remove(&game_id_owned);
        }

        if let Ok(db_conn) = Database::open(&db_path) {
            let _ = db_conn.touch_last_played(&game_id_owned, Utc::now().timestamp());
        }

        let (exit_code, error) = match wait_res {
            Ok(status) => (status.code(), None),
            Err(e) => (None, Some(e.to_string())),
        };

        let _ = app.emit(
            "game-status",
            GameStatusEvent {
                game_id: game_id_owned,
                running: false,
                exit_code,
                error,
            },
        );
    });

    Ok(())
}

/// Launches a game synchronously in headless CLI mode (`exeforge --launch <game-id>`).
pub fn launch_game_headless(game_id: &str) -> Result<i32, String> {
    let paths = AppPaths::resolve();
    paths.ensure_dirs()?;
    let db = Database::open(&paths.db_path)?;

    let game = db
        .get_game(game_id)?
        .ok_or_else(|| format!("Game '{}' tidak ditemukan di library ExeForge.", game_id))?;

    let runner = db
        .get_runner(&game.runner_id)?
        .or_else(|| db.get_default_runner("ge-proton").ok().flatten())
        .ok_or_else(|| "Runner GE-Proton tidak ditemukan.".to_string())?;

    let umu_bin = resolve_umu_binary(&db, &paths)
        .ok_or_else(|| "Binary umu-run tidak ditemukan.".to_string())?;

    let caps = detect_system_capabilities();
    let plan = build_launch_command(&game, &runner, &umu_bin, &caps);
    db.touch_last_played(game_id, Utc::now().timestamp())?;

    let mut cmd = Command::new(&plan.program);
    cmd.args(&plan.args).envs(&plan.env);
    if Path::new(&plan.working_dir).is_dir() {
        cmd.current_dir(&plan.working_dir);
    }

    let status = cmd
        .status()
        .map_err(|e| format!("Gagal menjalankan game: {}", e))?;

    Ok(status.code().unwrap_or(0))
}

/// Stops a running game process by sending SIGTERM (on Unix) or terminating via `kill`.
pub fn stop_game_process(tracker: &ProcessTracker, game_id: &str) -> Result<(), String> {
    let pid = tracker
        .remove(game_id)
        .ok_or_else(|| "Game tidak sedang berjalan.".to_string())?;

    #[cfg(unix)]
    {
        let status = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status()
            .map_err(|e| format!("Gagal menghentikan proses {}: {}", pid, e))?;
        if !status.success() {
            let _ = Command::new("kill")
                .args(["-KILL", &pid.to_string()])
                .status();
        }
    }
    #[cfg(not(unix))]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .status();
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn dummy_game() -> Game {
        Game {
            id: "g1".to_string(),
            name: "Celeste".to_string(),
            install_type: "portable".to_string(),
            exe_path: "/games/Celeste/Celeste.exe".to_string(),
            working_dir: "/games/Celeste".to_string(),
            prefix_path: "/home/u/.local/share/exeforge/prefixes/g1".to_string(),
            runner_id: "GE-Proton9-25".to_string(),
            cover_path: None,
            icon_path: None,
            launch_args: "--windowed -lang \"en us\"".to_string(),
            use_gamemode: true,
            use_mangohud: true,
            use_fsr: true,
            dxvk_async: true,
            use_esync: false,
            use_fsync: true,
            use_nvapi: true,
            custom_env_json: "{\"MY_FLAG\":\"abc\"}".to_string(),
            desktop_entry_path: None,
            created_at: 0,
            last_played_at: None,
        }
    }

    fn dummy_runner() -> Runner {
        Runner {
            id: "GE-Proton9-25".to_string(),
            name: "GE-Proton9-25".to_string(),
            kind: "ge-proton".to_string(),
            install_path: "/home/u/.local/share/exeforge/runners/GE-Proton9-25".to_string(),
            is_default: true,
        }
    }

    #[test]
    fn test_build_launch_command_full_optimizations() {
        let game = dummy_game();
        let runner = dummy_runner();
        let caps = SystemCapabilities {
            has_gamemode: true,
            has_mangohud: true,
            has_vulkaninfo: true,
            has_winetricks: true,
            has_umu_system: true,
            has_iso_tools: true,
        };
        let umu = PathBuf::from("/usr/bin/umu-run");
        let plan = build_launch_command(&game, &runner, &umu, &caps);

        assert_eq!(plan.program, "gamemoderun");
        assert_eq!(
            plan.args,
            vec![
                "mangohud",
                "/usr/bin/umu-run",
                "/games/Celeste/Celeste.exe",
                "--windowed",
                "-lang",
                "en us"
            ]
        );
        assert_eq!(plan.env.get("WINEPREFIX").unwrap(), &game.prefix_path);
        assert_eq!(plan.env.get("PROTONPATH").unwrap(), &runner.install_path);
        assert_eq!(plan.env.get("WINE_FULLSCREEN_FSR").unwrap(), "1");
        assert_eq!(plan.env.get("DXVK_STATE_CACHE").unwrap(), "1");
        assert_eq!(plan.env.get("DXVK_ASYNC").unwrap(), "1");
        assert_eq!(plan.env.get("PROTON_NO_ESYNC").unwrap(), "1");
        assert!(!plan.env.contains_key("PROTON_NO_FSYNC"));
        assert_eq!(plan.env.get("PROTON_ENABLE_NVAPI").unwrap(), "1");
        assert_eq!(plan.env.get("MY_FLAG").unwrap(), "abc");
    }

    #[test]
    fn test_build_launch_command_skips_missing_system_wrappers() {
        let game = dummy_game();
        let runner = dummy_runner();
        let caps = SystemCapabilities {
            has_gamemode: false,
            has_mangohud: false,
            has_vulkaninfo: false,
            has_winetricks: false,
            has_umu_system: false,
            has_iso_tools: false,
        };
        let umu = PathBuf::from("/home/u/.local/share/exeforge/runners/umu/umu-run");
        let plan = build_launch_command(&game, &runner, &umu, &caps);

        assert_eq!(plan.program, "/home/u/.local/share/exeforge/runners/umu/umu-run");
        assert_eq!(plan.args[0], "/games/Celeste/Celeste.exe");
    }
}

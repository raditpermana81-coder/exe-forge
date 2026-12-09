use std::fs;
use std::path::{Path, PathBuf};

use crate::db::Game;
use crate::paths::AppPaths;

/// Resolves the stable binary path for desktop shortcuts, preferring `$APPIMAGE`
/// when running inside a mounted Linux AppImage.
pub fn resolve_launcher_exec() -> String {
    if let Ok(appimage) = std::env::var("APPIMAGE") {
        let trimmed = appimage.trim();
        if !trimmed.is_empty() && Path::new(trimmed).exists() {
            return trimmed.to_string();
        }
    }

    std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| "exeforge".to_string())
}

/// Formats a Freedesktop XDG `.desktop` entry string for a game.
pub fn format_desktop_entry(game: &Game, exec_binary: &str) -> String {
    let safe_name = game
        .name
        .replace(['\r', '\n'], " ")
        .trim()
        .to_string();

    let quoted_exec = if exec_binary.contains(' ') {
        format!("\"{}\"", exec_binary.replace('"', "\\\""))
    } else {
        exec_binary.to_string()
    };

    let icon = game
        .icon_path
        .as_deref()
        .filter(|p| !p.trim().is_empty())
        .or_else(|| {
            game.cover_path
                .as_deref()
                .filter(|p| !p.trim().is_empty())
        })
        .unwrap_or("applications-games");

    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name={name}\n\
         Comment=Jalankan {name} melalui ExeForge (GE-Proton + UMU)\n\
         Exec={exec} --launch {id}\n\
         Icon={icon}\n\
         Categories=Game;\n\
         Terminal=false\n\
         StartupNotify=true\n",
        name = safe_name,
        exec = quoted_exec,
        id = game.id,
        icon = icon,
    )
}

/// Creates or updates `~/.local/share/applications/exeforge-<game-id>.desktop`.
pub fn create_desktop_entry(game: &Game, paths: &AppPaths) -> Result<PathBuf, String> {
    fs::create_dir_all(&paths.applications_dir)
        .map_err(|e| format!("Gagal membuat folder applications: {}", e))?;

    let entry_path = paths
        .applications_dir
        .join(format!("exeforge-{}.desktop", game.id));
    let exec_bin = resolve_launcher_exec();
    let content = format_desktop_entry(game, &exec_bin);

    fs::write(&entry_path, content)
        .map_err(|e| format!("Gagal menulis file .desktop: {}", e))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(&entry_path) {
            let mut perms = meta.permissions();
            perms.set_mode(0o755);
            let _ = fs::set_permissions(&entry_path, perms);
        }
    }

    Ok(entry_path)
}

pub fn remove_desktop_entry(entry_path: &str) -> Result<(), String> {
    let path = Path::new(entry_path);
    if path.exists() {
        fs::remove_file(path).map_err(|e| format!("Gagal menghapus shortcut .desktop: {}", e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_game() -> Game {
        Game {
            id: "hollow-123".to_string(),
            name: "Hollow Knight".to_string(),
            install_type: "installer".to_string(),
            exe_path: "/games/hk.exe".to_string(),
            working_dir: "/games".to_string(),
            prefix_path: "/prefixes/hollow-123".to_string(),
            runner_id: "GE-Proton9-25".to_string(),
            cover_path: None,
            icon_path: Some("/home/user/.local/share/exeforge/icons/hollow-123.png".to_string()),
            launch_args: String::new(),
            use_gamemode: true,
            use_mangohud: false,
            use_fsr: true,
            dxvk_async: false,
            use_esync: true,
            use_fsync: true,
            use_nvapi: false,
            boost_profile: "balanced".to_string(),
            fps_limit: 0,
            cpu_limit: 0,
            low_vram_mode: false,
            custom_env_json: "{}".to_string(),
            dll_overrides_json: "{}".to_string(),
            auto_install_deps: true,
            desktop_entry_path: None,
            created_at: 0,
            last_played_at: None,
        }
    }

    #[test]
    fn test_format_desktop_entry_valid_xdg() {
        let game = sample_game();
        let entry = format_desktop_entry(&game, "/home/user/Apps/ExeForge App.AppImage");
        assert!(entry.starts_with("[Desktop Entry]\n"));
        assert!(entry.contains("Type=Application\n"));
        assert!(entry.contains("Name=Hollow Knight\n"));
        assert!(entry.contains("Exec=\"/home/user/Apps/ExeForge App.AppImage\" --launch hollow-123\n"));
        assert!(entry.contains("Icon=/home/user/.local/share/exeforge/icons/hollow-123.png\n"));
        assert!(entry.contains("Categories=Game;\n"));
        assert!(entry.contains("Terminal=false\n"));
    }

    #[test]
    fn test_create_and_remove_desktop_entry_file() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_dir(tmp.path());
        let game = sample_game();
        let path = create_desktop_entry(&game, &paths).expect("create desktop entry");
        assert!(path.exists());
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("--launch hollow-123"));

        remove_desktop_entry(&path.to_string_lossy()).expect("remove desktop entry");
        assert!(!path.exists());
    }
}

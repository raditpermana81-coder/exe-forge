use std::fs;
use std::path::{Path, PathBuf};

/// Resolves and manages ExeForge's XDG data directories on Linux
/// (defaulting to `~/.local/share/exeforge`).
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub base_dir: PathBuf,
    pub db_path: PathBuf,
    pub prefixes_dir: PathBuf,
    pub runners_dir: PathBuf,
    pub covers_dir: PathBuf,
    pub icons_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub tmp_dir: PathBuf,
    pub applications_dir: PathBuf,
}

impl AppPaths {
    /// Builds paths under `$XDG_DATA_HOME/exeforge` (or `~/.local/share/exeforge`).
    pub fn resolve() -> Self {
        let local_data = dirs::data_local_dir().unwrap_or_else(|| {
            dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".local")
                .join("share")
        });
        Self::from_data_dir(&local_data)
    }

    pub fn from_data_dir(local_data: &Path) -> Self {
        let base_dir = local_data.join("exeforge");
        Self {
            db_path: base_dir.join("library.db"),
            prefixes_dir: base_dir.join("prefixes"),
            runners_dir: base_dir.join("runners"),
            covers_dir: base_dir.join("covers"),
            icons_dir: base_dir.join("icons"),
            logs_dir: base_dir.join("logs"),
            tmp_dir: base_dir.join("tmp"),
            applications_dir: local_data.join("applications"),
            base_dir,
        }
    }

    /// Creates all required ExeForge data directories if they do not exist.
    pub fn ensure_dirs(&self) -> Result<(), String> {
        let dirs_to_create = [
            &self.base_dir,
            &self.prefixes_dir,
            &self.runners_dir,
            &self.covers_dir,
            &self.icons_dir,
            &self.logs_dir,
            &self.tmp_dir,
            &self.applications_dir,
        ];
        for dir in dirs_to_create {
            fs::create_dir_all(dir).map_err(|e| {
                format!("Gagal membuat direktori '{}': {}", dir.display(), e)
            })?;
        }
        Ok(())
    }
}

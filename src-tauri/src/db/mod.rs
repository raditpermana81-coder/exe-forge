use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub install_type: String, // "installer" | "portable"
    pub exe_path: String,
    pub working_dir: String,
    pub prefix_path: String,
    pub runner_id: String,
    pub cover_path: Option<String>,
    pub icon_path: Option<String>,
    pub launch_args: String,
    pub use_gamemode: bool,
    pub use_mangohud: bool,
    pub use_fsr: bool,
    pub dxvk_async: bool,
    pub use_esync: bool,
    pub use_fsync: bool,
    pub use_nvapi: bool,
    pub boost_profile: String, // "stock" | "balanced" | "ultra"
    pub fps_limit: u32,
    pub cpu_limit: u32,
    pub low_vram_mode: bool,
    pub custom_env_json: String,
    #[serde(default = "default_json_obj")]
    pub dll_overrides_json: String,
    #[serde(default = "default_true")]
    pub auto_install_deps: bool,
    pub desktop_entry_path: Option<String>,
    pub created_at: i64,
    pub last_played_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameSettingsUpdate {
    pub id: String,
    pub name: String,
    pub exe_path: String,
    pub working_dir: String,
    pub runner_id: String,
    pub launch_args: String,
    pub use_gamemode: bool,
    pub use_mangohud: bool,
    pub use_fsr: bool,
    pub dxvk_async: bool,
    pub use_esync: bool,
    pub use_fsync: bool,
    pub use_nvapi: bool,
    #[serde(default = "default_boost_profile")]
    pub boost_profile: String,
    #[serde(default)]
    pub fps_limit: u32,
    #[serde(default)]
    pub cpu_limit: u32,
    #[serde(default)]
    pub low_vram_mode: bool,
    pub custom_env_json: String,
    #[serde(default = "default_json_obj")]
    pub dll_overrides_json: String,
    #[serde(default = "default_true")]
    pub auto_install_deps: bool,
}

fn default_boost_profile() -> String {
    "balanced".to_string()
}

fn default_json_obj() -> String {
    "{}".to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Runner {
    pub id: String,
    pub name: String,
    pub kind: String, // "ge-proton" | "umu"
    pub install_path: String,
    pub is_default: bool,
    #[serde(default)]
    pub is_managed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub steamgriddb_api_key: String,
    pub auto_bootstrap_runners: bool,
    pub auto_desktop_shortcut: bool,
    pub default_gamemode: bool,
    pub default_mangohud: bool,
    pub default_fsr: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            steamgriddb_api_key: String::new(),
            auto_bootstrap_runners: true,
            auto_desktop_shortcut: true,
            default_gamemode: true,
            default_mangohud: false,
            default_fsr: true,
        }
    }
}

pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Gagal membuat folder database: {}", e))?;
        }
        let conn =
            Connection::open(path).map_err(|e| format!("Gagal membuka database SQLite: {}", e))?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init_schema()?;
        Ok(db)
    }

    #[allow(dead_code)]
    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory()
            .map_err(|e| format!("Gagal membuka SQLite in-memory: {}", e))?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS games (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                install_type TEXT NOT NULL,
                exe_path TEXT NOT NULL,
                working_dir TEXT NOT NULL,
                prefix_path TEXT NOT NULL,
                runner_id TEXT NOT NULL,
                cover_path TEXT,
                icon_path TEXT,
                launch_args TEXT DEFAULT '',
                use_gamemode INTEGER DEFAULT 1,
                use_mangohud INTEGER DEFAULT 0,
                use_fsr INTEGER DEFAULT 1,
                dxvk_async INTEGER DEFAULT 0,
                use_esync INTEGER DEFAULT 1,
                use_fsync INTEGER DEFAULT 1,
                use_nvapi INTEGER DEFAULT 0,
                boost_profile TEXT DEFAULT 'balanced',
                fps_limit INTEGER DEFAULT 0,
                cpu_limit INTEGER DEFAULT 0,
                low_vram_mode INTEGER DEFAULT 0,
                custom_env_json TEXT DEFAULT '{}',
                dll_overrides_json TEXT DEFAULT '{}',
                auto_install_deps INTEGER DEFAULT 1,
                desktop_entry_path TEXT,
                created_at INTEGER NOT NULL,
                last_played_at INTEGER
            );

            CREATE TABLE IF NOT EXISTS runners (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                kind TEXT NOT NULL,
                install_path TEXT NOT NULL,
                is_default INTEGER DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            ",
        )
        .map_err(|e| format!("Gagal inisialisasi skema database: {}", e))?;

        // Ensure forward compatibility if an older DB file existed without new toggle columns
        for alter in [
            "ALTER TABLE games ADD COLUMN use_esync INTEGER DEFAULT 1",
            "ALTER TABLE games ADD COLUMN use_fsync INTEGER DEFAULT 1",
            "ALTER TABLE games ADD COLUMN use_nvapi INTEGER DEFAULT 0",
            "ALTER TABLE games ADD COLUMN boost_profile TEXT DEFAULT 'balanced'",
            "ALTER TABLE games ADD COLUMN fps_limit INTEGER DEFAULT 0",
            "ALTER TABLE games ADD COLUMN cpu_limit INTEGER DEFAULT 0",
            "ALTER TABLE games ADD COLUMN low_vram_mode INTEGER DEFAULT 0",
            "ALTER TABLE games ADD COLUMN dll_overrides_json TEXT DEFAULT '{}'",
            "ALTER TABLE games ADD COLUMN auto_install_deps INTEGER DEFAULT 1",
        ] {
            let _ = conn.execute(alter, []);
        }

        Ok(())
    }

    fn row_to_game(row: &rusqlite::Row<'_>) -> rusqlite::Result<Game> {
        Ok(Game {
            id: row.get(0)?,
            name: row.get(1)?,
            install_type: row.get(2)?,
            exe_path: row.get(3)?,
            working_dir: row.get(4)?,
            prefix_path: row.get(5)?,
            runner_id: row.get(6)?,
            cover_path: row.get(7)?,
            icon_path: row.get(8)?,
            launch_args: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
            use_gamemode: row.get::<_, i64>(10)? != 0,
            use_mangohud: row.get::<_, i64>(11)? != 0,
            use_fsr: row.get::<_, i64>(12)? != 0,
            dxvk_async: row.get::<_, i64>(13)? != 0,
            use_esync: row.get::<_, i64>(14)? != 0,
            use_fsync: row.get::<_, i64>(15)? != 0,
            use_nvapi: row.get::<_, i64>(16)? != 0,
            boost_profile: row
                .get::<_, Option<String>>(17)?
                .filter(|s| matches!(s.as_str(), "stock" | "balanced" | "ultra"))
                .unwrap_or_else(|| "balanced".to_string()),
            fps_limit: row.get::<_, Option<i64>>(18)?.unwrap_or(0).max(0) as u32,
            cpu_limit: row.get::<_, Option<i64>>(19)?.unwrap_or(0).max(0) as u32,
            low_vram_mode: row.get::<_, Option<i64>>(20)?.unwrap_or(0) != 0,
            custom_env_json: row
                .get::<_, Option<String>>(21)?
                .unwrap_or_else(|| "{}".to_string()),
            dll_overrides_json: row
                .get::<_, Option<String>>(22)?
                .unwrap_or_else(|| "{}".to_string()),
            auto_install_deps: row.get::<_, Option<i64>>(23)?.unwrap_or(1) != 0,
            desktop_entry_path: row.get(24)?,
            created_at: row.get(25)?,
            last_played_at: row.get(26)?,
        })
    }

    pub fn list_games(&self) -> Result<Vec<Game>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, install_type, exe_path, working_dir, prefix_path, runner_id,
                        cover_path, icon_path, launch_args, use_gamemode, use_mangohud,
                        use_fsr, dxvk_async, use_esync, use_fsync, use_nvapi,
                        boost_profile, fps_limit, cpu_limit, low_vram_mode,
                        custom_env_json, dll_overrides_json, auto_install_deps,
                        desktop_entry_path, created_at, last_played_at
                 FROM games
                 ORDER BY COALESCE(last_played_at, created_at) DESC",
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map([], Self::row_to_game)
            .map_err(|e| e.to_string())?;

        let mut games = Vec::new();
        for item in rows {
            games.push(item.map_err(|e| e.to_string())?);
        }
        Ok(games)
    }

    pub fn get_game(&self, id: &str) -> Result<Option<Game>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT id, name, install_type, exe_path, working_dir, prefix_path, runner_id,
                    cover_path, icon_path, launch_args, use_gamemode, use_mangohud,
                    use_fsr, dxvk_async, use_esync, use_fsync, use_nvapi,
                    boost_profile, fps_limit, cpu_limit, low_vram_mode,
                    custom_env_json, dll_overrides_json, auto_install_deps,
                    desktop_entry_path, created_at, last_played_at
             FROM games WHERE id = ?1",
            params![id],
            Self::row_to_game,
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn insert_game(&self, game: &Game) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let boost_profile = match game.boost_profile.as_str() {
            "stock" | "balanced" | "ultra" => game.boost_profile.as_str(),
            _ => "balanced",
        };
        conn.execute(
            "INSERT INTO games (
                id, name, install_type, exe_path, working_dir, prefix_path, runner_id,
                cover_path, icon_path, launch_args, use_gamemode, use_mangohud,
                use_fsr, dxvk_async, use_esync, use_fsync, use_nvapi,
                boost_profile, fps_limit, cpu_limit, low_vram_mode,
                custom_env_json, dll_overrides_json, auto_install_deps,
                desktop_entry_path, created_at, last_played_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                ?8, ?9, ?10, ?11, ?12,
                ?13, ?14, ?15, ?16, ?17,
                ?18, ?19, ?20, ?21,
                ?22, ?23, ?24,
                ?25, ?26, ?27
            )",
            params![
                game.id,
                game.name,
                game.install_type,
                game.exe_path,
                game.working_dir,
                game.prefix_path,
                game.runner_id,
                game.cover_path,
                game.icon_path,
                game.launch_args,
                i64::from(game.use_gamemode),
                i64::from(game.use_mangohud),
                i64::from(game.use_fsr),
                i64::from(game.dxvk_async),
                i64::from(game.use_esync),
                i64::from(game.use_fsync),
                i64::from(game.use_nvapi),
                boost_profile,
                i64::from(game.fps_limit),
                i64::from(game.cpu_limit),
                i64::from(game.low_vram_mode),
                game.custom_env_json,
                game.dll_overrides_json,
                i64::from(game.auto_install_deps),
                game.desktop_entry_path,
                game.created_at,
                game.last_played_at
            ],
        )
        .map_err(|e| format!("Gagal menyimpan game: {}", e))?;
        Ok(())
    }

    pub fn update_game_settings(&self, update: &GameSettingsUpdate) -> Result<Game, String> {
        let boost_profile = match update.boost_profile.as_str() {
            "stock" | "balanced" | "ultra" => update.boost_profile.as_str(),
            _ => "balanced",
        };
        let normalized_env = if update.custom_env_json.trim().is_empty() {
            "{}".to_string()
        } else {
            let parsed: serde_json::Value = serde_json::from_str(&update.custom_env_json)
                .map_err(|_| "Format Variabel Environment (JSON) tidak valid.".to_string())?;
            if !parsed.is_object() {
                return Err(
                    "Format Variabel Environment harus berupa objek JSON, mis. {\"KEY\":\"VALUE\"}."
                        .to_string(),
                );
            }
            update.custom_env_json.clone()
        };
        let normalized_dll_overrides = if update.dll_overrides_json.trim().is_empty() {
            "{}".to_string()
        } else {
            let parsed: serde_json::Value = serde_json::from_str(&update.dll_overrides_json)
                .map_err(|_| "Format konfigurasi DLL overrides tidak valid.".to_string())?;
            if !parsed.is_object() {
                return Err("Konfigurasi DLL overrides harus berupa objek JSON.".to_string());
            }
            update.dll_overrides_json.clone()
        };
        {
            let conn = self.conn.lock().map_err(|e| e.to_string())?;
            conn.execute(
                "UPDATE games SET
                    name = ?2,
                    exe_path = ?3,
                    working_dir = ?4,
                    runner_id = ?5,
                    launch_args = ?6,
                    use_gamemode = ?7,
                    use_mangohud = ?8,
                    use_fsr = ?9,
                    dxvk_async = ?10,
                    use_esync = ?11,
                    use_fsync = ?12,
                    use_nvapi = ?13,
                    boost_profile = ?14,
                    fps_limit = ?15,
                    cpu_limit = ?16,
                    low_vram_mode = ?17,
                    custom_env_json = ?18,
                    dll_overrides_json = ?19,
                    auto_install_deps = ?20
                 WHERE id = ?1",
                params![
                    update.id,
                    update.name,
                    update.exe_path,
                    update.working_dir,
                    update.runner_id,
                    update.launch_args,
                    i64::from(update.use_gamemode),
                    i64::from(update.use_mangohud),
                    i64::from(update.use_fsr),
                    i64::from(update.dxvk_async),
                    i64::from(update.use_esync),
                    i64::from(update.use_fsync),
                    i64::from(update.use_nvapi),
                    boost_profile,
                    i64::from(update.fps_limit),
                    i64::from(update.cpu_limit),
                    i64::from(update.low_vram_mode),
                    normalized_env,
                    normalized_dll_overrides,
                    i64::from(update.auto_install_deps),
                ],
            )
            .map_err(|e| format!("Gagal mengupdate pengaturan game: {}", e))?;
        }
        self.get_game(&update.id)?
            .ok_or_else(|| format!("Game '{}' tidak ditemukan", update.id))
    }

    pub fn update_game_media(
        &self,
        id: &str,
        cover_path: Option<&str>,
        icon_path: Option<&str>,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE games SET cover_path = COALESCE(?2, cover_path), icon_path = COALESCE(?3, icon_path) WHERE id = ?1",
            params![id, cover_path, icon_path],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn update_desktop_entry_path(
        &self,
        id: &str,
        desktop_entry_path: Option<&str>,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE games SET desktop_entry_path = ?2 WHERE id = ?1",
            params![id, desktop_entry_path],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn touch_last_played(&self, id: &str, timestamp: i64) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE games SET last_played_at = ?2 WHERE id = ?1",
            params![id, timestamp],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_game(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM games WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_runners(&self) -> Result<Vec<Runner>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, kind, install_path, is_default
                 FROM runners
                 ORDER BY kind ASC, is_default DESC, name DESC",
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map([], |row| {
                Ok(Runner {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    kind: row.get(2)?,
                    install_path: row.get(3)?,
                    is_default: row.get::<_, i64>(4)? != 0,
                    is_managed: false,
                })
            })
            .map_err(|e| e.to_string())?;

        let mut runners = Vec::new();
        for item in rows {
            runners.push(item.map_err(|e| e.to_string())?);
        }
        Ok(runners)
    }

    pub fn get_runner(&self, id: &str) -> Result<Option<Runner>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT id, name, kind, install_path, is_default FROM runners WHERE id = ?1",
            params![id],
            |row| {
                Ok(Runner {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    kind: row.get(2)?,
                    install_path: row.get(3)?,
                    is_default: row.get::<_, i64>(4)? != 0,
                    is_managed: false,
                })
            },
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn get_default_runner(&self, kind: &str) -> Result<Option<Runner>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT id, name, kind, install_path, is_default
             FROM runners WHERE kind = ?1
             ORDER BY is_default DESC, name DESC
             LIMIT 1",
            params![kind],
            |row| {
                Ok(Runner {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    kind: row.get(2)?,
                    install_path: row.get(3)?,
                    is_default: row.get::<_, i64>(4)? != 0,
                    is_managed: false,
                })
            },
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn upsert_runner(&self, runner: &Runner) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        if runner.is_default {
            conn.execute(
                "UPDATE runners SET is_default = 0 WHERE kind = ?1",
                params![runner.kind],
            )
            .map_err(|e| e.to_string())?;
        }
        conn.execute(
            "INSERT INTO runners (id, name, kind, install_path, is_default)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               kind = excluded.kind,
               install_path = excluded.install_path,
               is_default = excluded.is_default",
            params![
                runner.id,
                runner.name,
                runner.kind,
                runner.install_path,
                i64::from(runner.is_default)
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_default_runner(&self, id: &str) -> Result<(), String> {
        let runner = self
            .get_runner(id)?
            .ok_or_else(|| format!("Runner '{}' tidak ditemukan", id))?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE runners SET is_default = 0 WHERE kind = ?1",
            params![runner.kind],
        )
        .map_err(|e| e.to_string())?;
        conn.execute("UPDATE runners SET is_default = 1 WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_runner(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM runners WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_settings(&self) -> Result<AppSettings, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut settings = AppSettings::default();
        let mut stmt = conn
            .prepare("SELECT key, value FROM settings")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;

        for pair in rows {
            let (k, v) = pair.map_err(|e| e.to_string())?;
            match k.as_str() {
                "steamgriddb_api_key" => settings.steamgriddb_api_key = v,
                "auto_bootstrap_runners" => settings.auto_bootstrap_runners = v == "true",
                "auto_desktop_shortcut" => settings.auto_desktop_shortcut = v == "true",
                "default_gamemode" => settings.default_gamemode = v == "true",
                "default_mangohud" => settings.default_mangohud = v == "true",
                "default_fsr" => settings.default_fsr = v == "true",
                _ => {}
            }
        }
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let pairs = [
            ("steamgriddb_api_key", settings.steamgriddb_api_key.as_str()),
            (
                "auto_bootstrap_runners",
                if settings.auto_bootstrap_runners {
                    "true"
                } else {
                    "false"
                },
            ),
            (
                "auto_desktop_shortcut",
                if settings.auto_desktop_shortcut {
                    "true"
                } else {
                    "false"
                },
            ),
            (
                "default_gamemode",
                if settings.default_gamemode {
                    "true"
                } else {
                    "false"
                },
            ),
            (
                "default_mangohud",
                if settings.default_mangohud {
                    "true"
                } else {
                    "false"
                },
            ),
            (
                "default_fsr",
                if settings.default_fsr {
                    "true"
                } else {
                    "false"
                },
            ),
        ];
        for (k, v) in pairs {
            conn.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![k, v],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_game(id: &str) -> Game {
        Game {
            id: id.to_string(),
            name: "Hollow Knight".to_string(),
            install_type: "installer".to_string(),
            exe_path: "/home/user/.local/share/exeforge/prefixes/1/drive_c/Games/Hollow Knight/hollow_knight.exe".to_string(),
            working_dir: "/home/user/.local/share/exeforge/prefixes/1/drive_c/Games/Hollow Knight".to_string(),
            prefix_path: "/home/user/.local/share/exeforge/prefixes/1".to_string(),
            runner_id: "GE-Proton9-25".to_string(),
            cover_path: None,
            icon_path: None,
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
            created_at: 1_700_000_000,
            last_played_at: None,
        }
    }

    #[test]
    fn test_games_crud() {
        let db = Database::open_in_memory().expect("in-memory db");
        let game = sample_game("game-1");
        db.insert_game(&game).expect("insert");

        let list = db.list_games().expect("list");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Hollow Knight");
        assert!(list[0].use_gamemode);
        assert!(!list[0].use_mangohud);

        let updated = db
            .update_game_settings(&GameSettingsUpdate {
                id: "game-1".to_string(),
                name: "Hollow Knight: Voidheart".to_string(),
                exe_path: game.exe_path.clone(),
                working_dir: game.working_dir.clone(),
                runner_id: "GE-Proton9-27".to_string(),
                launch_args: "-fullscreen".to_string(),
                use_gamemode: false,
                use_mangohud: true,
                use_fsr: true,
                dxvk_async: true,
                use_esync: true,
                use_fsync: false,
                use_nvapi: true,
                boost_profile: "ultra".to_string(),
                fps_limit: 60,
                cpu_limit: 16,
                low_vram_mode: true,
                custom_env_json: "{\"WINEDLLOVERRIDES\":\"winhttp=n,b\"}".to_string(),
                dll_overrides_json: "{\"disabled\":[\"version\"]}".to_string(),
                auto_install_deps: false,
            })
            .expect("update");

        assert_eq!(updated.name, "Hollow Knight: Voidheart");
        assert!(updated.use_mangohud);
        assert!(updated.dxvk_async);
        assert!(updated.use_nvapi);
        assert!(!updated.use_fsync);
        assert_eq!(updated.boost_profile, "ultra");
        assert_eq!(updated.fps_limit, 60);
        assert_eq!(updated.cpu_limit, 16);
        assert!(updated.low_vram_mode);
        assert_eq!(updated.dll_overrides_json, "{\"disabled\":[\"version\"]}");
        assert!(!updated.auto_install_deps);

        db.touch_last_played("game-1", 1_700_000_999).expect("touch");
        let fetched = db.get_game("game-1").expect("get").expect("exists");
        assert_eq!(fetched.last_played_at, Some(1_700_000_999));

        db.delete_game("game-1").expect("delete");
        assert!(db.get_game("game-1").expect("get after delete").is_none());
    }

    #[test]
    fn test_runners_and_settings_crud() {
        let db = Database::open_in_memory().expect("in-memory db");

        let r1 = Runner {
            id: "GE-Proton9-25".to_string(),
            name: "GE-Proton9-25".to_string(),
            kind: "ge-proton".to_string(),
            install_path: "/runners/GE-Proton9-25".to_string(),
            is_default: true,
            is_managed: true,
        };
        let r2 = Runner {
            id: "GE-Proton9-27".to_string(),
            name: "GE-Proton9-27".to_string(),
            kind: "ge-proton".to_string(),
            install_path: "/runners/GE-Proton9-27".to_string(),
            is_default: false,
            is_managed: true,
        };
        db.upsert_runner(&r1).expect("insert r1");
        db.upsert_runner(&r2).expect("insert r2");
        assert_eq!(
            db.get_default_runner("ge-proton").unwrap().unwrap().id,
            "GE-Proton9-25"
        );

        db.set_default_runner("GE-Proton9-27").expect("set default");
        assert_eq!(
            db.get_default_runner("ge-proton").unwrap().unwrap().id,
            "GE-Proton9-27"
        );

        let mut settings = db.get_settings().expect("default settings");
        assert!(settings.auto_bootstrap_runners);
        settings.steamgriddb_api_key = "test-key-123".to_string();
        settings.default_mangohud = true;
        db.save_settings(&settings).expect("save settings");

        let loaded = db.get_settings().expect("reload settings");
        assert_eq!(loaded.steamgriddb_api_key, "test-key-123");
        assert!(loaded.default_mangohud);
    }

    #[test]
    fn test_legacy_schema_migration() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("legacy.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE games (
                    id TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    install_type TEXT NOT NULL,
                    exe_path TEXT NOT NULL,
                    working_dir TEXT NOT NULL,
                    prefix_path TEXT NOT NULL,
                    runner_id TEXT NOT NULL,
                    cover_path TEXT,
                    icon_path TEXT,
                    launch_args TEXT DEFAULT '',
                    use_gamemode INTEGER DEFAULT 1,
                    use_mangohud INTEGER DEFAULT 0,
                    use_fsr INTEGER DEFAULT 1,
                    dxvk_async INTEGER DEFAULT 0,
                    use_esync INTEGER DEFAULT 1,
                    use_fsync INTEGER DEFAULT 1,
                    use_nvapi INTEGER DEFAULT 0,
                    custom_env_json TEXT DEFAULT '{}',
                    desktop_entry_path TEXT,
                    created_at INTEGER NOT NULL,
                    last_played_at INTEGER
                );
                INSERT INTO games (id, name, install_type, exe_path, working_dir, prefix_path, runner_id, created_at)
                VALUES ('fc27', 'EA SPORTS FC 27', 'portable', '/games/FC27.exe', '/games', '/pfx/fc27', 'proton-cachyos-slr', 1700000000);",
            )
            .unwrap();
        }

        let db = Database::open(&db_path).expect("migrate legacy db");
        let game = db.get_game("fc27").unwrap().expect("legacy game exists");
        assert_eq!(game.name, "EA SPORTS FC 27");
        assert_eq!(game.boost_profile, "balanced");
        assert_eq!(game.fps_limit, 0);
        assert_eq!(game.cpu_limit, 0);
        assert!(!game.low_vram_mode);
        assert_eq!(game.dll_overrides_json, "{}");
        assert!(game.auto_install_deps);
    }

    #[test]
    fn test_update_game_settings_rejects_invalid_or_non_object_env_json() {
        let db = Database::open_in_memory().unwrap();
        let game = sample_game("env-check");
        db.insert_game(&game).unwrap();

        let make_update = |json: &str| GameSettingsUpdate {
            id: game.id.clone(),
            name: game.name.clone(),
            exe_path: game.exe_path.clone(),
            working_dir: game.working_dir.clone(),
            runner_id: game.runner_id.clone(),
            launch_args: game.launch_args.clone(),
            use_gamemode: true,
            use_mangohud: false,
            use_fsr: false,
            dxvk_async: false,
            use_esync: true,
            use_fsync: true,
            use_nvapi: false,
            boost_profile: "ultra".to_string(),
            fps_limit: 0,
            cpu_limit: 0,
            low_vram_mode: false,
            custom_env_json: json.to_string(),
            dll_overrides_json: "{}".to_string(),
            auto_install_deps: true,
        };

        assert!(db.update_game_settings(&make_update("[1,2,3]")).is_err());
        assert!(db.update_game_settings(&make_update("\"string\"")).is_err());
        assert!(db.update_game_settings(&make_update("{bad")).is_err());

        // Empty string normalizes cleanly to "{}"
        let ok = db.update_game_settings(&make_update("   ")).unwrap();
        assert_eq!(ok.custom_env_json, "{}");
    }
}

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExeCandidate {
    pub path: String,
    pub file_name: String,
    pub relative_path: String,
    pub size_bytes: u64,
    pub score: i32,
    pub reason: String,
}

const IGNORED_FILE_KEYWORDS: &[&str] = &[
    "unins",
    "uninstall",
    "redist",
    "vcredist",
    "vc_redist",
    "dxsetup",
    "dxwebsetup",
    "directx",
    "ueprereq",
    "crashhandler",
    "crashreporter",
    "crashpad",
    "unitycrashhandler",
    "easyanticheat",
    "battleye",
    "openal",
    "oalinst",
    "physx",
    "dotnet",
    "ndp",
    "7za",
    "7z",
    "setup",
    "autorun",
    "register",
    "activation",
    "helper",
    "updater",
    "launcher_helper",
    "webview2",
    "browser",
    "subprocess",
];

const IGNORED_SYSTEM_NAMES: &[&str] = &[
    "cmd.exe",
    "regedit.exe",
    "rundll32.exe",
    "msiexec.exe",
    "explorer.exe",
    "winebrowser.exe",
    "conhost.exe",
    "services.exe",
    "svchost.exe",
    "rpcss.exe",
    "winedevice.exe",
    "plugplay.exe",
    "start.exe",
    "control.exe",
    "notepad.exe",
    "regsvr32.exe",
    "taskmgr.exe",
    "winemenubuilder.exe",
];

const PENALIZED_DIR_TOKENS: &[&str] = &[
    "/windows/",
    "/_commonredist/",
    "/commonredist/",
    "/redist/",
    "/redistributables/",
    "/directx/",
    "/support/",
    "/installers/",
    "/prereq/",
    "/temp/",
    "/appdata/local/temp/",
    "/common files/",
];

/// Collects all `.exe` files under `drive_c` (case-insensitive extension).
pub fn snapshot_exes(drive_c: &Path) -> HashSet<PathBuf> {
    let mut set = HashSet::new();
    if !drive_c.exists() {
        return set;
    }

    for entry in WalkDir::new(drive_c).follow_links(false).into_iter().flatten() {
        if entry.file_type().is_file() {
            let path = entry.path();
            if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
            {
                set.insert(path.to_path_buf());
            }
        }
    }

    set
}

/// Computes newly created `.exe` files (`after - before`), filters obvious helpers/uninstallers,
/// and ranks candidates from most likely main game executable to least likely.
pub fn diff_and_rank_exes(
    drive_c: &Path,
    before: &HashSet<PathBuf>,
    after: &HashSet<PathBuf>,
    game_hint: Option<&str>,
) -> Vec<ExeCandidate> {
    let hint_tokens: Vec<String> = game_hint
        .unwrap_or_default()
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() >= 3)
        .map(|s| s.to_string())
        .collect();

    let mut candidates: Vec<ExeCandidate> = after
        .difference(before)
        .filter_map(|path| score_candidate(drive_c, path, &hint_tokens))
        .collect();

    candidates.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| b.size_bytes.cmp(&a.size_bytes))
            .then_with(|| a.relative_path.len().cmp(&b.relative_path.len()))
    });

    candidates
}

fn score_candidate(
    drive_c: &Path,
    path: &Path,
    hint_tokens: &[String],
) -> Option<ExeCandidate> {
    let file_name = path.file_name()?.to_string_lossy().to_string();
    let lower_name = file_name.to_lowercase();

    if IGNORED_SYSTEM_NAMES.iter().any(|sys| lower_name == *sys) {
        return None;
    }

    let rel = path
        .strip_prefix(drive_c)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/");
    let lower_rel = format!("/{}", rel.to_lowercase());

    // Skip Windows system directory executables entirely unless nothing else exists
    if lower_rel.starts_with("/windows/") {
        return None;
    }

    let size_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let mut score: i32 = 20;
    let mut reasons = Vec::new();

    // Filter / penalize obvious non-game binaries
    if IGNORED_FILE_KEYWORDS.iter().any(|kw| lower_name.contains(kw)) {
        score -= 120;
        reasons.push("helper/uninstaller");
    }

    if PENALIZED_DIR_TOKENS
        .iter()
        .any(|dir| lower_rel.contains(dir))
    {
        score -= 90;
        reasons.push("folder redist/temp");
    }

    // Reward standard game installation roots
    if lower_rel.starts_with("/program files/")
        || lower_rel.starts_with("/program files (x86)/")
        || lower_rel.starts_with("/games/")
        || lower_rel.starts_with("/gog games/")
    {
        score += 35;
        reasons.push("folder game standar");
    }

    // Reward shallow directory depth within game folder
    let depth = rel.split('/').count();
    if depth <= 3 {
        score += 20;
    } else if depth == 4 {
        score += 10;
    } else if depth >= 6 {
        score -= 15;
    }

    // Reward meaningful executable sizes
    if size_bytes >= 10 * 1024 * 1024 {
        score += 25;
        reasons.push("binary besar");
    } else if size_bytes >= 1024 * 1024 {
        score += 15;
    } else if size_bytes > 0 && size_bytes < 150 * 1024 {
        score -= 15;
    }

    // Unreal Engine shipping binary heuristic (*-Win64-Shipping.exe)
    if lower_name.contains("shipping") {
        score += 25;
        reasons.push("shipping binary");
    }

    // Match against installer/game name tokens
    let stem = lower_name.strip_suffix(".exe").unwrap_or(&lower_name);
    let matched_tokens = hint_tokens
        .iter()
        .filter(|tok| stem.contains(tok.as_str()) || lower_rel.contains(tok.as_str()))
        .count();
    if matched_tokens > 0 {
        score += (matched_tokens as i32 * 25).min(60);
        reasons.push("cocok nama game");
    }

    Some(ExeCandidate {
        path: path.to_string_lossy().to_string(),
        file_name,
        relative_path: rel,
        size_bytes,
        score,
        reason: if reasons.is_empty() {
            "executable baru".to_string()
        } else {
            reasons.join(", ")
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, File};
    use std::io::Write;

    fn touch_with_size(path: &Path, size: usize) {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).unwrap();
        }
        let mut f = File::create(path).unwrap();
        if size > 0 {
            f.write_all(&vec![0u8; size]).unwrap();
        }
    }

    #[test]
    fn test_diff_and_rank_filters_uninstallers_and_picks_main_exe() {
        let tmp = tempfile::tempdir().unwrap();
        let drive_c = tmp.path().join("drive_c");

        // Pre-existing prefix executables
        let pre_wine = drive_c.join("windows/system32/cmd.exe");
        touch_with_size(&pre_wine, 1024);

        let before = snapshot_exes(&drive_c);

        // Simulated installer outputs
        let main_exe = drive_c.join("Games/Hollow Knight/hollow_knight.exe");
        let uninstaller = drive_c.join("Games/Hollow Knight/unins000.exe");
        let crash_handler = drive_c.join("Games/Hollow Knight/UnityCrashHandler64.exe");
        let redist = drive_c.join("Games/Hollow Knight/_CommonRedist/vcredist_x64.exe");
        let prereq = drive_c.join("Games/Hollow Knight/Engine/Extras/Redist/UEPrereqSetup_x64.exe");

        touch_with_size(&main_exe, 2 * 1024 * 1024);
        touch_with_size(&uninstaller, 1_500_000);
        touch_with_size(&crash_handler, 900_000);
        touch_with_size(&redist, 5 * 1024 * 1024);
        touch_with_size(&prereq, 4 * 1024 * 1024);

        let after = snapshot_exes(&drive_c);
        let ranked = diff_and_rank_exes(&drive_c, &before, &after, Some("Hollow Knight"));

        assert!(!ranked.is_empty());
        assert_eq!(ranked[0].file_name, "hollow_knight.exe");
        assert!(ranked[0].score > ranked[1].score);
        assert!(ranked.iter().all(|c| c.file_name != "cmd.exe"));
    }
}

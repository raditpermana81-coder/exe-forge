pub mod dll_detector;
pub mod pe_scanner;

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::runner::find_executable_in_path;

use self::dll_detector::{
    active_override_stems, merge_winedlloverrides, scan_directory_dlls, DetectedDll,
    DllOverridesConfig,
};
use self::pe_scanner::{classify_pe_profile, scan_pe_runtimes, RuntimeRequirement};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreLaunchScanReport {
    pub exe_path: String,
    pub arch: String,
    #[serde(default)]
    pub graphics_api: String,
    #[serde(default)]
    pub compat_tier: String,
    #[serde(default)]
    pub compat_summary: String,
    pub detected_dlls: Vec<DetectedDll>,
    pub effective_winedlloverrides: Option<String>,
    pub required_runtimes: Vec<RuntimeRequirement>,
    pub missing_verbs: Vec<String>,
    pub installer_tool: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreLaunchStatusEvent {
    pub game_id: String,
    pub stage: String,
    pub message: String,
    pub is_warning: bool,
}

/// Sanitizes user- or scanner-supplied winetricks verbs, stripping blanks and rejecting
/// leading-dash option injection or shell/path metacharacters.
pub fn sanitize_winetricks_verbs(verbs: &[String]) -> Vec<String> {
    verbs
        .iter()
        .filter_map(|raw| {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.starts_with('-') {
                return None;
            }
            if trimmed
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '=' | '.'))
            {
                Some(trimmed.to_string())
            } else {
                None
            }
        })
        .collect()
}

/// Detects the available runtime dependency installer (`umu-run winetricks` preferred inside steamrt4,
/// falling back to system `winetricks`).
pub fn detect_runtime_installer_tool(umu_bin: Option<&Path>) -> Option<String> {
    if umu_bin.is_some() {
        Some("umu-run winetricks".to_string())
    } else if find_executable_in_path("winetricks").is_some() {
        Some("winetricks".to_string())
    } else {
        None
    }
}

/// Runs both local mod/proxy DLL detection and PE IAT runtime scanning for a game profile.
pub fn scan_for_launch(
    exe_path: &Path,
    working_dir: &Path,
    prefix_path: &Path,
    dll_overrides_json: &str,
    custom_env_json: &str,
    umu_bin: Option<&Path>,
) -> PreLaunchScanReport {
    let cfg = DllOverridesConfig::from_json(dll_overrides_json);
    let scan_dir = if working_dir.is_dir() {
        working_dir
    } else {
        exe_path.parent().unwrap_or(working_dir)
    };
    let detected_dlls = scan_directory_dlls(scan_dir, &cfg);
    let active_stems = active_override_stems(&detected_dlls);

    let mut base_override = String::new();
    if let Ok(serde_json::Value::Object(map)) =
        serde_json::from_str::<serde_json::Value>(custom_env_json)
    {
        if let Some(val) = map.get("WINEDLLOVERRIDES").and_then(|v| v.as_str()) {
            base_override = val.to_string();
        }
    }

    let merged = merge_winedlloverrides(&base_override, &active_stems);
    let effective_winedlloverrides = if merged.is_empty() {
        None
    } else {
        Some(merged)
    };

    let pe_scan = scan_pe_runtimes(exe_path, prefix_path);
    let compat = classify_pe_profile(&pe_scan.arch, &pe_scan.imported_dlls);
    let missing_verbs: Vec<String> = pe_scan
        .requirements
        .iter()
        .filter(|r| !r.installed)
        .map(|r| r.verb.clone())
        .collect();

    PreLaunchScanReport {
        exe_path: exe_path.to_string_lossy().to_string(),
        arch: pe_scan.arch,
        graphics_api: compat.graphics_api,
        compat_tier: compat.compat_tier,
        compat_summary: compat.summary,
        detected_dlls,
        effective_winedlloverrides,
        required_runtimes: pe_scan.requirements,
        missing_verbs,
        installer_tool: detect_runtime_installer_tool(umu_bin),
    }
}

/// Records installed winetricks verbs in `<prefix>/winetricks.log` (deduplicated)
/// so subsequent pre-launch checks recognize them immediately.
pub fn record_installed_verbs_in_prefix(prefix_path: &Path, verbs: &[String]) {
    if verbs.is_empty() {
        return;
    }
    let log_path = prefix_path.join("winetricks.log");
    let mut existing: HashSet<String> = fs::read_to_string(&log_path)
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().to_lowercase())
        .filter(|l| !l.is_empty())
        .collect();

    let mut to_append = Vec::new();
    for v in verbs {
        let low = v.trim().to_lowercase();
        if !low.is_empty() && existing.insert(low) {
            to_append.push(v.trim().to_string());
        }
    }
    if to_append.is_empty() {
        return;
    }

    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&log_path) {
        for v in to_append {
            let _ = writeln!(f, "{}", v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_winetricks_verbs_filters_unsafe_tokens() {
        let raw = vec![
            " vcrun2022 ".to_string(),
            "".to_string(),
            "--gui".to_string(),
            "-q".to_string(),
            "d3dcompiler_47".to_string(),
            "bad;rm -rf /".to_string(),
            "win10".to_string(),
            "font_smooth=rgb".to_string(),
        ];
        assert_eq!(
            sanitize_winetricks_verbs(&raw),
            vec![
                "vcrun2022".to_string(),
                "d3dcompiler_47".to_string(),
                "win10".to_string(),
                "font_smooth=rgb".to_string(),
            ]
        );
    }
}

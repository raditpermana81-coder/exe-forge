use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedDll {
    pub stem: String,
    pub file_name: String,
    pub category: String, // "proxy" | "local"
    pub default_enabled: bool,
    pub enabled: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DllOverridesConfig {
    #[serde(default)]
    pub disabled: Vec<String>,
    #[serde(default)]
    pub enabled: Vec<String>,
}

impl DllOverridesConfig {
    pub fn from_json(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Self::default();
        }
        serde_json::from_str::<Self>(trimmed).unwrap_or_default()
    }
}

pub const PROXY_DLLS: &[&str] = &[
    "dinput8.dll",
    "dxgi.dll",
    "version.dll",
    "winmm.dll",
    "winhttp.dll",
    "d3d9.dll",
    "d3d11.dll",
    "d3d12.dll",
    "xinput1_3.dll",
    "xinput1_4.dll",
    "bink2w64.dll",
    "binkw64.dll",
    "binkw32.dll",
    "dbghelp.dll",
    "dsound.dll",
    "msimg32.dll",
    "cryptbase.dll",
    "wsock32.dll",
    "iphlpapi.dll",
    "dwmapi.dll",
    "opengl32.dll",
    "uxtheme.dll",
    "ole32.dll",
    "nvapi64.dll",
    "xaudio2_7.dll",
    "xaudio2_8.dll",
    "xaudio2_9.dll",
    "x3daudio1_7.dll",
    "d3d8.dll",
    "ddraw.dll",
    "dinput.dll",
    "d3dcompiler_43.dll",
    "d3dcompiler_47.dll",
];

const CORE_SYSTEM_DLLS: &[&str] = &[
    "kernel32.dll",
    "user32.dll",
    "gdi32.dll",
    "ntdll.dll",
    "advapi32.dll",
    "shell32.dll",
    "oleaut32.dll",
    "comctl32.dll",
    "comdlg32.dll",
    "msvcrt.dll",
    "ucrtbase.dll",
    "ws2_32.dll",
    "rpcrt4.dll",
    "secur32.dll",
    "shlwapi.dll",
    "winspool.drv",
    "bcrypt.dll",
    "imm32.dll",
    "setupapi.dll",
    "psapi.dll",
    "netapi32.dll",
    "wininet.dll",
    "normaliz.dll",
    "cfgmgr32.dll",
    "powrprof.dll",
];

const SYSTEM_CRT_PREFIXES: &[&str] = &[
    "vcruntime",
    "msvcp",
    "msvcr",
    "concrt",
    "vcomp",
    "api-ms-win-",
    "ext-ms-win-",
];

pub fn is_known_system_or_crt_dll(lower_name: &str) -> bool {
    if CORE_SYSTEM_DLLS.contains(&lower_name) {
        return true;
    }
    SYSTEM_CRT_PREFIXES
        .iter()
        .any(|prefix| lower_name.starts_with(prefix))
}

fn normalize_stem(raw: &str) -> String {
    let lower = raw.trim().to_lowercase();
    lower
        .strip_suffix(".dll")
        .map(String::from)
        .unwrap_or(lower)
}

/// Scans direct `.dll` files in `dir` for mod loaders / proxy DLLs (auto-enabled by default)
/// and other non-system local DLLs (opt-in by default), applying per-game `DllOverridesConfig`.
pub fn scan_directory_dlls(dir: &Path, cfg: &DllOverridesConfig) -> Vec<DetectedDll> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };

    let disabled_set: HashSet<String> = cfg.disabled.iter().map(|s| normalize_stem(s)).collect();
    let enabled_set: HashSet<String> = cfg.enabled.iter().map(|s| normalize_stem(s)).collect();
    let mut seen_stems: HashSet<String> = HashSet::new();

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()).map(String::from) else {
            continue;
        };
        let lower = file_name.to_lowercase();
        let Some(stem) = lower.strip_suffix(".dll").map(String::from) else {
            continue;
        };
        if stem.is_empty() || !seen_stems.insert(stem.clone()) {
            continue;
        }

        let is_proxy = PROXY_DLLS.iter().any(|p| *p == lower);
        if !is_proxy && is_known_system_or_crt_dll(&lower) {
            continue;
        }

        let (category, default_enabled, reason) = if is_proxy {
            (
                "proxy".to_string(),
                true,
                "Mod loader / proxy DLL".to_string(),
            )
        } else {
            (
                "local".to_string(),
                false,
                "DLL lokal non-sistem".to_string(),
            )
        };

        let enabled = if default_enabled {
            !disabled_set.contains(&stem)
        } else {
            enabled_set.contains(&stem)
        };

        out.push(DetectedDll {
            stem,
            file_name,
            category,
            default_enabled,
            enabled,
            reason,
        });
    }

    out.sort_by(|a, b| {
        let rank = |cat: &str| if cat == "proxy" { 0 } else { 1 };
        rank(&a.category)
            .cmp(&rank(&b.category))
            .then_with(|| a.stem.cmp(&b.stem))
    });

    out
}

/// Returns enabled DLL stems from a `scan_directory_dlls` result.
pub fn active_override_stems(detected: &[DetectedDll]) -> Vec<String> {
    detected
        .iter()
        .filter(|d| d.enabled)
        .map(|d| d.stem.clone())
        .collect()
}

/// Scans direct files in `working_dir` for default-enabled local Windows proxy DLLs that require
/// `WINEDLLOVERRIDES="<name>=n,b"` so Wine loads the game's bundled DLL instead of builtin.
pub fn detect_local_dll_overrides(working_dir: &Path) -> Vec<String> {
    let detected = scan_directory_dlls(working_dir, &DllOverridesConfig::default());
    active_override_stems(&detected)
}

/// Merges auto-detected local proxy DLLs into `WINEDLLOVERRIDES` using exact stem matching,
/// ensuring user overrides (e.g. `version=d` or `version.dll=b`) are respected without false
/// substring collisions (e.g. `custom_version=d` does not block `version=n,b`).
pub fn merge_winedlloverrides(existing: &str, auto_dlls: &[String]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut seen_stems: HashSet<String> = HashSet::new();

    for raw in existing.split(';') {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((lhs, _)) = trimmed.split_once('=') {
            for token in lhs.split(',') {
                let norm = normalize_stem(token);
                if !norm.is_empty() {
                    seen_stems.insert(norm);
                }
            }
        }
        parts.push(trimmed.to_string());
    }

    for dll in auto_dlls {
        let norm = normalize_stem(dll);
        if !norm.is_empty() && seen_stems.insert(norm.clone()) {
            parts.push(format!("{}=n,b", norm));
        }
    }

    parts.join(";")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    #[test]
    fn test_scan_directory_dlls_categorizes_and_toggles() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        File::create(dir.join("dinput8.dll")).unwrap();
        File::create(dir.join("bink2w64.dll")).unwrap();
        File::create(dir.join("version.dll")).unwrap();
        File::create(dir.join("anadius64.dll")).unwrap();
        File::create(dir.join("kernel32.dll")).unwrap();
        File::create(dir.join("vcruntime140.dll")).unwrap();

        let default_scan = scan_directory_dlls(dir, &DllOverridesConfig::default());
        let stems: Vec<&str> = default_scan.iter().map(|d| d.stem.as_str()).collect();
        assert_eq!(stems, vec!["bink2w64", "dinput8", "version", "anadius64"]);

        assert!(default_scan[0].enabled); // bink2w64 proxy
        assert!(default_scan[1].enabled); // dinput8 proxy
        assert!(default_scan[2].enabled); // version proxy
        assert!(!default_scan[3].enabled); // anadius64 local opt-in
        assert_eq!(default_scan[3].category, "local");

        let cfg = DllOverridesConfig {
            disabled: vec!["version".to_string()],
            enabled: vec!["anadius64".to_string()],
        };
        let toggled = scan_directory_dlls(dir, &cfg);
        let active = active_override_stems(&toggled);
        assert_eq!(active, vec!["bink2w64", "dinput8", "anadius64"]);
    }

    #[test]
    fn test_merge_winedlloverrides_preserves_existing_and_exact_stems() {
        let merged = merge_winedlloverrides(
            "winhttp=n,b;custom_version=d;dinput8.dll=b",
            &[
                "version".to_string(),
                "dinput8".to_string(),
                "bink2w64".to_string(),
            ],
        );
        assert_eq!(
            merged,
            "winhttp=n,b;custom_version=d;dinput8.dll=b;version=n,b;bink2w64=n,b"
        );
    }
}

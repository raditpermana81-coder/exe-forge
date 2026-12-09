use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use goblin::pe::PE;
use serde::{Deserialize, Serialize};

const MAX_PE_SCAN_BYTES: u64 = 512 * 1024 * 1024;
type PeScanCacheMap = HashMap<(PathBuf, u64, u64), (String, Vec<String>)>;
static PE_SCAN_CACHE: OnceLock<Mutex<PeScanCacheMap>> = OnceLock::new();

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeRequirement {
    pub verb: String,
    pub label: String,
    pub triggered_by: Vec<String>,
    pub installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeRuntimeScan {
    pub arch: String,
    pub imported_dlls: Vec<String>,
    pub requirements: Vec<RuntimeRequirement>,
}

fn verb_label(verb: &str) -> &'static str {
    match verb {
        "vcrun2022" => "Visual C++ 2022",
        "vcrun2013" => "Visual C++ 2013",
        "vcrun2012" => "Visual C++ 2012",
        "vcrun2010" => "Visual C++ 2010",
        "d3dcompiler_47" => "DirectX Shader Compiler 47",
        "d3dcompiler_43" => "DirectX 9/11 Shader Klasik",
        "d3dx9" => "DirectX 9",
        "dotnet48" => ".NET Framework 4.8",
        "physx" => "NVIDIA PhysX / CUDA Runtime",
        "mf" => "Media Foundation",
        "xact" => "XACT Audio",
        _ => "Windows Runtime",
    }
}

/// Maps PE Import Address Table (IAT) DLL names to required `winetricks`/`protontricks` verbs.
pub fn map_dlls_to_requirements(dlls: &[String]) -> Vec<RuntimeRequirement> {
    let mut map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for dll in dlls {
        let lower = dll.to_lowercase();
        let mut add = |verb: &str| {
            map.entry(verb.to_string())
                .or_default()
                .insert(dll.clone());
        };

        if lower.contains("vcruntime140")
            || lower.contains("msvcp140")
            || lower.contains("concrt140")
            || lower.starts_with("api-ms-win-crt-")
        {
            add("vcrun2022");
        } else if lower.contains("msvcr120") || lower.contains("msvcp120") {
            add("vcrun2013");
        } else if lower.contains("msvcr110") || lower.contains("msvcp110") {
            add("vcrun2012");
        } else if lower.contains("msvcr100") || lower.contains("msvcp100") {
            add("vcrun2010");
        } else if lower.contains("d3dcompiler_47") {
            add("d3dcompiler_47");
        } else if lower.contains("d3dx9_") {
            add("d3dx9");
        } else if lower.contains("d3dcompiler_43") || lower.contains("xinput1_3") {
            add("d3dx9");
            add("d3dcompiler_43");
        } else if lower == "mscoree.dll" {
            add("dotnet48");
        } else if lower.starts_with("physx") || lower.starts_with("cudart") {
            add("physx");
        } else if lower == "mfplat.dll" || lower == "mf.dll" || lower == "mfreadwrite.dll" {
            add("mf");
        } else if lower.starts_with("xactengine") {
            add("xact");
        }
    }

    map.into_iter()
        .map(|(verb, triggers)| RuntimeRequirement {
            label: verb_label(&verb).to_string(),
            verb,
            triggered_by: triggers.into_iter().collect(),
            installed: false,
        })
        .collect()
}

/// Checks that a DLL inside a Wine/Proton prefix exists and is a real native Windows DLL
/// rather than a Wine placeholder/builtin stub.
pub fn is_non_builtin_dll(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut buf = [0u8; 4096];
    let Ok(n) = file.read(&mut buf) else {
        return false;
    };
    if n == 0 {
        return false;
    }
    let slice = &buf[..n];
    !contains_bytes(slice, b"Wine placeholder DLL")
        && !contains_bytes(slice, b"Wine builtin DLL")
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn has_non_builtin_in_sysdirs(prefix_path: &Path, dll_name: &str) -> bool {
    let sys32 = prefix_path.join("drive_c/windows/system32").join(dll_name);
    let syswow64 = prefix_path.join("drive_c/windows/syswow64").join(dll_name);
    is_non_builtin_dll(&sys32) || is_non_builtin_dll(&syswow64)
}

/// Checks whether a winetricks verb/runtime is already installed in `prefix_path`
/// via `winetricks.log` or native DLL presence inside `drive_c/`.
pub fn is_verb_installed_in_prefix(prefix_path: &Path, verb: &str) -> bool {
    let lower_verb = verb.trim().to_lowercase();

    let log_path = prefix_path.join("winetricks.log");
    if let Ok(content) = fs::read_to_string(&log_path) {
        let logged: Vec<String> = content
            .lines()
            .map(|l| l.trim().to_lowercase())
            .filter(|l| !l.is_empty())
            .collect();

        let log_hit = match lower_verb.as_str() {
            "vcrun2022" => logged
                .iter()
                .any(|l| l == "vcrun2022" || l == "vcrun2019" || l == "vcrun2015"),
            "dotnet48" => logged
                .iter()
                .any(|l| l == "dotnet48" || l == "dotnet481" || l == "dotnet472"),
            "d3dx9" => logged.iter().any(|l| l == "d3dx9" || l.starts_with("d3dx9_")),
            other => logged.iter().any(|l| l == other),
        };
        if log_hit {
            return true;
        }
    }

    match lower_verb.as_str() {
        "vcrun2022" => {
            has_non_builtin_in_sysdirs(prefix_path, "vcruntime140_1.dll")
                || (has_non_builtin_in_sysdirs(prefix_path, "vcruntime140.dll")
                    && has_non_builtin_in_sysdirs(prefix_path, "msvcp140.dll"))
        }
        "vcrun2013" => has_non_builtin_in_sysdirs(prefix_path, "msvcr120.dll"),
        "vcrun2012" => has_non_builtin_in_sysdirs(prefix_path, "msvcr110.dll"),
        "vcrun2010" => has_non_builtin_in_sysdirs(prefix_path, "msvcr100.dll"),
        "d3dcompiler_47" => has_non_builtin_in_sysdirs(prefix_path, "d3dcompiler_47.dll"),
        "d3dcompiler_43" => has_non_builtin_in_sysdirs(prefix_path, "d3dcompiler_43.dll"),
        "d3dx9" => has_non_builtin_in_sysdirs(prefix_path, "d3dx9_43.dll"),
        "dotnet48" => {
            prefix_path
                .join("drive_c/windows/Microsoft.NET/Framework/v4.0.30319/mscorlib.dll")
                .is_file()
                || prefix_path
                    .join("drive_c/windows/Microsoft.NET/Framework64/v4.0.30319/mscorlib.dll")
                    .is_file()
        }
        "mf" => has_non_builtin_in_sysdirs(prefix_path, "mfplat.dll"),
        "xact" => has_non_builtin_in_sysdirs(prefix_path, "xactengine3_7.dll"),
        "physx" => {
            prefix_path
                .join("drive_c/Program Files (x86)/NVIDIA Corporation/PhysX")
                .is_dir()
                || prefix_path
                    .join("drive_c/Program Files/NVIDIA Corporation/PhysX")
                    .is_dir()
        }
        _ => false,
    }
}

/// Parses the PE header / Import Address Table of `exe_path` natively via `goblin`
/// (with an mtime/size-keyed process cache and 512 MiB safety cap) and checks whether
/// each required runtime is already installed in `prefix_path`.
pub fn scan_pe_runtimes(exe_path: &Path, prefix_path: &Path) -> PeRuntimeScan {
    let Ok(meta) = fs::metadata(exe_path) else {
        return PeRuntimeScan {
            arch: "unknown".to_string(),
            imported_dlls: Vec::new(),
            requirements: Vec::new(),
        };
    };

    let file_len = meta.len();
    if file_len == 0 || file_len > MAX_PE_SCAN_BYTES {
        return PeRuntimeScan {
            arch: "unknown".to_string(),
            imported_dlls: Vec::new(),
            requirements: Vec::new(),
        };
    }

    let modified_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let cache_key = (exe_path.to_path_buf(), file_len, modified_secs);
    let cache = PE_SCAN_CACHE.get_or_init(|| Mutex::new(HashMap::new()));

    let cached = cache
        .lock()
        .ok()
        .and_then(|guard| guard.get(&cache_key).cloned());

    let (arch, imported_dlls) = if let Some((cached_arch, cached_dlls)) = cached {
        (cached_arch, cached_dlls)
    } else {
        let Ok(bytes) = fs::read(exe_path) else {
            return PeRuntimeScan {
                arch: "unknown".to_string(),
                imported_dlls: Vec::new(),
                requirements: Vec::new(),
            };
        };

        let Ok(pe) = PE::parse(&bytes) else {
            return PeRuntimeScan {
                arch: "unknown".to_string(),
                imported_dlls: Vec::new(),
                requirements: Vec::new(),
            };
        };

        let arch = if pe.is_64 { "x64" } else { "x86" }.to_string();
        let imported_dlls: Vec<String> = pe.libraries.iter().map(|s| s.to_string()).collect();

        if let Ok(mut guard) = cache.lock() {
            if guard.len() > 64 {
                guard.clear();
            }
            guard.insert(cache_key, (arch.clone(), imported_dlls.clone()));
        }

        (arch, imported_dlls)
    };

    let mut requirements = map_dlls_to_requirements(&imported_dlls);
    for req in &mut requirements {
        req.installed = is_verb_installed_in_prefix(prefix_path, &req.verb);
    }

    PeRuntimeScan {
        arch,
        imported_dlls,
        requirements,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_map_dlls_to_requirements_full_matrix() {
        let dlls = vec![
            "KERNEL32.dll".to_string(),
            "vcruntime140_1.dll".to_string(),
            "MSVCP140.dll".to_string(),
            "msvcr120.dll".to_string(),
            "msvcp110.dll".to_string(),
            "msvcr100.dll".to_string(),
            "d3dcompiler_47.dll".to_string(),
            "d3dx9_43.dll".to_string(),
            "mscoree.dll".to_string(),
            "cudart64_110.dll".to_string(),
            "PhysX3_x64.dll".to_string(),
        ];
        let reqs = map_dlls_to_requirements(&dlls);
        let verbs: Vec<&str> = reqs.iter().map(|r| r.verb.as_str()).collect();
        assert_eq!(
            verbs,
            vec![
                "d3dcompiler_47",
                "d3dx9",
                "dotnet48",
                "physx",
                "vcrun2010",
                "vcrun2012",
                "vcrun2013",
                "vcrun2022",
            ]
        );
        let physx = reqs.iter().find(|r| r.verb == "physx").unwrap();
        assert!(physx.triggered_by.iter().any(|d| d == "cudart64_110.dll"));
        assert!(physx.triggered_by.iter().any(|d| d == "PhysX3_x64.dll"));
    }

    #[test]
    fn test_is_verb_installed_in_prefix_checks_log_and_non_builtin_dlls() {
        let tmp = tempfile::tempdir().unwrap();
        let pfx = tmp.path();
        let sys32 = pfx.join("drive_c/windows/system32");
        fs::create_dir_all(&sys32).unwrap();

        // Wine placeholder stub must NOT count as installed native vcrun2022
        fs::write(
            sys32.join("vcruntime140_1.dll"),
            b"MZ\0\0Wine placeholder DLL stub",
        )
        .unwrap();
        assert!(!is_verb_installed_in_prefix(pfx, "vcrun2022"));

        // Real native DLL counts as installed
        fs::write(sys32.join("vcruntime140_1.dll"), b"MZ\0\0PE_REAL_BINARY").unwrap();
        assert!(is_verb_installed_in_prefix(pfx, "vcrun2022"));

        // winetricks.log match counts as installed
        assert!(!is_verb_installed_in_prefix(pfx, "d3dcompiler_47"));
        fs::write(pfx.join("winetricks.log"), "vcrun2022\nd3dcompiler_47\n").unwrap();
        assert!(is_verb_installed_in_prefix(pfx, "d3dcompiler_47"));
    }
}

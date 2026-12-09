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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameCompatProfile {
    pub arch: String,         // "x86" | "x64" | "unknown"
    pub graphics_api: String, // "dx12" | "dx11" | "dx10" | "dx9" | "dx8" | "vulkan" | "opengl" | "unknown"
    pub compat_tier: String,  // "legacy" | "modern" | "unknown"
    pub summary: String,      // e.g. "Klasik 32-bit · DirectX 9"
}

impl GameCompatProfile {
    pub fn is_legacy(&self) -> bool {
        self.compat_tier == "legacy"
    }
}

fn api_display_label(api: &str) -> Option<&'static str> {
    match api {
        "dx12" => Some("DirectX 12"),
        "dx11" => Some("DirectX 11"),
        "dx10" => Some("DirectX 10"),
        "dx9" => Some("DirectX 9"),
        "dx8" => Some("DirectX 8/DDraw"),
        "vulkan" => Some("Vulkan"),
        "opengl" => Some("OpenGL"),
        _ => None,
    }
}

fn detect_graphics_api(imported_dlls: &[String]) -> String {
    let mut has_dx12 = false;
    let mut has_vulkan = false;
    let mut has_dx11 = false;
    let mut has_dx10 = false;
    let mut has_dx9 = false;
    let mut has_dx8 = false;
    let mut has_opengl = false;
    let mut has_dxgi = false;

    for dll in imported_dlls {
        let low = dll.trim().to_lowercase();
        if low == "d3d12.dll" || low == "d3d12core.dll" {
            has_dx12 = true;
        } else if low == "vulkan-1.dll" {
            has_vulkan = true;
        } else if low == "d3d11.dll" || low.starts_with("d3dx11_") {
            has_dx11 = true;
        } else if low == "d3d10.dll" || low == "d3d10_1.dll" || low.starts_with("d3dx10_") {
            has_dx10 = true;
        } else if low == "d3d9.dll" || low.starts_with("d3dx9_") {
            has_dx9 = true;
        } else if low == "d3d8.dll" || low == "ddraw.dll" || low == "d3dim.dll" {
            has_dx8 = true;
        } else if low == "opengl32.dll" {
            has_opengl = true;
        } else if low == "dxgi.dll" {
            has_dxgi = true;
        }
    }

    if has_dx12 {
        "dx12"
    } else if has_vulkan {
        "vulkan"
    } else if has_dx11 {
        "dx11"
    } else if has_dx10 {
        "dx10"
    } else if has_dx9 {
        "dx9"
    } else if has_dx8 {
        "dx8"
    } else if has_opengl {
        "opengl"
    } else if has_dxgi {
        "dx11"
    } else {
        "unknown"
    }
    .to_string()
}

/// Classifies a Windows `.exe` into a universal compatibility tier (`legacy`, `modern`, or `unknown`)
/// based on CPU architecture and PE Import Address Table graphics APIs.
pub fn classify_pe_profile(arch: &str, imported_dlls: &[String]) -> GameCompatProfile {
    let normalized_arch = match arch {
        "x86" | "x64" => arch,
        _ => "unknown",
    };
    let graphics_api = detect_graphics_api(imported_dlls);

    let compat_tier = if normalized_arch == "x86" || matches!(graphics_api.as_str(), "dx8" | "dx9")
    {
        "legacy"
    } else if normalized_arch == "x64" {
        "modern"
    } else {
        "unknown"
    };

    let summary = match compat_tier {
        "legacy" => {
            let bitness = match normalized_arch {
                "x86" => "32-bit",
                "x64" => "64-bit",
                _ => "Klasik",
            };
            if let Some(api_label) = api_display_label(&graphics_api) {
                if bitness == "Klasik" {
                    format!("Klasik · {}", api_label)
                } else {
                    format!("Klasik {} · {}", bitness, api_label)
                }
            } else if bitness == "Klasik" {
                "Klasik".to_string()
            } else {
                format!("Klasik {}", bitness)
            }
        }
        "modern" => {
            if let Some(api_label) = api_display_label(&graphics_api) {
                format!("Modern 64-bit · {}", api_label)
            } else {
                "Modern 64-bit".to_string()
            }
        }
        _ => "Tidak diketahui".to_string(),
    };

    GameCompatProfile {
        arch: normalized_arch.to_string(),
        graphics_api,
        compat_tier: compat_tier.to_string(),
        summary,
    }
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

/// Reads PE architecture and imported DLLs from `exe_path` via `goblin`,
/// using the shared mtime/size-keyed `PE_SCAN_CACHE` and 512 MiB safety limit.
pub fn read_pe_arch_and_imports(exe_path: &Path) -> Option<(String, Vec<String>)> {
    let meta = fs::metadata(exe_path).ok()?;
    let file_len = meta.len();
    if file_len == 0 || file_len > MAX_PE_SCAN_BYTES {
        return None;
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
    if let Some(hit) = cached {
        return Some(hit);
    }

    let bytes = fs::read(exe_path).ok()?;
    let pe = PE::parse(&bytes).ok()?;
    let arch = if pe.is_64 { "x64" } else { "x86" }.to_string();
    let imported_dlls: Vec<String> = pe.libraries.iter().map(|s| s.to_string()).collect();

    if let Ok(mut guard) = cache.lock() {
        if guard.len() > 64 {
            guard.clear();
        }
        guard.insert(cache_key, (arch.clone(), imported_dlls.clone()));
    }

    Some((arch, imported_dlls))
}

/// Detects the compatibility profile (`legacy` vs `modern` vs `unknown`) of an `.exe` file.
pub fn detect_exe_profile(exe_path: &Path) -> GameCompatProfile {
    match read_pe_arch_and_imports(exe_path) {
        Some((arch, imported_dlls)) => classify_pe_profile(&arch, &imported_dlls),
        None => classify_pe_profile("unknown", &[]),
    }
}

/// Parses the PE header / Import Address Table of `exe_path` natively via `goblin`
/// (with an mtime/size-keyed process cache and 512 MiB safety cap) and checks whether
/// each required runtime is already installed in `prefix_path`.
pub fn scan_pe_runtimes(exe_path: &Path, prefix_path: &Path) -> PeRuntimeScan {
    let Some((arch, imported_dlls)) = read_pe_arch_and_imports(exe_path) else {
        return PeRuntimeScan {
            arch: "unknown".to_string(),
            imported_dlls: Vec::new(),
            requirements: Vec::new(),
        };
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

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn test_classify_pe_profile_universal_cases() {
        let lego = classify_pe_profile("x86", &s(&["d3dx9_41.dll", "d3d9.dll", "KERNEL32.dll"]));
        assert!(lego.is_legacy());
        assert_eq!(lego.graphics_api, "dx9");
        assert_eq!(lego.summary, "Klasik 32-bit · DirectX 9");

        let dx8 = classify_pe_profile("x86", &s(&["ddraw.dll", "USER32.dll"]));
        assert!(dx8.is_legacy());
        assert_eq!(dx8.graphics_api, "dx8");
        assert_eq!(dx8.summary, "Klasik 32-bit · DirectX 8/DDraw");

        let x86_dx11 = classify_pe_profile("x86", &s(&["d3d11.dll", "dxgi.dll"]));
        assert!(x86_dx11.is_legacy());
        assert_eq!(x86_dx11.graphics_api, "dx11");
        assert_eq!(x86_dx11.summary, "Klasik 32-bit · DirectX 11");

        let x64_dx9 = classify_pe_profile("x64", &s(&["d3d9.dll", "KERNEL32.dll"]));
        assert!(x64_dx9.is_legacy());
        assert_eq!(x64_dx9.graphics_api, "dx9");
        assert_eq!(x64_dx9.summary, "Klasik 64-bit · DirectX 9");

        let fc27 = classify_pe_profile(
            "x64",
            &s(&["VCRUNTIME140.dll", "d3d11.dll", "dxgi.dll", "KERNEL32.DLL"]),
        );
        assert!(!fc27.is_legacy());
        assert_eq!(fc27.compat_tier, "modern");
        assert_eq!(fc27.graphics_api, "dx11");
        assert_eq!(fc27.summary, "Modern 64-bit · DirectX 11");

        let dx12_over_dx11 =
            classify_pe_profile("x64", &s(&["d3d9.dll", "d3d11.dll", "d3d12.dll", "dxgi.dll"]));
        assert!(!dx12_over_dx11.is_legacy());
        assert_eq!(dx12_over_dx11.graphics_api, "dx12");
        assert_eq!(dx12_over_dx11.summary, "Modern 64-bit · DirectX 12");

        let unity_stub = classify_pe_profile("x64", &s(&["UnityPlayer.dll", "KERNEL32.dll"]));
        assert!(!unity_stub.is_legacy());
        assert_eq!(unity_stub.compat_tier, "modern");
        assert_eq!(unity_stub.graphics_api, "unknown");
        assert_eq!(unity_stub.summary, "Modern 64-bit");

        let vk = classify_pe_profile("x64", &s(&["vulkan-1.dll", "KERNEL32.dll"]));
        assert_eq!(vk.compat_tier, "modern");
        assert_eq!(vk.graphics_api, "vulkan");

        let gl = classify_pe_profile("x64", &s(&["opengl32.dll", "KERNEL32.dll"]));
        assert_eq!(gl.compat_tier, "modern");
        assert_eq!(gl.graphics_api, "opengl");

        let missing = detect_exe_profile(Path::new("/nonexistent/synthetic/Celeste.exe"));
        assert!(!missing.is_legacy());
        assert_eq!(missing.compat_tier, "unknown");
        assert_eq!(missing.arch, "unknown");
        assert_eq!(missing.graphics_api, "unknown");
    }
}

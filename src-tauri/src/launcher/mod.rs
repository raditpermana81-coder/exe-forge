use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use walkdir::WalkDir;

use crate::db::{Database, Game, GameSettingsUpdate, Runner};
use crate::installer::run_winetricks_blocking;
use crate::metadata::desktop_entry;
use crate::paths::AppPaths;
use crate::runner::{find_executable_in_path, resolve_umu_binary};
use crate::scanner::{
    self,
    dll_detector::{active_override_stems, scan_directory_dlls, DllOverridesConfig},
    pe_scanner::{detect_exe_profile, GameCompatProfile},
    PreLaunchScanReport, PreLaunchStatusEvent,
};

pub use crate::scanner::dll_detector::{detect_local_dll_overrides, merge_winedlloverrides};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemCapabilities {
    pub has_gamemode: bool,
    pub has_mangohud: bool,
    pub has_gamescope: bool,
    pub has_vulkaninfo: bool,
    pub has_winetricks: bool,
    pub has_umu_system: bool,
    pub has_iso_tools: bool,
    pub has_ntsync: bool,
    pub gpu_vendor: String, // "nvidia" | "amd" | "intel" | "unknown"
    pub gpu_name: Option<String>,
    pub gpu_vram_mb: Option<u64>,
    pub cpu_threads: u32,
    #[serde(default)]
    pub cpu_core_order: Vec<u32>,
    pub is_low_vram: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchPlan {
    pub program: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub working_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchPlanPreview {
    pub plan: LaunchPlan,
    pub detected_proxy_dlls: Vec<String>,
    pub scan_report: PreLaunchScanReport,
    pub shader_cache_bytes: u64,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameStatusEvent {
    pub game_id: String,
    pub running: bool,
    pub exit_code: Option<i32>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RunningProcess {
    pub pid: u32,
    pub prefix_path: String,
    pub proton_path: String,
}

#[derive(Debug, Default)]
pub struct ProcessTracker {
    running_pids: Mutex<HashMap<String, RunningProcess>>,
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

    pub fn insert(&self, game_id: String, proc_info: RunningProcess) {
        if let Ok(mut map) = self.running_pids.lock() {
            map.insert(game_id, proc_info);
        }
    }

    pub fn remove(&self, game_id: &str) -> Option<RunningProcess> {
        self.running_pids
            .lock()
            .ok()
            .and_then(|mut map| map.remove(game_id))
    }
}

#[derive(Debug, Clone)]
struct CachedHardwareInfo {
    gpu_vendor: String,
    gpu_name: Option<String>,
    gpu_vram_mb: Option<u64>,
    cpu_threads: u32,
    cpu_core_order: Vec<u32>,
}

static HARDWARE_CACHE: OnceLock<CachedHardwareInfo> = OnceLock::new();

/// Reads Linux sysfs CPU topology and returns logical CPU IDs ordered with physical cores first
/// (one logical CPU per `(package_id, core_id)`), followed by SMT/Hyper-Threading siblings.
/// This ensures `WINE_CPU_TOPOLOGY` avoids SMT contention on both non-interleaved (Intel Xeon)
/// and interleaved (AMD Ryzen / Intel hybrid) CPU numbering layouts.
fn probe_cpu_core_order(fallback_threads: u32) -> Vec<u32> {
    let Ok(entries) = fs::read_dir("/sys/devices/system/cpu") else {
        return (0..fallback_threads.max(1)).collect();
    };

    let mut cpu_ids: Vec<u32> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name();
            let s = name.to_str()?;
            let rest = s.strip_prefix("cpu")?;
            if rest.is_empty() || !rest.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            rest.parse::<u32>().ok()
        })
        .collect();
    cpu_ids.sort_unstable();

    if cpu_ids.is_empty() {
        return (0..fallback_threads.max(1)).collect();
    }

    let mut primary = Vec::with_capacity(cpu_ids.len());
    let mut siblings = Vec::new();
    let mut seen_cores: HashSet<(u32, u32)> = HashSet::new();

    for cpu in cpu_ids {
        let base = format!("/sys/devices/system/cpu/cpu{}", cpu);
        // Skip offline CPUs if online file exists and is "0"
        if let Ok(online) = fs::read_to_string(format!("{}/online", base)) {
            if online.trim() == "0" {
                continue;
            }
        }
        let pkg = fs::read_to_string(format!("{}/topology/physical_package_id", base))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(0);
        let core = fs::read_to_string(format!("{}/topology/core_id", base))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(cpu);

        if seen_cores.insert((pkg, core)) {
            primary.push(cpu);
        } else {
            siblings.push(cpu);
        }
    }

    primary.extend(siblings);
    if primary.is_empty() {
        (0..fallback_threads.max(1)).collect()
    } else {
        primary
    }
}

fn probe_hardware_info() -> CachedHardwareInfo {
    let cpu_threads = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(4);
    let cpu_core_order = probe_cpu_core_order(cpu_threads);

    // 1. NVIDIA via driver file / nvidia-smi
    let has_nvidia_proc = Path::new("/proc/driver/nvidia/version").exists();
    if has_nvidia_proc || find_executable_in_path("nvidia-smi").is_some() {
        let mut gpu_name = None;
        let mut gpu_vram_mb = None;
        if let Ok(out) = Command::new("nvidia-smi")
            .args([
                "--query-gpu=name,memory.total",
                "--format=csv,noheader,nounits",
            ])
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                if let Some(first_line) = text.lines().map(str::trim).find(|l| !l.is_empty()) {
                    let mut parts = first_line.splitn(2, ',');
                    if let Some(name) = parts.next().map(str::trim).filter(|s| !s.is_empty()) {
                        gpu_name = Some(name.to_string());
                    }
                    if let Some(vram_str) = parts.next().map(str::trim) {
                        if let Ok(mb) = vram_str.parse::<u64>() {
                            gpu_vram_mb = Some(mb);
                        }
                    }
                }
            }
        }
        return CachedHardwareInfo {
            gpu_vendor: "nvidia".to_string(),
            gpu_name,
            gpu_vram_mb,
            cpu_threads,
            cpu_core_order,
        };
    }

    // 2. DRM sysfs probe for AMD / Intel
    let mut gpu_vendor = "unknown".to_string();
    let mut gpu_vram_mb = None;
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            if !name_str.starts_with("card") || name_str.contains('-') {
                continue;
            }
            let dev_dir = entry.path().join("device");
            let Ok(vendor_raw) = fs::read_to_string(dev_dir.join("vendor")) else {
                continue;
            };
            match vendor_raw.trim().to_lowercase().as_str() {
                "0x10de" => {
                    gpu_vendor = "nvidia".to_string();
                    break;
                }
                "0x1002" => {
                    gpu_vendor = "amd".to_string();
                    if let Ok(vram_raw) = fs::read_to_string(dev_dir.join("mem_info_vram_total")) {
                        if let Ok(bytes) = vram_raw.trim().parse::<u64>() {
                            gpu_vram_mb = Some(bytes / (1024 * 1024));
                        }
                    }
                    break;
                }
                "0x8086" if gpu_vendor == "unknown" => {
                    gpu_vendor = "intel".to_string();
                }
                _ => {}
            }
        }
    }

    CachedHardwareInfo {
        gpu_vendor,
        gpu_name: None,
        gpu_vram_mb,
        cpu_threads,
        cpu_core_order,
    }
}

/// Detects optional Linux gaming utilities and GPU/CPU/kernel capabilities on the host.
pub fn detect_system_capabilities() -> SystemCapabilities {
    let hw = HARDWARE_CACHE.get_or_init(probe_hardware_info);
    let is_low_vram = hw.gpu_vram_mb.is_some_and(|mb| mb > 0 && mb <= 4608);

    SystemCapabilities {
        has_gamemode: find_executable_in_path("gamemoderun").is_some(),
        has_mangohud: find_executable_in_path("mangohud").is_some(),
        has_gamescope: find_executable_in_path("gamescope").is_some(),
        has_vulkaninfo: find_executable_in_path("vulkaninfo").is_some(),
        has_winetricks: find_executable_in_path("winetricks").is_some(),
        has_umu_system: find_executable_in_path("umu-run").is_some(),
        has_iso_tools: crate::installer::iso_handler::has_iso_support(),
        has_ntsync: Path::new("/dev/ntsync").exists(),
        gpu_vendor: hw.gpu_vendor.clone(),
        gpu_name: hw.gpu_name.clone(),
        gpu_vram_mb: hw.gpu_vram_mb,
        cpu_threads: hw.cpu_threads,
        cpu_core_order: hw.cpu_core_order.clone(),
        is_low_vram,
    }
}

/// Detects whether an NVIDIA proprietary/kernel GPU driver is present on the host.
pub fn detect_nvidia_gpu() -> bool {
    HARDWARE_CACHE.get_or_init(probe_hardware_info).gpu_vendor == "nvidia"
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

/// Merges comma-separated flags (such as `VKD3D_CONFIG`), preserving order and deduplicating.
/// Handles mutually-exclusive override pairs (e.g. user `upload_hvv` overrides `no_upload_hvv`).
pub fn merge_comma_flags(base: &str, extra: &str) -> String {
    let extra_tokens: Vec<String> = extra
        .split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(String::from)
        .collect();
    let extra_lower: HashSet<String> = extra_tokens.iter().map(|t| t.to_lowercase()).collect();

    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for tok in base.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        let low = tok.to_lowercase();
        let overridden_by_opposite = (low == "no_upload_hvv" && extra_lower.contains("upload_hvv"))
            || (low == "upload_hvv" && extra_lower.contains("no_upload_hvv"))
            || (low == "nodxr" && (extra_lower.contains("dxr") || extra_lower.contains("dxr12")))
            || ((low == "dxr" || low == "dxr12") && extra_lower.contains("nodxr"));
        if overridden_by_opposite {
            continue;
        }
        if seen.insert(low) {
            out.push(tok.to_string());
        }
    }

    for tok in extra_tokens {
        if seen.insert(tok.to_lowercase()) {
            out.push(tok);
        }
    }
    out.join(",")
}

/// Merges semicolon-separated `key=value` entries (such as `DXVK_CONFIG`).
/// Keys in `overrides` always take precedence over `defaults`.
pub fn merge_dxvk_config(defaults: &str, overrides: &str) -> String {
    let mut order: Vec<String> = Vec::new();
    let mut map: HashMap<String, (String, String)> = HashMap::new();

    for src in [defaults, overrides] {
        for raw in src.split(';') {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some((k, v)) = trimmed.split_once('=') {
                let k_trim = k.trim();
                let v_trim = v.trim();
                if k_trim.is_empty() {
                    continue;
                }
                let lower = k_trim.to_lowercase();
                if !map.contains_key(&lower) {
                    order.push(lower.clone());
                }
                map.insert(lower, (k_trim.to_string(), v_trim.to_string()));
            }
        }
    }

    order
        .into_iter()
        .filter_map(|k| map.remove(&k))
        .map(|(k, v)| format!("{}={}", k, v))
        .collect::<Vec<_>>()
        .join(";")
}

/// Formats a `WINE_CPU_TOPOLOGY` / `PROTON_CPU_TOPOLOGY` string clamped to the host's thread count,
/// preferring physical cores first when `core_order` is supplied.
pub fn format_cpu_topology_with_order(limit: u32, host_threads: u32, core_order: &[u32]) -> String {
    let available = if !core_order.is_empty() {
        core_order.len() as u32
    } else {
        host_threads.max(1)
    };
    let effective = limit.clamp(1, available.max(1)) as usize;
    let cpus = if !core_order.is_empty() {
        core_order
            .iter()
            .take(effective)
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
            .join(",")
    } else {
        (0..effective)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",")
    };
    format!("{}:{}", effective, cpus)
}

/// Formats a `WINE_CPU_TOPOLOGY` / `PROTON_CPU_TOPOLOGY` string clamped to the host's thread count.
pub fn format_cpu_topology(limit: u32, host_threads: u32) -> String {
    format_cpu_topology_with_order(limit, host_threads, &[])
}

/// Computes a safe DXGI reported VRAM budget (MiB) for low-VRAM GPUs (e.g. 4 GB GTX 1650)
/// reserving ~1024 MiB for Linux desktop compositor + VKD3D-Proton Vulkan overhead instead of
/// hitting 100% physical VRAM and spilling over PCIe into system RAM.
pub fn compute_low_vram_cap_mb(gpu_vram_mb: Option<u64>) -> u64 {
    match gpu_vram_mb {
        Some(mb) if mb > 0 => mb.saturating_sub(1024).clamp(1536, 3584),
        _ => 3072,
    }
}

/// Computes total disk usage (bytes) of a directory recursively.
pub fn dir_size_bytes(path: &Path) -> u64 {
    if !path.exists() {
        return 0;
    }
    WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum()
}

/// Composes the exact command + environment variables for launching a game via `umu-run`.
/// Deterministic with respect to `game`, `runner`, `umu_bin`, and `caps`.
pub fn build_launch_command(
    game: &Game,
    runner: &Runner,
    umu_bin: &Path,
    caps: &SystemCapabilities,
) -> LaunchPlan {
    let mut env = BTreeMap::new();
    let is_nvidia = caps.gpu_vendor == "nvidia";
    let profile = match game.boost_profile.as_str() {
        "stock" | "balanced" | "ultra" => game.boost_profile.as_str(),
        _ => "balanced",
    };

    // Parse user custom env first so we can respect explicit overrides & debug flags cleanly
    let mut custom_env: BTreeMap<String, String> = BTreeMap::new();
    if let Ok(serde_json::Value::Object(map)) =
        serde_json::from_str::<serde_json::Value>(&game.custom_env_json)
    {
        for (k, v) in map {
            let key = k.trim().to_string();
            if key.is_empty() {
                continue;
            }
            if let Some(val_str) = v.as_str() {
                custom_env.insert(key, val_str.to_string());
            } else if !v.is_null() {
                custom_env.insert(key, v.to_string());
            }
        }
    }

    let user_wants_debug = custom_env
        .get("PROTON_LOG")
        .is_some_and(|v| !v.is_empty() && v != "0")
        || custom_env.contains_key("WINEDEBUG");

    // 1. Core UMU / Proton paths
    env.insert("WINEPREFIX".to_string(), game.prefix_path.clone());
    env.insert("PROTONPATH".to_string(), runner.install_path.clone());
    env.insert("GAMEID".to_string(), "umu-0".to_string());

    // 2. Unified persistent per-prefix shader cache aligned with umu-run & proton-cachyos-slr
    // (`umu-run` unconditionally sets STEAM_COMPAT_SHADER_PATH=<prefix>/shadercache)
    let cache_dir = Path::new(&game.prefix_path).join("shadercache");
    let cache_dir_str = cache_dir.to_string_lossy().to_string();
    let dxvk_cache_dir = cache_dir
        .join("DXVK_state_cache")
        .to_string_lossy()
        .to_string();
    let vkd3d_cache_dir = cache_dir
        .join("VKD3D_shader_cache")
        .to_string_lossy()
        .to_string();
    env.insert("DXVK_STATE_CACHE".to_string(), "1".to_string());
    env.insert("DXVK_STATE_CACHE_PATH".to_string(), dxvk_cache_dir);
    env.insert("VKD3D_SHADER_CACHE_PATH".to_string(), vkd3d_cache_dir);
    env.insert("STEAM_COMPAT_SHADER_PATH".to_string(), cache_dir_str);
    env.insert("PROTON_LOCAL_SHADER_CACHE".to_string(), "1".to_string());

    if is_nvidia {
        let nv_cache_dir = cache_dir.join("nvidiav1").to_string_lossy().to_string();
        env.insert("__GL_SHADER_DISK_CACHE".to_string(), "1".to_string());
        env.insert(
            "__GL_SHADER_DISK_CACHE_SKIP_CLEANUP".to_string(),
            "1".to_string(),
        );
        env.insert(
            "__GL_SHADER_DISK_CACHE_SIZE".to_string(),
            "10737418240".to_string(),
        );
        env.insert(
            "__GL_SHADER_DISK_CACHE_APP_NAME".to_string(),
            "steamapp_shader_cache".to_string(),
        );
        env.insert("__GL_SHADER_DISK_CACHE_PATH".to_string(), nv_cache_dir);
        env.insert("__GL_THREADED_OPTIMIZATIONS".to_string(), "1".to_string());
    } else if matches!(caps.gpu_vendor.as_str(), "amd" | "intel") {
        let mesa_cache_dir = cache_dir.join("mesa").to_string_lossy().to_string();
        env.insert("MESA_SHADER_CACHE_DISABLE".to_string(), "false".to_string());
        env.insert("MESA_SHADER_CACHE_MAX_SIZE".to_string(), "10G".to_string());
        env.insert("MESA_DISK_CACHE_SINGLE_FILE".to_string(), "1".to_string());
        env.insert("MESA_SHADER_CACHE_DIR".to_string(), mesa_cache_dir);
    }

    // 3. Zero-overhead silent logging unless user explicitly requested debug logging
    if !user_wants_debug {
        env.insert("WINEDEBUG".to_string(), "-all".to_string());
        env.insert("DXVK_LOG_LEVEL".to_string(), "none".to_string());
        env.insert("VKD3D_DEBUG".to_string(), "none".to_string());
        env.insert("VKD3D_SHADER_DEBUG".to_string(), "none".to_string());
        env.insert("DXVK_NVAPI_LOG_LEVEL".to_string(), "none".to_string());
    }

    // 4. Portable/installed game directory for Proton gamedrive (fallback to exe parent)
    let raw_working_dir = Path::new(&game.working_dir);
    let effective_working_dir: PathBuf = if raw_working_dir.is_dir() {
        raw_working_dir.to_path_buf()
    } else if let Some(exe_parent) = Path::new(&game.exe_path).parent().filter(|p| p.is_dir()) {
        exe_parent.to_path_buf()
    } else {
        raw_working_dir.to_path_buf()
    };
    let effective_working_dir_str = effective_working_dir.to_string_lossy().to_string();
    if effective_working_dir.is_dir() {
        env.insert(
            "STEAM_COMPAT_INSTALL_PATH".to_string(),
            effective_working_dir_str.clone(),
        );
    }

    // 5. Explicit user feature toggles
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
    if !game.use_esync && !game.use_fsync {
        // Proton 11 / proton-cachyos-slr enables NTSync automatically when /dev/ntsync exists;
        // honor full sync opt-out when both Esync and Fsync are disabled.
        env.insert("PROTON_NO_NTSYNC".to_string(), "1".to_string());
    }
    if game.use_nvapi {
        env.insert("PROTON_ENABLE_NVAPI".to_string(), "1".to_string());
        env.insert("DXVK_ENABLE_NVAPI".to_string(), "1".to_string());
    } else {
        // Explicit disable is required on Proton-CachyOS & modern GE-Proton where NVAPI defaults to ON
        env.insert("PROTON_DISABLE_NVAPI".to_string(), "1".to_string());
    }

    // 6. Performance Boost Engine (profile + low VRAM + FPS cap + CPU topology)
    let mut vkd3d_flags = String::new();
    let mut dxvk_cfg = String::new();

    if profile == "balanced" || profile == "ultra" {
        if caps.has_ntsync && game.use_esync && game.use_fsync {
            env.insert("PROTON_USE_NTSYNC".to_string(), "1".to_string());
        }
        env.insert("STAGING_SHARED_MEMORY".to_string(), "1".to_string());
        env.insert("DXVK_GPLASYNCCACHE".to_string(), "1".to_string());

        if caps.gpu_vendor != "amd" {
            // Skip unnecessary AMD RDNA4 FSR4 manifest/DLL upgrade work on NVIDIA & Intel GPUs
            env.insert("PROTON_FSR4_UPGRADE".to_string(), "0".to_string());
        }
        if is_nvidia {
            vkd3d_flags = merge_comma_flags(&vkd3d_flags, "no_upload_hvv");
        }
    }

    let user_custom_dxvk_lower = custom_env
        .get("DXVK_CONFIG")
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    let user_overrides_dxvk_ll_keys = user_custom_dxvk_lower.contains("dxvk.numcompilerthreads")
        || user_custom_dxvk_lower.contains("dxvk.enableasync");

    if profile == "ultra" {
        env.insert("PROTON_VKD3D_LOWLATENCY".to_string(), "1".to_string());
        if !game.dxvk_async && !user_overrides_dxvk_ll_keys {
            // Proton-CachyOS low-latency DXVK forces DXVK_ASYNC=0 and appends dxvk.numCompilerThreads,
            // so skip it when the user requested DXVK Async or explicitly customized those DXVK_CONFIG keys.
            env.insert("PROTON_DXVK_LOWLATENCY".to_string(), "1".to_string());
        }
        if is_nvidia && game.use_nvapi {
            env.insert("DXVK_NVAPI_VKREFLEX".to_string(), "1".to_string());
        }

        let compiler_threads = caps.cpu_threads.saturating_sub(2).clamp(2, 16);
        dxvk_cfg = merge_dxvk_config(
            &dxvk_cfg,
            &format!("dxvk.numCompilerThreads={}", compiler_threads),
        );
    }

    if game.low_vram_mode {
        vkd3d_flags = merge_comma_flags(&vkd3d_flags, "no_upload_hvv,nodxr");
        let vram_cap = compute_low_vram_cap_mb(caps.gpu_vram_mb);
        dxvk_cfg = merge_dxvk_config(&dxvk_cfg, &format!("dxgi.maxDeviceMemory={}", vram_cap));
    }

    if game.fps_limit > 0 {
        let fps_str = game.fps_limit.to_string();
        env.insert("DXVK_FRAME_RATE".to_string(), fps_str.clone());
        env.insert("VKD3D_FRAME_RATE".to_string(), fps_str);
        if profile == "balanced" {
            env.insert("VKD3D_SWAPCHAIN_LATENCY_FRAMES".to_string(), "2".to_string());
        }
    }

    if game.cpu_limit > 0 {
        let topo = format_cpu_topology_with_order(
            game.cpu_limit,
            caps.cpu_threads,
            &caps.cpu_core_order,
        );
        env.insert("WINE_CPU_TOPOLOGY".to_string(), topo.clone());
        env.insert("PROTON_CPU_TOPOLOGY".to_string(), topo);
    }

    if !vkd3d_flags.is_empty() {
        env.insert("VKD3D_CONFIG".to_string(), vkd3d_flags);
    }
    if !dxvk_cfg.is_empty() {
        env.insert("DXVK_CONFIG".to_string(), dxvk_cfg);
    }

    // 7. Merge user custom_env_json (user overrides always win; DXVK_CONFIG & VKD3D_CONFIG merge cleanly)
    for (k, v) in custom_env {
        match k.as_str() {
            "VKD3D_CONFIG" => {
                let base = env.get("VKD3D_CONFIG").map(String::as_str).unwrap_or("");
                env.insert(k, merge_comma_flags(base, &v));
            }
            "DXVK_CONFIG" => {
                let base = env.get("DXVK_CONFIG").map(String::as_str).unwrap_or("");
                env.insert(k, merge_dxvk_config(base, &v));
            }
            _ => {
                env.insert(k, v);
            }
        }
    }

    // 8. Auto-detect local mod/proxy DLLs (respecting per-game toggles) using exact stem matching
    if effective_working_dir.is_dir() {
        let dll_cfg = DllOverridesConfig::from_json(&game.dll_overrides_json);
        let detected = scan_directory_dlls(&effective_working_dir, &dll_cfg);
        let auto_dlls = active_override_stems(&detected);
        if !auto_dlls.is_empty() {
            let existing = env.get("WINEDLLOVERRIDES").cloned().unwrap_or_default();
            let merged = merge_winedlloverrides(&existing, &auto_dlls);
            if !merged.is_empty() {
                env.insert("WINEDLLOVERRIDES".to_string(), merged);
            }
        }
    }

    // 9. Build wrapper command chain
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
        working_dir: effective_working_dir_str,
    }
}

/// Recursively moves files from `src_dir` into `dst_dir` without overwriting any
/// existing file in `dst_dir`, then prunes emptied directories in `src_dir`.
fn migrate_dir_without_overwriting(src_dir: &Path, dst_dir: &Path) {
    let Ok(entries) = fs::read_dir(src_dir) else {
        return;
    };
    let _ = fs::create_dir_all(dst_dir);
    for entry in entries.flatten() {
        let src = entry.path();
        let dest = dst_dir.join(entry.file_name());
        if src.is_dir() {
            migrate_dir_without_overwriting(&src, &dest);
            let _ = fs::remove_dir(&src);
        } else if src.is_file() && !dest.exists() {
            let _ = fs::rename(&src, &dest);
        }
    }
    let _ = fs::remove_dir(src_dir);
}

/// Ensures unified shader cache directories exist under `<prefix>/shadercache`
/// (matching `umu-run`'s `STEAM_COMPAT_SHADER_PATH`) and losslessly migrates any legacy
/// files previously stored in `<prefix>/shader_cache/` so compiled shaders are never wasted.
pub fn ensure_shader_cache_dirs(prefix_path: &str, caps: &SystemCapabilities) {
    let prefix = Path::new(prefix_path);
    let base = prefix.join("shadercache");
    let dxvk_dir = base.join("DXVK_state_cache");
    let vkd3d_dir = base.join("VKD3D_shader_cache");
    let nv_dir = base.join("nvidiav1");
    let mesa_dir = base.join("mesa");
    let _ = fs::create_dir_all(&dxvk_dir);
    let _ = fs::create_dir_all(&vkd3d_dir);

    if caps.gpu_vendor == "nvidia" {
        let _ = fs::create_dir_all(&nv_dir);
    } else if matches!(caps.gpu_vendor.as_str(), "amd" | "intel") {
        let _ = fs::create_dir_all(&mesa_dir);
    }

    // Losslessly migrate legacy `<prefix>/shader_cache` files into the unified `<prefix>/shadercache` tree
    let legacy = prefix.join("shader_cache");
    if legacy.is_dir() {
        if let Ok(entries) = fs::read_dir(&legacy) {
            for entry in entries.flatten() {
                let src = entry.path();
                let Some(name) = src.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if src.is_file() {
                    let lower = name.to_lowercase();
                    let dest_dir = if lower.starts_with("vkd3d-proton") {
                        &vkd3d_dir
                    } else if lower.ends_with(".dxvk-cache") {
                        &dxvk_dir
                    } else {
                        continue;
                    };
                    let dest = dest_dir.join(name);
                    if !dest.exists() {
                        let _ = fs::rename(&src, &dest);
                    }
                }
            }
        }
        let legacy_nv = legacy.join("nvidia");
        if legacy_nv.is_dir() {
            migrate_dir_without_overwriting(&legacy_nv, &nv_dir);
        }
        let legacy_mesa = legacy.join("mesa");
        if legacy_mesa.is_dir() {
            migrate_dir_without_overwriting(&legacy_mesa, &mesa_dir);
        }
        // Clean up legacy root if nothing remains
        let _ = fs::remove_dir(&legacy);
    }
}

fn format_launch_profile_summary(game: &Game, caps: &SystemCapabilities) -> String {
    format!(
        "Boost: {} | GPU: {} ({}) | VRAM Cap: {} | FPS Cap: {} | CPU Limit: {} | NTSync: {}",
        game.boost_profile,
        caps.gpu_name.as_deref().unwrap_or(&caps.gpu_vendor),
        caps.gpu_vram_mb
            .map(|m| format!("{} MiB", m))
            .unwrap_or_else(|| "unknown".to_string()),
        if game.low_vram_mode { "ON" } else { "OFF" },
        if game.fps_limit > 0 {
            game.fps_limit.to_string()
        } else {
            "Unlimited".to_string()
        },
        if game.cpu_limit > 0 {
            game.cpu_limit.to_string()
        } else {
            "Auto".to_string()
        },
        if caps.has_ntsync { "YES" } else { "NO" }
    )
}

fn write_launch_log_header<W: Write>(
    w: &mut W,
    heading: &str,
    profile_summary: &str,
    cmd_summary: &str,
    env_snapshot: &BTreeMap<String, String>,
) {
    let _ = writeln!(w, "=== {} ===", heading);
    let _ = writeln!(w, "{}", profile_summary);
    let _ = writeln!(w, "Command: {}", cmd_summary);
    for key in [
        "VKD3D_CONFIG",
        "DXVK_CONFIG",
        "WINEDLLOVERRIDES",
        "WINE_CPU_TOPOLOGY",
        "DXVK_FRAME_RATE",
        "VKD3D_FRAME_RATE",
        "VKD3D_SWAPCHAIN_PRESENT_MODE",
        "VKD3D_SWAPCHAIN_LATENCY_FRAMES",
        "PROTON_USE_NTSYNC",
        "PROTON_NO_NTSYNC",
        "PROTON_VKD3D_LOWLATENCY",
        "PROTON_DXVK_LOWLATENCY",
        "DXVK_NVAPI_VKREFLEX",
        "__GL_SHADER_DISK_CACHE_PATH",
        "VKD3D_SHADER_CACHE_PATH",
    ] {
        if let Some(val) = env_snapshot.get(key) {
            let _ = writeln!(w, "Env {}={}", key, val);
        }
    }
    let _ = w.flush();
}

/// Applies unsaved draft settings onto a loaded `Game` in memory for live previewing.
fn apply_draft_to_game(mut game: Game, draft: &GameSettingsUpdate) -> Game {
    game.name = draft.name.clone();
    game.exe_path = draft.exe_path.clone();
    game.working_dir = draft.working_dir.clone();
    game.runner_id = draft.runner_id.clone();
    game.launch_args = draft.launch_args.clone();
    game.use_gamemode = draft.use_gamemode;
    game.use_mangohud = draft.use_mangohud;
    game.use_fsr = draft.use_fsr;
    game.dxvk_async = draft.dxvk_async;
    game.use_esync = draft.use_esync;
    game.use_fsync = draft.use_fsync;
    game.use_nvapi = draft.use_nvapi;
    game.boost_profile = draft.boost_profile.clone();
    game.fps_limit = draft.fps_limit;
    game.cpu_limit = draft.cpu_limit;
    game.low_vram_mode = draft.low_vram_mode;
    game.custom_env_json = draft.custom_env_json.clone();
    game.dll_overrides_json = draft.dll_overrides_json.clone();
    game.auto_install_deps = draft.auto_install_deps;
    game
}

/// Builds a full diagnostic preview of how a game will launch, including warnings and shader cache size.
/// If `draft` is provided, previews the unsaved settings live without mutating the database.
pub fn preview_game_launch(
    db: &Database,
    paths: &AppPaths,
    game_id: &str,
    draft: Option<&GameSettingsUpdate>,
) -> Result<LaunchPlanPreview, String> {
    let saved = db
        .get_game(game_id)?
        .ok_or_else(|| format!("Game '{}' tidak ditemukan", game_id))?;
    let game = match draft {
        Some(d) => apply_draft_to_game(saved, d),
        None => saved,
    };

    let runner = db
        .get_runner(&game.runner_id)?
        .or_else(|| db.get_default_runner("ge-proton").ok().flatten())
        .ok_or_else(|| {
            "Runner GE-Proton untuk game ini tidak ditemukan. Pilih runner di Atur Game."
                .to_string()
        })?;

    let umu_bin = resolve_umu_binary(db, paths)
        .unwrap_or_else(|| std::path::PathBuf::from("umu-run"));

    let caps = detect_system_capabilities();
    let plan = build_launch_command(&game, &runner, &umu_bin, &caps);
    let working_dir_path = Path::new(&game.working_dir);
    let scan_report = scanner::scan_for_launch(
        Path::new(&game.exe_path),
        working_dir_path,
        Path::new(&game.prefix_path),
        &game.dll_overrides_json,
        &game.custom_env_json,
        Some(&umu_bin),
    );
    let detected_proxy_dlls = active_override_stems(&scan_report.detected_dlls);

    let prefix = Path::new(&game.prefix_path);
    let shader_cache_bytes =
        dir_size_bytes(&prefix.join("shadercache")) + dir_size_bytes(&prefix.join("shader_cache"));

    let mut warnings = Vec::new();
    let trimmed_env = game.custom_env_json.trim();
    if !trimmed_env.is_empty() {
        match serde_json::from_str::<serde_json::Value>(trimmed_env) {
            Ok(serde_json::Value::Object(_)) => {}
            _ => warnings.push(
                "Variabel Environment (JSON) belum valid — harus berupa objek JSON, mis. {\"KEY\":\"VALUE\"}."
                    .to_string(),
            ),
        }
    }
    if !Path::new(&game.exe_path).exists() {
        warnings.push(format!(
            "File executable tidak ditemukan (mungkin drive belum ter-mount): {}",
            game.exe_path
        ));
    }
    if caps.gpu_vendor == "nvidia"
        && (plan
            .env
            .get("PROTON_ENABLE_WAYLAND")
            .is_some_and(|v| v != "0" && !v.is_empty())
            || plan
                .env
                .get("PROTON_USE_WAYLAND")
                .is_some_and(|v| v != "0" && !v.is_empty()))
    {
        warnings.push(
            "PROTON_ENABLE_WAYLAND aktif pada GPU NVIDIA — dapat menyebabkan blackscreen (MESA-EGL dri2) di dalam steamrt4. Sebaiknya hapus atau set ke 0."
                .to_string(),
        );
    }
    if plan
        .env
        .get("PROTON_USE_WINED3D")
        .is_some_and(|v| v != "0" && !v.is_empty())
        || plan
            .env
            .get("PROTON_USE_WINED3D11")
            .is_some_and(|v| v != "0" && !v.is_empty())
    {
        warnings.push(
            "PROTON_USE_WINED3D aktif — menerjemahkan DirectX ke OpenGL jauh lebih lambat dibanding Vulkan (DXVK/VKD3D)."
                .to_string(),
        );
    }
    let is_legacy = scan_report.compat_tier == "legacy";
    if is_legacy {
        if game.boost_profile == "ultra" {
            warnings.push(
                "Game klasik 32-bit/DX9 terdeteksi menggunakan Boost Ultra — Low-Latency/Reflex berisiko membuat game abort/crash. Gunakan Seimbang atau klik Auto-Boost."
                    .to_string(),
            );
        }
        if game.fps_limit == 0 {
            warnings.push(
                "Batas FPS belum disetel pada game klasik 32-bit/DX9 — pada monitor >60Hz disarankan kunci ke 60 FPS agar physics/engine tetap stabil."
                    .to_string(),
            );
        }
        if caps.cpu_threads > 8 && (game.cpu_limit == 0 || game.cpu_limit > 8) {
            warnings.push(format!(
                "CPU Anda memiliki {} thread. Game klasik 32-bit/DX9 sering mengalami deadlock jika melihat terlalu banyak thread — disarankan batasi ke 8 Thread.",
                caps.cpu_threads
            ));
        }
        if game.use_gamemode && scan_report.arch == "x86" {
            warnings.push(
                "GameMode aktif pada binary 32-bit (x86) — di dalam steamrt4 hal ini sering memicu spam peringatan libgamemode.so tanpa manfaat berarti."
                    .to_string(),
            );
        }
    } else {
        if caps.gpu_vendor == "nvidia" && !game.use_nvapi {
            warnings.push(
                "GPU NVIDIA terdeteksi tetapi NVAPI dinonaktifkan — Reflex & optimasi khusus NVIDIA tidak aktif."
                    .to_string(),
            );
        }
        if caps.has_gamemode && !game.use_gamemode {
            warnings.push(
                "GameMode terpasang di sistem tetapi belum diaktifkan untuk game ini."
                    .to_string(),
            );
        }
        if caps.cpu_threads >= 24 && game.cpu_limit == 0 {
            warnings.push(format!(
                "CPU Anda memiliki {} thread. Untuk game Frostbite/D3D12 (seperti EA FC), membatasi 16 thread sering membuat frame pacing lebih mulus.",
                caps.cpu_threads
            ));
        }
    }
    if game.boost_profile == "ultra" && game.dxvk_async {
        warnings.push(
            "DXVK Async aktif: PROTON_DXVK_LOWLATENCY dilewati agar opsi DXVK Async Anda tetap dipakai (VKD3D Low-Latency tetap aktif)."
                .to_string(),
        );
    }
    if !scan_report.missing_verbs.is_empty() && scan_report.installer_tool.is_none() {
        warnings.push(format!(
            "Runtime Windows belum terpasang ({}) dan umu-run / winetricks tidak ditemukan di sistem.",
            scan_report.missing_verbs.join(", ")
        ));
    }

    Ok(LaunchPlanPreview {
        plan,
        detected_proxy_dlls,
        scan_report,
        shader_cache_bytes,
        warnings,
    })
}

/// Computes universal recommended Boost settings from `game`, host `caps`, and detected PE `compat`.
pub fn compute_recommended_boost_update(
    game: &Game,
    caps: &SystemCapabilities,
    compat: &GameCompatProfile,
) -> GameSettingsUpdate {
    // Strip dangerous Wayland Proton overrides on NVIDIA to prevent blackscreen
    let cleaned_custom_env = if caps.gpu_vendor == "nvidia" {
        if let Ok(serde_json::Value::Object(mut map)) =
            serde_json::from_str::<serde_json::Value>(&game.custom_env_json)
        {
            map.remove("PROTON_ENABLE_WAYLAND");
            map.remove("PROTON_USE_WAYLAND");
            serde_json::to_string(&map).unwrap_or_else(|_| "{}".to_string())
        } else {
            "{}".to_string()
        }
    } else if serde_json::from_str::<serde_json::Value>(&game.custom_env_json)
        .is_ok_and(|v| v.is_object())
    {
        game.custom_env_json.clone()
    } else {
        "{}".to_string()
    };

    if compat.is_legacy() {
        let recommended_fps = if game.fps_limit > 0 {
            game.fps_limit
        } else {
            60
        };
        let recommended_cpu_limit = if caps.cpu_threads > 8 {
            if game.cpu_limit > 0 {
                game.cpu_limit.min(8)
            } else {
                8
            }
        } else {
            0
        };

        return GameSettingsUpdate {
            id: game.id.clone(),
            name: game.name.clone(),
            exe_path: game.exe_path.clone(),
            working_dir: game.working_dir.clone(),
            runner_id: game.runner_id.clone(),
            launch_args: game.launch_args.clone(),
            use_gamemode: false,
            use_mangohud: game.use_mangohud,
            use_fsr: false,
            dxvk_async: false,
            use_esync: true,
            use_fsync: true,
            use_nvapi: false,
            boost_profile: "balanced".to_string(),
            fps_limit: recommended_fps,
            cpu_limit: recommended_cpu_limit,
            low_vram_mode: false,
            custom_env_json: cleaned_custom_env,
            dll_overrides_json: game.dll_overrides_json.clone(),
            auto_install_deps: game.auto_install_deps,
        };
    }

    let recommended_cpu_limit = if game.cpu_limit > 0 {
        game.cpu_limit.min(caps.cpu_threads.max(1))
    } else if caps.cpu_threads >= 24 {
        16
    } else {
        0
    };

    GameSettingsUpdate {
        id: game.id.clone(),
        name: game.name.clone(),
        exe_path: game.exe_path.clone(),
        working_dir: game.working_dir.clone(),
        runner_id: game.runner_id.clone(),
        launch_args: game.launch_args.clone(),
        use_gamemode: caps.has_gamemode,
        use_mangohud: game.use_mangohud,
        use_fsr: game.use_fsr,
        dxvk_async: false,
        use_esync: true,
        use_fsync: true,
        use_nvapi: caps.gpu_vendor == "nvidia",
        boost_profile: "ultra".to_string(),
        fps_limit: game.fps_limit,
        cpu_limit: recommended_cpu_limit,
        low_vram_mode: false,
        custom_env_json: cleaned_custom_env,
        dll_overrides_json: game.dll_overrides_json.clone(),
        auto_install_deps: game.auto_install_deps,
    }
}

/// Applies hardware- and architecture-aware optimal Boost settings to a game in one click.
pub fn apply_recommended_boost(
    db: &Database,
    paths: &AppPaths,
    game_id: &str,
) -> Result<Game, String> {
    let caps = detect_system_capabilities();
    apply_recommended_boost_with_caps(db, paths, game_id, &caps)
}

pub fn apply_recommended_boost_with_caps(
    db: &Database,
    paths: &AppPaths,
    game_id: &str,
    caps: &SystemCapabilities,
) -> Result<Game, String> {
    let game = db
        .get_game(game_id)?
        .ok_or_else(|| format!("Game '{}' tidak ditemukan", game_id))?;

    let compat = detect_exe_profile(Path::new(&game.exe_path));
    let update = compute_recommended_boost_update(&game, caps, &compat);

    let updated = db.update_game_settings(&update)?;
    if let Some(ref existing_desktop) = updated.desktop_entry_path {
        if !existing_desktop.is_empty() {
            if let Ok(new_path) = desktop_entry::create_desktop_entry(&updated, paths) {
                let path_str = new_path.to_string_lossy().to_string();
                let _ = db.update_desktop_entry_path(&updated.id, Some(&path_str));
            }
        }
    }

    db.get_game(&updated.id)?
        .ok_or_else(|| "Game tidak ditemukan".to_string())
}

/// Clears cached DXVK / VKD3D / GPU shaders for a game prefix and returns bytes freed.
pub fn clear_game_shader_cache(
    db: &Database,
    paths: &AppPaths,
    game_id: &str,
) -> Result<u64, String> {
    let game = db
        .get_game(game_id)?
        .ok_or_else(|| format!("Game '{}' tidak ditemukan", game_id))?;

    let prefix = Path::new(&game.prefix_path);
    if !prefix.starts_with(&paths.prefixes_dir) {
        return Err("Path prefix berada di luar direktori ExeForge, pembersihan dibatalkan demi keamanan.".to_string());
    }

    let mut freed = 0u64;
    for folder in ["shader_cache", "shadercache"] {
        let target = prefix.join(folder);
        if target.exists() {
            freed += dir_size_bytes(&target);
            fs::remove_dir_all(&target)
                .map_err(|e| format!("Gagal menghapus cache shader '{}': {}", target.display(), e))?;
        }
    }

    let _ = fs::create_dir_all(prefix.join("shadercache"));
    Ok(freed)
}

fn emit_prelaunch(
    app: Option<&AppHandle>,
    game_id: &str,
    stage: &str,
    message: impl Into<String>,
    is_warning: bool,
) {
    if let Some(handle) = app {
        let _ = handle.emit(
            "prelaunch-status",
            PreLaunchStatusEvent {
                game_id: game_id.to_string(),
                stage: stage.to_string(),
                message: message.into(),
                is_warning,
            },
        );
    }
}

/// Drains a child process stdout/stderr pipe line-by-line using lossy UTF-8 decoding
/// so non-UTF8 Windows/Wine output never aborts reading or deadlocks the child process.
pub fn drain_pipe_lossy<R: std::io::Read, F: FnMut(String)>(pipe: R, mut on_line: F) {
    let mut reader = BufReader::new(pipe);
    let mut buf = Vec::with_capacity(512);
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Ok(_) => {
                while matches!(buf.last(), Some(b'\n' | b'\r')) {
                    buf.pop();
                }
                let line = String::from_utf8_lossy(&buf).into_owned();
                on_line(line);
            }
            Err(_) => break,
        }
    }
}

fn log_prelaunch_line(
    shared_log: &Arc<Mutex<Option<BufWriter<File>>>>,
    echo_stderr: bool,
    line: &str,
) {
    if echo_stderr {
        eprintln!("[PreLaunch] {}", line);
    }
    if let Ok(mut guard) = shared_log.lock() {
        if let Some(ref mut w) = *guard {
            let _ = writeln!(w, "[PRELAUNCH] {}", line);
            let _ = w.flush();
        }
    }
}

fn run_prelaunch_scan_and_install(
    app: Option<&AppHandle>,
    game: &Game,
    umu_bin: &Path,
    runner_path: &Path,
    logs_dir: &Path,
    shared_log: &Arc<Mutex<Option<BufWriter<File>>>>,
    echo_stderr: bool,
) {
    let scan = scanner::scan_for_launch(
        Path::new(&game.exe_path),
        Path::new(&game.working_dir),
        Path::new(&game.prefix_path),
        &game.dll_overrides_json,
        &game.custom_env_json,
        Some(umu_bin),
    );

    if scan.compat_tier != "unknown" && !scan.compat_summary.is_empty() {
        log_prelaunch_line(
            shared_log,
            echo_stderr,
            &format!("Profil Game: {}", scan.compat_summary),
        );
    }

    if let Some(ref overrides) = scan.effective_winedlloverrides {
        let msg = format!("DLL Overrides aktif: WINEDLLOVERRIDES={}", overrides);
        log_prelaunch_line(shared_log, echo_stderr, &msg);
        emit_prelaunch(app, &game.id, "dll-overrides", msg, false);
    } else {
        log_prelaunch_line(
            shared_log,
            echo_stderr,
            "Tidak ada proxy/mod DLL override lokal yang aktif.",
        );
    }

    if !scan.required_runtimes.is_empty() {
        let summary: Vec<String> = scan
            .required_runtimes
            .iter()
            .map(|r| {
                format!(
                    "{} ({})",
                    r.verb,
                    if r.installed { "terpasang" } else { "hilang" }
                )
            })
            .collect();
        let msg = format!("PE IAT Runtime ({}): {}", scan.arch, summary.join(", "));
        log_prelaunch_line(shared_log, echo_stderr, &msg);
        emit_prelaunch(app, &game.id, "pe-scan", msg, false);
    }

    if game.auto_install_deps && !scan.missing_verbs.is_empty() {
        if let Some(ref tool) = scan.installer_tool {
            let msg = format!(
                "Memasang runtime Windows hilang ({}) secara otomatis via {}...",
                scan.missing_verbs.join(", "),
                tool
            );
            log_prelaunch_line(shared_log, echo_stderr, &msg);
            emit_prelaunch(app, &game.id, "installing-deps", msg, false);

            let wt_log = logs_dir.join(format!("{}-winetricks.log", game.id));
            match run_winetricks_blocking(
                None,
                &game.id,
                Some(umu_bin),
                runner_path,
                Path::new(&game.prefix_path),
                &scan.missing_verbs,
                &wt_log,
            ) {
                Ok(()) => {
                    scanner::record_installed_verbs_in_prefix(
                        Path::new(&game.prefix_path),
                        &scan.missing_verbs,
                    );
                    let ok_msg = format!(
                        "Runtime selesai dipasang: {}",
                        scan.missing_verbs.join(", ")
                    );
                    log_prelaunch_line(shared_log, echo_stderr, &ok_msg);
                    emit_prelaunch(app, &game.id, "deps-ready", ok_msg, false);
                }
                Err(err) => {
                    let warn_msg = format!(
                        "Peringatan pemasangan runtime ({}): {} — melanjutkan peluncuran game.",
                        scan.missing_verbs.join(", "),
                        err
                    );
                    log_prelaunch_line(shared_log, echo_stderr, &warn_msg);
                    emit_prelaunch(app, &game.id, "deps-warning", warn_msg, true);
                }
            }
        } else {
            let warn_msg = format!(
                "Runtime hilang ({}), namun winetricks/protontricks tidak tersedia — melanjutkan peluncuran game.",
                scan.missing_verbs.join(", ")
            );
            log_prelaunch_line(shared_log, echo_stderr, &warn_msg);
            emit_prelaunch(app, &game.id, "deps-missing-tool", warn_msg, true);
        }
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
    let _ = fs::create_dir_all(Path::new(&game.prefix_path).join("drive_c"));
    ensure_shader_cache_dirs(&game.prefix_path, &caps);

    let log_path = paths.logs_dir.join(format!("{}.log", game.id));
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let log_cmd_summary = format!("{} {:?}", plan.program, plan.args);
    let log_profile_summary = format_launch_profile_summary(&game, &caps);
    let log_env_snapshot = plan.env.clone();

    // Register running slot immediately so double-clicks and pre-launch runtime checks are serialized
    tracker.insert(
        game.id.clone(),
        RunningProcess {
            pid: 0,
            prefix_path: game.prefix_path.clone(),
            proton_path: runner.install_path.clone(),
        },
    );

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
    let logs_dir = paths.logs_dir.clone();
    let runner_path = runner.install_path.clone();
    let umu_bin_owned = umu_bin.clone();

    std::thread::spawn(move || {
        use tauri::Manager;

        let log_writer = File::create(&log_path).ok().map(BufWriter::new);
        let shared_log = Arc::new(Mutex::new(log_writer));
        if let Ok(mut guard) = shared_log.lock() {
            if let Some(ref mut w) = *guard {
                write_launch_log_header(
                    w,
                    "ExeForge Launch",
                    &log_profile_summary,
                    &log_cmd_summary,
                    &log_env_snapshot,
                );
            }
        }

        run_prelaunch_scan_and_install(
            Some(&app),
            &game,
            &umu_bin_owned,
            Path::new(&runner_path),
            &logs_dir,
            &shared_log,
            false,
        );

        let still_active = app
            .try_state::<crate::AppState>()
            .is_none_or(|s| s.tracker.is_running(&game_id_owned));
        if !still_active {
            let _ = app.emit(
                "game-status",
                GameStatusEvent {
                    game_id: game_id_owned,
                    running: false,
                    exit_code: None,
                    error: None,
                },
            );
            return;
        }

        let mut cmd = Command::new(&plan.program);
        cmd.args(&plan.args)
            .envs(&plan.env)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if Path::new(&plan.working_dir).is_dir() {
            cmd.current_dir(&plan.working_dir);
        }

        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                if let Some(state) = app.try_state::<crate::AppState>() {
                    state.tracker.remove(&game_id_owned);
                }
                let _ = app.emit(
                    "game-status",
                    GameStatusEvent {
                        game_id: game_id_owned,
                        running: false,
                        exit_code: None,
                        error: Some(format!("Gagal menjalankan '{}': {}", plan.program, e)),
                    },
                );
                return;
            }
        };

        let pid = child.id();
        if let Some(state) = app.try_state::<crate::AppState>() {
            state.tracker.insert(
                game_id_owned.clone(),
                RunningProcess {
                    pid,
                    prefix_path: game.prefix_path.clone(),
                    proton_path: runner_path.clone(),
                },
            );
        }

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let (out_done_tx, out_done_rx) = mpsc::channel::<()>();
        let log_out = Arc::clone(&shared_log);
        let _out_t = std::thread::spawn(move || {
            if let Some(pipe) = stdout {
                let mut count = 0usize;
                drain_pipe_lossy(pipe, |line| {
                    if let Ok(mut guard) = log_out.lock() {
                        if let Some(ref mut w) = *guard {
                            let _ = writeln!(w, "[OUT] {}", line);
                            count += 1;
                            if count.is_multiple_of(16) {
                                let _ = w.flush();
                            }
                        }
                    }
                });
                if let Ok(mut guard) = log_out.lock() {
                    if let Some(ref mut w) = *guard {
                        let _ = w.flush();
                    }
                }
            }
            let _ = out_done_tx.send(());
        });

        let (err_done_tx, err_done_rx) = mpsc::channel::<()>();
        let log_err = Arc::clone(&shared_log);
        let _err_t = std::thread::spawn(move || {
            if let Some(pipe) = stderr {
                let mut count = 0usize;
                drain_pipe_lossy(pipe, |line| {
                    if let Ok(mut guard) = log_err.lock() {
                        if let Some(ref mut w) = *guard {
                            let _ = writeln!(w, "[ERR] {}", line);
                            count += 1;
                            if count.is_multiple_of(8) {
                                let _ = w.flush();
                            }
                        }
                    }
                });
                if let Ok(mut guard) = log_err.lock() {
                    if let Some(ref mut w) = *guard {
                        let _ = w.flush();
                    }
                }
            }
            let _ = err_done_tx.send(());
        });

        let wait_res = child.wait();
        // Wait briefly for stdout/stderr readers to drain trailing lines (e.g. crash output),
        // without blocking indefinitely if a lingering grandchild inherited pipe FDs.
        let _ = out_done_rx.recv_timeout(Duration::from_millis(300));
        let _ = err_done_rx.recv_timeout(Duration::from_millis(300));
        if let Ok(mut guard) = shared_log.lock() {
            if let Some(ref mut w) = *guard {
                let _ = w.flush();
            }
        }

        let was_tracked = if let Some(state) = app.try_state::<crate::AppState>() {
            state.tracker.remove(&game_id_owned).is_some()
        } else {
            false
        };

        if let Ok(db_conn) = Database::open(&db_path) {
            let _ = db_conn.touch_last_played(&game_id_owned, Utc::now().timestamp());
        }

        let (exit_code, error) = match wait_res {
            Ok(status) => {
                let code = status.code();
                let err = if was_tracked && code.is_some_and(|c| c != 0) {
                    Some(format!(
                        "Game berhenti dengan exit code {}. Buka Atur Game → Lihat Log Eksekusi untuk detail.",
                        code.unwrap()
                    ))
                } else {
                    None
                };
                (code, err)
            }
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

    if !Path::new(&game.exe_path).exists() {
        return Err(format!("Executable game tidak ditemukan: {}", game.exe_path));
    }

    let runner = db
        .get_runner(&game.runner_id)?
        .or_else(|| db.get_default_runner("ge-proton").ok().flatten())
        .ok_or_else(|| "Runner GE-Proton tidak ditemukan.".to_string())?;

    let umu_bin = resolve_umu_binary(&db, &paths)
        .ok_or_else(|| "Binary umu-run tidak ditemukan.".to_string())?;

    let caps = detect_system_capabilities();
    let plan = build_launch_command(&game, &runner, &umu_bin, &caps);
    db.touch_last_played(game_id, Utc::now().timestamp())?;
    let _ = fs::create_dir_all(Path::new(&game.prefix_path).join("drive_c"));
    ensure_shader_cache_dirs(&game.prefix_path, &caps);

    let log_path = paths.logs_dir.join(format!("{}.log", game.id));
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let log_cmd_summary = format!("{} {:?}", plan.program, plan.args);
    let log_profile_summary = format_launch_profile_summary(&game, &caps);
    let shared_log = Arc::new(Mutex::new(File::create(&log_path).ok().map(BufWriter::new)));
    if let Ok(mut guard) = shared_log.lock() {
        if let Some(ref mut w) = *guard {
            write_launch_log_header(
                w,
                "ExeForge Headless Launch",
                &log_profile_summary,
                &log_cmd_summary,
                &plan.env,
            );
        }
    }

    run_prelaunch_scan_and_install(
        None,
        &game,
        &umu_bin,
        Path::new(&runner.install_path),
        &paths.logs_dir,
        &shared_log,
        true,
    );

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
        .map_err(|e| format!("Gagal menjalankan game: {}", e))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let (out_done_tx, out_done_rx) = mpsc::channel::<()>();
    let log_out = Arc::clone(&shared_log);
    let _out_t = std::thread::spawn(move || {
        if let Some(pipe) = stdout {
            let mut count = 0usize;
            drain_pipe_lossy(pipe, |line| {
                println!("{}", line);
                if let Ok(mut guard) = log_out.lock() {
                    if let Some(ref mut w) = *guard {
                        let _ = writeln!(w, "[OUT] {}", line);
                        count += 1;
                        if count.is_multiple_of(16) {
                            let _ = w.flush();
                        }
                    }
                }
            });
            if let Ok(mut guard) = log_out.lock() {
                if let Some(ref mut w) = *guard {
                    let _ = w.flush();
                }
            }
        }
        let _ = out_done_tx.send(());
    });

    let (err_done_tx, err_done_rx) = mpsc::channel::<()>();
    let log_err = Arc::clone(&shared_log);
    let _err_t = std::thread::spawn(move || {
        if let Some(pipe) = stderr {
            let mut count = 0usize;
            drain_pipe_lossy(pipe, |line| {
                eprintln!("{}", line);
                if let Ok(mut guard) = log_err.lock() {
                    if let Some(ref mut w) = *guard {
                        let _ = writeln!(w, "[ERR] {}", line);
                        count += 1;
                        if count.is_multiple_of(8) {
                            let _ = w.flush();
                        }
                    }
                }
            });
            if let Ok(mut guard) = log_err.lock() {
                if let Some(ref mut w) = *guard {
                    let _ = w.flush();
                }
            }
        }
        let _ = err_done_tx.send(());
    });

    let status = child
        .wait()
        .map_err(|e| format!("Gagal menjalankan game: {}", e))?;

    let _ = out_done_rx.recv_timeout(Duration::from_millis(300));
    let _ = err_done_rx.recv_timeout(Duration::from_millis(300));
    if let Ok(mut guard) = shared_log.lock() {
        if let Some(ref mut w) = *guard {
            let _ = w.flush();
        }
    }

    Ok(status.code().unwrap_or(0))
}

/// Stops a running game process group (on Unix) and terminates its Wine server cleanly,
/// escalating to SIGKILL if the process group ignores SIGTERM.
pub fn stop_game_process(tracker: &ProcessTracker, game_id: &str) -> Result<(), String> {
    let proc_info = tracker
        .remove(game_id)
        .ok_or_else(|| "Game tidak sedang berjalan.".to_string())?;

    if proc_info.pid == 0 {
        return Ok(());
    }

    #[cfg(unix)]
    {
        let pgid_arg = format!("-{}", proc_info.pid);
        let pid_arg = proc_info.pid.to_string();

        let pg_status = Command::new("kill")
            .args(["-TERM", &pgid_arg])
            .status()
            .map_err(|e| format!("Gagal menghentikan process group {}: {}", proc_info.pid, e))?;

        if !pg_status.success() {
            let _ = Command::new("kill").args(["-TERM", &pid_arg]).status();
        }

        let wineserver = Path::new(&proc_info.proton_path).join("files/bin/wineserver");
        if wineserver.is_file() {
            let _ = Command::new(wineserver)
                .arg("-k")
                .env("WINEPREFIX", &proc_info.prefix_path)
                .status();
        }

        // Wait briefly for graceful termination, then escalate to SIGKILL if still alive
        for _ in 0..6 {
            let alive = Command::new("kill")
                .args(["-0", &pgid_arg])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if !alive {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }

        let still_alive = Command::new("kill")
            .args(["-0", &pgid_arg])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if still_alive {
            let _ = Command::new("kill").args(["-KILL", &pgid_arg]).status();
            let _ = Command::new("kill").args(["-KILL", &pid_arg]).status();
        }
    }
    #[cfg(not(unix))]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &proc_info.pid.to_string(), "/T", "/F"])
            .status();
    }

    Ok(())
}

/// Runs a Wine/Proton prefix maintenance tool (`winecfg` or `kill-wineserver`) for a game.
pub fn run_prefix_tool(
    db: &Database,
    paths: &AppPaths,
    game_id: &str,
    tool: &str,
) -> Result<(), String> {
    let game = db
        .get_game(game_id)?
        .ok_or_else(|| format!("Game '{}' tidak ditemukan", game_id))?;

    let runner = db
        .get_runner(&game.runner_id)?
        .or_else(|| db.get_default_runner("ge-proton").ok().flatten())
        .ok_or_else(|| "Runner GE-Proton tidak ditemukan.".to_string())?;

    match tool {
        "winecfg" => {
            let umu_bin = resolve_umu_binary(db, paths).ok_or_else(|| {
                "Binary umu-run tidak ditemukan. Unduh UMU-Launcher di Runner Manager."
                    .to_string()
            })?;
            Command::new(umu_bin)
                .arg("winecfg")
                .env("WINEPREFIX", &game.prefix_path)
                .env("PROTONPATH", &runner.install_path)
                .env("GAMEID", "umu-0")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("Gagal membuka winecfg: {}", e))?;
            Ok(())
        }
        "kill-wineserver" => {
            let proton_ws = Path::new(&runner.install_path).join("files/bin/wineserver");
            let ws_bin = if proton_ws.is_file() {
                proton_ws
            } else if let Some(sys_ws) = find_executable_in_path("wineserver") {
                sys_ws
            } else {
                return Err("Binary wineserver tidak ditemukan.".to_string());
            };
            Command::new(ws_bin)
                .arg("-k")
                .env("WINEPREFIX", &game.prefix_path)
                .status()
                .map_err(|e| format!("Gagal menghentikan wineserver: {}", e))?;
            Ok(())
        }
        other => Err(format!("Alat prefix tidak dikenal: {}", other)),
    }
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
            boost_profile: "balanced".to_string(),
            fps_limit: 0,
            cpu_limit: 0,
            low_vram_mode: false,
            custom_env_json: "{\"MY_FLAG\":\"abc\"}".to_string(),
            dll_overrides_json: "{}".to_string(),
            auto_install_deps: true,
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
            is_managed: true,
        }
    }

    fn nvidia_4gb_32t_caps() -> SystemCapabilities {
        SystemCapabilities {
            has_gamemode: true,
            has_mangohud: true,
            has_gamescope: false,
            has_vulkaninfo: true,
            has_winetricks: true,
            has_umu_system: true,
            has_iso_tools: true,
            has_ntsync: true,
            gpu_vendor: "nvidia".to_string(),
            gpu_name: Some("NVIDIA GeForce GTX 1650".to_string()),
            gpu_vram_mb: Some(4096),
            cpu_threads: 32,
            cpu_core_order: (0..32).collect(),
            is_low_vram: true,
        }
    }

    fn amd_caps() -> SystemCapabilities {
        SystemCapabilities {
            has_gamemode: false,
            has_mangohud: false,
            has_gamescope: false,
            has_vulkaninfo: true,
            has_winetricks: false,
            has_umu_system: false,
            has_iso_tools: false,
            has_ntsync: false,
            gpu_vendor: "amd".to_string(),
            gpu_name: Some("AMD Radeon RX 6700 XT".to_string()),
            gpu_vram_mb: Some(12288),
            cpu_threads: 16,
            cpu_core_order: vec![0, 2, 4, 6, 8, 10, 12, 14, 1, 3, 5, 7, 9, 11, 13, 15],
            is_low_vram: false,
        }
    }

    #[test]
    fn test_build_launch_command_full_optimizations() {
        let game = dummy_game();
        let runner = dummy_runner();
        let caps = nvidia_4gb_32t_caps();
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
        assert_eq!(
            plan.env.get("STEAM_COMPAT_SHADER_PATH").unwrap(),
            "/home/u/.local/share/exeforge/prefixes/g1/shadercache"
        );
        assert_eq!(
            plan.env.get("DXVK_STATE_CACHE_PATH").unwrap(),
            "/home/u/.local/share/exeforge/prefixes/g1/shadercache/DXVK_state_cache"
        );
        assert_eq!(
            plan.env.get("VKD3D_SHADER_CACHE_PATH").unwrap(),
            "/home/u/.local/share/exeforge/prefixes/g1/shadercache/VKD3D_shader_cache"
        );
        assert_eq!(
            plan.env.get("__GL_SHADER_DISK_CACHE_PATH").unwrap(),
            "/home/u/.local/share/exeforge/prefixes/g1/shadercache/nvidiav1"
        );
        assert_eq!(
            plan.env.get("__GL_SHADER_DISK_CACHE_APP_NAME").unwrap(),
            "steamapp_shader_cache"
        );
        assert_eq!(
            plan.env.get("__GL_SHADER_DISK_CACHE_SIZE").unwrap(),
            "10737418240"
        );
        assert_eq!(plan.env.get("PROTON_LOCAL_SHADER_CACHE").unwrap(), "1");
        assert_eq!(plan.env.get("PROTON_FSR4_UPGRADE").unwrap(), "0");
        assert_eq!(plan.env.get("DXVK_ASYNC").unwrap(), "1");
        assert_eq!(plan.env.get("PROTON_NO_ESYNC").unwrap(), "1");
        assert!(!plan.env.contains_key("PROTON_NO_FSYNC"));
        assert!(!plan.env.contains_key("PROTON_USE_NTSYNC")); // esync disabled
        assert_eq!(plan.env.get("PROTON_ENABLE_NVAPI").unwrap(), "1");
        assert!(!plan.env.contains_key("PROTON_DISABLE_NVAPI"));
        assert_eq!(plan.env.get("VKD3D_CONFIG").unwrap(), "no_upload_hvv");
        assert_eq!(plan.env.get("WINEDEBUG").unwrap(), "-all");
        assert_eq!(plan.env.get("MY_FLAG").unwrap(), "abc");
    }

    #[test]
    fn test_build_launch_command_ultra_low_vram_nvidia() {
        let mut game = dummy_game();
        game.use_esync = true;
        game.use_fsync = true;
        game.dxvk_async = false;
        game.boost_profile = "ultra".to_string();
        game.low_vram_mode = true;
        game.fps_limit = 60;
        game.cpu_limit = 16;
        game.custom_env_json = "{\"DXVK_CONFIG\":\"dxgi.syncInterval=0\",\"VKD3D_CONFIG\":\"dxr\"}".to_string();

        let runner = dummy_runner();
        let caps = nvidia_4gb_32t_caps();
        let umu = PathBuf::from("/usr/bin/umu-run");
        let plan = build_launch_command(&game, &runner, &umu, &caps);

        assert_eq!(plan.env.get("PROTON_USE_NTSYNC").unwrap(), "1");
        assert_eq!(plan.env.get("PROTON_VKD3D_LOWLATENCY").unwrap(), "1");
        assert_eq!(plan.env.get("PROTON_DXVK_LOWLATENCY").unwrap(), "1");
        assert_eq!(plan.env.get("DXVK_NVAPI_VKREFLEX").unwrap(), "1");
        assert_eq!(plan.env.get("DXVK_FRAME_RATE").unwrap(), "60");
        assert_eq!(plan.env.get("VKD3D_FRAME_RATE").unwrap(), "60");
        assert_eq!(
            plan.env.get("WINE_CPU_TOPOLOGY").unwrap(),
            "16:0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15"
        );
        assert_eq!(plan.env.get("VKD3D_CONFIG").unwrap(), "no_upload_hvv,dxr");
        let dxvk_cfg = plan.env.get("DXVK_CONFIG").unwrap();
        assert!(dxvk_cfg.contains("dxvk.numCompilerThreads=16"));
        assert!(dxvk_cfg.contains("dxgi.maxDeviceMemory=3072"));
        assert!(dxvk_cfg.contains("dxgi.syncInterval=0"));
        assert!(!plan.env.contains_key("PROTON_ENABLE_WAYLAND"));
    }

    #[test]
    fn test_build_launch_command_nvapi_disabled_and_amd_mesa_cache() {
        let mut game = dummy_game();
        game.use_nvapi = false;
        game.boost_profile = "stock".to_string();
        game.custom_env_json = "{\"PROTON_LOG\":\"1\"}".to_string();

        let runner = dummy_runner();
        let caps = amd_caps();
        let umu = PathBuf::from("/home/u/.local/share/exeforge/runners/umu/umu-run");
        let plan = build_launch_command(&game, &runner, &umu, &caps);

        assert_eq!(plan.program, "/home/u/.local/share/exeforge/runners/umu/umu-run");
        assert_eq!(plan.args[0], "/games/Celeste/Celeste.exe");
        assert_eq!(plan.env.get("PROTON_DISABLE_NVAPI").unwrap(), "1");
        assert!(!plan.env.contains_key("PROTON_ENABLE_NVAPI"));
        assert!(!plan.env.contains_key("__GL_SHADER_DISK_CACHE"));
        assert_eq!(
            plan.env.get("MESA_SHADER_CACHE_DIR").unwrap(),
            "/home/u/.local/share/exeforge/prefixes/g1/shadercache/mesa"
        );
        // Debug log requested by user -> must not force WINEDEBUG=-all
        assert!(!plan.env.contains_key("WINEDEBUG"));
    }

    #[test]
    fn test_detect_local_dll_overrides_exact_stem_merge() {
        let tmp = tempfile::tempdir().unwrap();
        let game_dir = tmp.path();
        File::create(game_dir.join("version.dll")).unwrap();
        File::create(game_dir.join("dinput8.dll")).unwrap();
        File::create(game_dir.join("some_random_game_lib.dll")).unwrap();

        let detected = detect_local_dll_overrides(game_dir);
        assert_eq!(detected, vec!["dinput8".to_string(), "version".to_string()]);

        // Verify exact stem matching: `custom_version=d` must NOT block `version=n,b`
        let merged = merge_winedlloverrides("custom_version=d;dinput8.dll=b", &detected);
        assert_eq!(merged, "custom_version=d;dinput8.dll=b;version=n,b");

        let mut game = dummy_game();
        game.working_dir = game_dir.to_string_lossy().to_string();
        game.custom_env_json = "{\"WINEDLLOVERRIDES\":\"winhttp=n,b;version=d\"}".to_string();

        let runner = dummy_runner();
        let caps = amd_caps();
        let umu = PathBuf::from("/usr/bin/umu-run");
        let plan = build_launch_command(&game, &runner, &umu, &caps);

        assert_eq!(
            plan.env.get("STEAM_COMPAT_INSTALL_PATH").unwrap(),
            &game.working_dir
        );
        assert_eq!(
            plan.env.get("WINEDLLOVERRIDES").unwrap(),
            "winhttp=n,b;version=d;dinput8=n,b"
        );
    }

    #[test]
    fn test_apply_recommended_boost_strips_nvidia_wayland_and_optimizes() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_dir(tmp.path());
        paths.ensure_dirs().unwrap();
        let db = Database::open_in_memory().unwrap();

        let mut game = dummy_game();
        game.use_gamemode = false;
        game.use_nvapi = false;
        game.boost_profile = "stock".to_string();
        game.low_vram_mode = false;
        game.cpu_limit = 0;
        game.custom_env_json =
            "{\"PROTON_ENABLE_WAYLAND\":\"1\",\"MY_CUSTOM\":\"keep\"}".to_string();
        db.insert_game(&game).unwrap();

        let caps = nvidia_4gb_32t_caps();
        let boosted = apply_recommended_boost_with_caps(&db, &paths, &game.id, &caps).unwrap();

        assert_eq!(boosted.boost_profile, "ultra");
        assert!(boosted.use_gamemode);
        assert!(boosted.use_nvapi);
        assert!(boosted.use_esync);
        assert!(boosted.use_fsync);
        assert!(!boosted.low_vram_mode);
        assert_eq!(boosted.cpu_limit, 16);
        assert!(!boosted.custom_env_json.contains("PROTON_ENABLE_WAYLAND"));
        assert!(boosted.custom_env_json.contains("MY_CUSTOM"));
    }

    #[test]
    fn test_clear_game_shader_cache() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_dir(tmp.path());
        paths.ensure_dirs().unwrap();
        let db = Database::open_in_memory().unwrap();

        let mut game = dummy_game();
        let pfx = paths.prefixes_dir.join(&game.id);
        fs::create_dir_all(pfx.join("shader_cache/nvidia")).unwrap();
        fs::write(pfx.join("shader_cache/test.cache"), vec![0u8; 4096]).unwrap();
        fs::create_dir_all(pfx.join("shadercache")).unwrap();
        fs::write(pfx.join("shadercache/old.cache"), vec![0u8; 1024]).unwrap();
        game.prefix_path = pfx.to_string_lossy().to_string();
        db.insert_game(&game).unwrap();

        let freed = clear_game_shader_cache(&db, &paths, &game.id).unwrap();
        assert_eq!(freed, 5120);
        assert!(pfx.join("shadercache").is_dir());
        assert!(!pfx.join("shader_cache").exists());
    }

    #[test]
    fn test_ensure_shader_cache_dirs_migrates_legacy_without_overwriting() {
        let tmp = tempfile::tempdir().unwrap();
        let pfx = tmp.path().join("pfx1");
        fs::create_dir_all(pfx.join("shader_cache/nvidia/GLCache")).unwrap();
        fs::create_dir_all(pfx.join("shader_cache/mesa")).unwrap();
        fs::write(
            pfx.join("shader_cache/nvidia/GLCache/legacy_only.bin"),
            b"legacy-nv",
        )
        .unwrap();
        fs::write(
            pfx.join("shader_cache/nvidia/GLCache/steamapp_shader_cache1.bin"),
            b"older-nv-do-not-overwrite",
        )
        .unwrap();
        fs::write(pfx.join("shader_cache/mesa/cache.db"), b"legacy-mesa").unwrap();
        fs::write(
            pfx.join("shader_cache/vkd3d-proton.FC27.exe.cache.write"),
            b"vkd3d-data",
        )
        .unwrap();
        fs::write(pfx.join("shader_cache/game.dxvk-cache"), b"dxvk-data").unwrap();

        // Pre-existing 255 MB NVIDIA cache in shadercache/nvidiav1 must be preserved intact
        fs::create_dir_all(pfx.join("shadercache/nvidiav1/GLCache")).unwrap();
        fs::write(
            pfx.join("shadercache/nvidiav1/GLCache/steamapp_shader_cache1.bin"),
            b"existing-nv-cache",
        )
        .unwrap();

        let caps = nvidia_4gb_32t_caps();
        ensure_shader_cache_dirs(&pfx.to_string_lossy(), &caps);

        assert_eq!(
            fs::read(pfx.join("shadercache/VKD3D_shader_cache/vkd3d-proton.FC27.exe.cache.write"))
                .unwrap(),
            b"vkd3d-data"
        );
        assert_eq!(
            fs::read(pfx.join("shadercache/DXVK_state_cache/game.dxvk-cache")).unwrap(),
            b"dxvk-data"
        );
        assert_eq!(
            fs::read(pfx.join("shadercache/nvidiav1/GLCache/steamapp_shader_cache1.bin")).unwrap(),
            b"existing-nv-cache"
        );
        assert_eq!(
            fs::read(pfx.join("shadercache/nvidiav1/GLCache/legacy_only.bin")).unwrap(),
            b"legacy-nv"
        );
        assert_eq!(
            fs::read(pfx.join("shadercache/mesa/cache.db")).unwrap(),
            b"legacy-mesa"
        );
        // Legacy mesa was emptied and removed; legacy conflicting file wasn't overwritten
        assert!(!pfx.join("shader_cache/mesa").exists());
        assert!(pfx
            .join("shader_cache/nvidia/GLCache/steamapp_shader_cache1.bin")
            .exists());

        // When no conflicting legacy files exist, legacy shader_cache directory is fully removed
        let pfx2 = tmp.path().join("pfx2");
        fs::create_dir_all(pfx2.join("shader_cache/nvidia")).unwrap();
        fs::write(pfx2.join("shader_cache/nvidia/a.bin"), b"nv-a").unwrap();
        fs::write(pfx2.join("shader_cache/g.dxvk-cache"), b"dxvk-a").unwrap();
        ensure_shader_cache_dirs(&pfx2.to_string_lossy(), &caps);
        assert_eq!(fs::read(pfx2.join("shadercache/nvidiav1/a.bin")).unwrap(), b"nv-a");
        assert_eq!(
            fs::read(pfx2.join("shadercache/DXVK_state_cache/g.dxvk-cache")).unwrap(),
            b"dxvk-a"
        );
        assert!(!pfx2.join("shader_cache").exists());
    }

    #[test]
    fn test_ntsync_disable_and_interleaved_smt_topology_and_vkd3d_override() {
        let mut game = dummy_game();
        game.use_esync = false;
        game.use_fsync = false;
        game.boost_profile = "ultra".to_string();
        game.dxvk_async = false;
        game.cpu_limit = 8;
        game.custom_env_json =
            "{\"VKD3D_CONFIG\":\"upload_hvv\",\"DXVK_CONFIG\":\"dxvk.numCompilerThreads=6\"}"
                .to_string();

        let runner = dummy_runner();
        let caps = amd_caps(); // interleaved SMT order: physical cores 0,2,4,6,8,10,12,14 first
        let umu = PathBuf::from("/usr/bin/umu-run");
        let plan = build_launch_command(&game, &runner, &umu, &caps);

        // Both esync and fsync disabled -> PROTON_NO_NTSYNC=1 must be set
        assert_eq!(plan.env.get("PROTON_NO_NTSYNC").unwrap(), "1");
        assert!(!plan.env.contains_key("PROTON_USE_NTSYNC"));
        // Physical cores selected first on interleaved SMT layout
        assert_eq!(
            plan.env.get("WINE_CPU_TOPOLOGY").unwrap(),
            "8:0,2,4,6,8,10,12,14"
        );
        // Custom dxvk.numCompilerThreads=6 -> PROTON_DXVK_LOWLATENCY must be skipped so proton doesn't overwrite it
        assert!(!plan.env.contains_key("PROTON_DXVK_LOWLATENCY"));
        assert!(plan
            .env
            .get("DXVK_CONFIG")
            .unwrap()
            .contains("dxvk.numCompilerThreads=6"));

        // Verify upload_hvv overrides no_upload_hvv on NVIDIA while preserving nodxr
        let mut nv_game = game.clone();
        nv_game.low_vram_mode = true;
        let nv_plan = build_launch_command(&nv_game, &runner, &umu, &nvidia_4gb_32t_caps());
        assert_eq!(nv_plan.env.get("VKD3D_CONFIG").unwrap(), "nodxr,upload_hvv");
    }

    #[test]
    fn test_preview_launch_plan_supports_unsaved_draft() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_dir(tmp.path());
        paths.ensure_dirs().unwrap();
        let db = Database::open_in_memory().unwrap();
        db.upsert_runner(&dummy_runner()).unwrap();

        let mut game = dummy_game();
        game.boost_profile = "stock".to_string();
        game.low_vram_mode = false;
        game.fps_limit = 0;
        db.insert_game(&game).unwrap();

        let draft = GameSettingsUpdate {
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
            use_nvapi: true,
            boost_profile: "ultra".to_string(),
            fps_limit: 90,
            cpu_limit: 16,
            low_vram_mode: true,
            custom_env_json: "{\"PROTON_USE_WINED3D\":\"1\"}".to_string(),
            dll_overrides_json: "{}".to_string(),
            auto_install_deps: true,
        };

        let preview = preview_game_launch(&db, &paths, &game.id, Some(&draft)).unwrap();
        assert_eq!(preview.plan.env.get("DXVK_FRAME_RATE").unwrap(), "90");
        assert_eq!(preview.plan.env.get("VKD3D_FRAME_RATE").unwrap(), "90");
        assert!(preview
            .warnings
            .iter()
            .any(|w| w.contains("PROTON_USE_WINED3D")));
        // Confirm DB itself was NOT mutated by preview
        let reloaded = db.get_game(&game.id).unwrap().unwrap();
        assert_eq!(reloaded.boost_profile, "stock");
        assert_eq!(reloaded.fps_limit, 0);
    }

    #[test]
    fn test_merge_helpers_and_boundaries() {
        assert_eq!(
            merge_dxvk_config(
                "dxvk.numCompilerThreads=16;dxgi.maxDeviceMemory=3456",
                "dxgi.maxDeviceMemory=3072;dxgi.syncInterval=0;;invalid"
            ),
            "dxvk.numCompilerThreads=16;dxgi.maxDeviceMemory=3072;dxgi.syncInterval=0"
        );
        assert_eq!(
            merge_comma_flags("no_upload_hvv, dxr", "NO_UPLOAD_HVV, force_static_cbv"),
            "no_upload_hvv,dxr,force_static_cbv"
        );
        assert_eq!(format_cpu_topology(0, 8), "1:0");
        assert_eq!(format_cpu_topology(64, 4), "4:0,1,2,3");
        assert_eq!(compute_low_vram_cap_mb(None), 3072);
        assert_eq!(compute_low_vram_cap_mb(Some(0)), 3072);
        assert_eq!(compute_low_vram_cap_mb(Some(2048)), 1536);
        assert_eq!(compute_low_vram_cap_mb(Some(4096)), 3072);
        assert_eq!(compute_low_vram_cap_mb(Some(8192)), 3584);
    }

    #[test]
    fn test_ultra_respects_dxvk_async_and_custom_dxvk_override() {
        let mut game = dummy_game();
        game.boost_profile = "ultra".to_string();
        game.dxvk_async = true;
        game.low_vram_mode = true;
        game.custom_env_json = "{\"DXVK_CONFIG\":\"dxgi.maxDeviceMemory=3200\"}".to_string();

        let runner = dummy_runner();
        let caps = nvidia_4gb_32t_caps();
        let umu = PathBuf::from("/usr/bin/umu-run");
        let plan = build_launch_command(&game, &runner, &umu, &caps);

        assert_eq!(plan.env.get("DXVK_ASYNC").unwrap(), "1");
        assert!(!plan.env.contains_key("PROTON_DXVK_LOWLATENCY"));
        assert_eq!(plan.env.get("PROTON_VKD3D_LOWLATENCY").unwrap(), "1");
        let dxvk_cfg = plan.env.get("DXVK_CONFIG").unwrap();
        assert!(dxvk_cfg.contains("dxgi.maxDeviceMemory=3200"));
        assert!(!dxvk_cfg.contains("3072"));
    }

    #[test]
    fn test_balanced_fps_limit_sets_swapchain_latency_frames_and_allows_override() {
        let mut game = dummy_game();
        game.boost_profile = "balanced".to_string();
        game.fps_limit = 100;
        game.custom_env_json = "{}".to_string();

        let runner = dummy_runner();
        let caps = nvidia_4gb_32t_caps();
        let umu = PathBuf::from("/usr/bin/umu-run");
        let plan = build_launch_command(&game, &runner, &umu, &caps);
        assert_eq!(plan.env.get("DXVK_FRAME_RATE").unwrap(), "100");
        assert_eq!(plan.env.get("VKD3D_FRAME_RATE").unwrap(), "100");
        assert_eq!(
            plan.env.get("VKD3D_SWAPCHAIN_LATENCY_FRAMES").unwrap(),
            "2"
        );

        // User override in custom_env_json wins
        game.custom_env_json = "{\"VKD3D_SWAPCHAIN_LATENCY_FRAMES\":\"3\"}".to_string();
        let override_plan = build_launch_command(&game, &runner, &umu, &caps);
        assert_eq!(
            override_plan
                .env
                .get("VKD3D_SWAPCHAIN_LATENCY_FRAMES")
                .unwrap(),
            "3"
        );
    }

    #[test]
    fn test_compute_recommended_boost_legacy_32bit_dx9() {
        let mut game = dummy_game();
        game.boost_profile = "ultra".to_string();
        game.fps_limit = 0;
        game.cpu_limit = 16;
        game.use_nvapi = true;
        game.use_fsr = true;
        game.use_gamemode = true;
        game.low_vram_mode = true;

        let caps = nvidia_4gb_32t_caps();
        let legacy = crate::scanner::pe_scanner::classify_pe_profile(
            "x86",
            &["d3d9.dll".to_string(), "d3dx9_41.dll".to_string()],
        );
        let update = compute_recommended_boost_update(&game, &caps, &legacy);

        assert_eq!(update.boost_profile, "balanced");
        assert_eq!(update.fps_limit, 60);
        assert_eq!(update.cpu_limit, 8);
        assert!(!update.use_nvapi);
        assert!(!update.use_fsr);
        assert!(!update.use_gamemode);
        assert!(!update.dxvk_async);
        assert!(!update.low_vram_mode);
        assert!(update.use_esync);
        assert!(update.use_fsync);
    }

    #[test]
    fn test_compute_recommended_boost_modern_64bit_dx11() {
        let mut game = dummy_game();
        game.boost_profile = "stock".to_string();
        game.fps_limit = 0;
        game.cpu_limit = 0;
        game.use_nvapi = false;
        game.use_gamemode = false;
        game.low_vram_mode = true;

        let caps = nvidia_4gb_32t_caps();
        let modern = crate::scanner::pe_scanner::classify_pe_profile(
            "x64",
            &["d3d11.dll".to_string(), "dxgi.dll".to_string()],
        );
        let update = compute_recommended_boost_update(&game, &caps, &modern);

        assert_eq!(update.boost_profile, "ultra");
        assert_eq!(update.fps_limit, 0);
        assert_eq!(update.cpu_limit, 16);
        assert!(update.use_nvapi);
        assert!(update.use_gamemode);
        assert!(!update.low_vram_mode);
        assert!(update.use_esync);
        assert!(update.use_fsync);
    }
}

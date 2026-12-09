import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "../utils/runtime";

async function loadPreviewApi() {
  if (!import.meta.env.DEV) {
    throw new Error("Tauri runtime tidak tersedia pada build produksi.");
  }
  const mod = await import("../utils/previewMock");
  return mod.previewApi;
}

export interface DetectedDll {
  stem: string;
  file_name: string;
  category: "proxy" | "local" | string;
  default_enabled: boolean;
  enabled: boolean;
  reason: string;
}

export interface DllOverridesConfig {
  disabled: string[];
  enabled: string[];
}

export interface RuntimeRequirement {
  verb: string;
  label: string;
  triggered_by: string[];
  installed: boolean;
}

export interface PreLaunchScanReport {
  exe_path: string;
  arch: string;
  graphics_api?: string;
  compat_tier?: string;
  compat_summary?: string;
  detected_dlls: DetectedDll[];
  effective_winedlloverrides: string | null;
  required_runtimes: RuntimeRequirement[];
  missing_verbs: string[];
  installer_tool: string | null;
}

export interface PreLaunchStatusEvent {
  game_id: string;
  stage: string;
  message: string;
  is_warning: boolean;
}

export function parseDllOverridesConfig(raw: string | null | undefined): DllOverridesConfig {
  if (!raw || !raw.trim()) return { disabled: [], enabled: [] };
  try {
    const parsed = JSON.parse(raw) as Partial<DllOverridesConfig>;
    return {
      disabled: Array.isArray(parsed.disabled) ? parsed.disabled : [],
      enabled: Array.isArray(parsed.enabled) ? parsed.enabled : [],
    };
  } catch {
    return { disabled: [], enabled: [] };
  }
}

export function toggleDllOverrideJson(raw: string | null | undefined, dll: DetectedDll): string {
  const cfg = parseDllOverridesConfig(raw);
  const stem = dll.stem.toLowerCase();
  const nextDisabled = cfg.disabled.filter((s) => s.toLowerCase() !== stem);
  const nextEnabled = cfg.enabled.filter((s) => s.toLowerCase() !== stem);

  const currentlyEnabled = isDllOverrideEnabled(cfg, dll);
  const targetEnabled = !currentlyEnabled;
  if (dll.default_enabled) {
    if (!targetEnabled) nextDisabled.push(stem);
  } else if (targetEnabled) {
    nextEnabled.push(stem);
  }
  return JSON.stringify({ disabled: nextDisabled, enabled: nextEnabled });
}

export function isDllOverrideEnabled(cfg: DllOverridesConfig, dll: DetectedDll): boolean {
  const stem = dll.stem.toLowerCase();
  if (dll.default_enabled) {
    return !cfg.disabled.some((s) => s.toLowerCase() === stem);
  }
  return cfg.enabled.some((s) => s.toLowerCase() === stem);
}

export interface Game {
  id: string;
  name: string;
  install_type: "installer" | "portable" | string;
  exe_path: string;
  working_dir: string;
  prefix_path: string;
  runner_id: string;
  cover_path: string | null;
  icon_path: string | null;
  launch_args: string;
  use_gamemode: boolean;
  use_mangohud: boolean;
  use_fsr: boolean;
  dxvk_async: boolean;
  use_esync: boolean;
  use_fsync: boolean;
  use_nvapi: boolean;
  boost_profile: "stock" | "balanced" | "ultra" | string;
  fps_limit: number;
  cpu_limit: number;
  low_vram_mode: boolean;
  custom_env_json: string;
  dll_overrides_json: string;
  auto_install_deps: boolean;
  desktop_entry_path: string | null;
  created_at: number;
  last_played_at: number | null;
}

export interface GameSettingsUpdate {
  id: string;
  name: string;
  exe_path: string;
  working_dir: string;
  runner_id: string;
  launch_args: string;
  use_gamemode: boolean;
  use_mangohud: boolean;
  use_fsr: boolean;
  dxvk_async: boolean;
  use_esync: boolean;
  use_fsync: boolean;
  use_nvapi: boolean;
  boost_profile: "stock" | "balanced" | "ultra" | string;
  fps_limit: number;
  cpu_limit: number;
  low_vram_mode: boolean;
  custom_env_json: string;
  dll_overrides_json: string;
  auto_install_deps: boolean;
}

export interface Runner {
  id: string;
  name: string;
  kind: "ge-proton" | "umu" | string;
  install_path: string;
  is_default: boolean;
  is_managed?: boolean;
}

export interface RemoteRelease {
  tag_name: string;
  name: string;
  kind: "ge-proton" | "umu" | string;
  download_url: string;
  asset_name: string;
  size_bytes: number;
  published_at: string;
}

export interface RunnerBootstrapStatus {
  has_umu: boolean;
  umu_path: string | null;
  has_proton: boolean;
  default_proton: Runner | null;
  needs_bootstrap: boolean;
}

export interface SystemCapabilities {
  has_gamemode: boolean;
  has_mangohud: boolean;
  has_gamescope: boolean;
  has_vulkaninfo: boolean;
  has_winetricks: boolean;
  has_umu_system: boolean;
  has_iso_tools: boolean;
  has_ntsync: boolean;
  gpu_vendor: "nvidia" | "amd" | "intel" | "unknown" | string;
  gpu_name: string | null;
  gpu_vram_mb: number | null;
  cpu_threads: number;
  cpu_core_order?: number[];
  is_low_vram: boolean;
}

export interface LaunchPlan {
  program: string;
  args: string[];
  env: Record<string, string>;
  working_dir: string;
}

export interface LaunchPlanPreview {
  plan: LaunchPlan;
  detected_proxy_dlls: string[];
  scan_report: PreLaunchScanReport;
  shader_cache_bytes: number;
  warnings: string[];
}

export interface AppSettings {
  steamgriddb_api_key: string;
  auto_bootstrap_runners: boolean;
  auto_desktop_shortcut: boolean;
  default_gamemode: boolean;
  default_mangohud: boolean;
  default_fsr: boolean;
}

export interface ExeCandidate {
  path: string;
  file_name: string;
  relative_path: string;
  size_bytes: number;
  score: number;
  reason: string;
}

export interface InstallerInspection {
  game_id: string;
  prefix_path: string;
  runner_id: string;
  suggested_name: string;
  candidates: ExeCandidate[];
  arch: string;
  graphics_api?: string;
  compat_tier?: string;
  compat_summary?: string;
  recommended_verbs: string[];
  imported_dlls: string[];
  detected_dlls?: DetectedDll[];
  runtime_requirements?: RuntimeRequirement[];
  icon_path: string | null;
  installer_exit_code: number | null;
}

export interface FinalizeInstallRequest {
  game_id: string;
  name: string;
  exe_path: string;
  prefix_path: string;
  runner_id: string;
  install_type: "installer" | "portable";
  winetricks_verbs: string[];
  dll_overrides_json?: string;
  icon_path: string | null;
  create_desktop_shortcut: boolean;
}

export interface DownloadProgressEvent {
  runner_name: string;
  kind: string;
  downloaded: number;
  total: number | null;
  percent: number;
  stage: "downloading" | "extracting" | "completed" | "error" | string;
  message: string;
}

export interface InstallLogEvent {
  job_id: string;
  stage: string;
  line: string;
}

export interface GameStatusEvent {
  game_id: string;
  running: boolean;
  exit_code: number | null;
  error: string | null;
}

export function toAssetUrl(path: string | null | undefined): string | null {
  if (!path) return null;
  if (path.startsWith("data:") || path.startsWith("http")) {
    return path;
  }
  if (!isTauriRuntime()) {
    return null;
  }
  try {
    return convertFileSrc(path);
  } catch {
    return null;
  }
}

export function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  let idx = 0;
  let val = bytes;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx++;
  }
  return `${val.toFixed(idx === 0 ? 0 : 1)} ${units[idx]}`;
}

export const api = {
  listGames: () =>
    isTauriRuntime()
      ? invoke<Game[]>("list_games")
      : loadPreviewApi().then((p) => p.listGames()),
  getGame: (id: string) =>
    isTauriRuntime()
      ? invoke<Game | null>("get_game", { id })
      : loadPreviewApi().then((p) => p.getGame(id)),
  updateGameSettings: (update: GameSettingsUpdate) =>
    isTauriRuntime()
      ? invoke<Game>("update_game_settings", { update })
      : loadPreviewApi().then((p) => p.updateGameSettings(update)),
  deleteGame: (id: string, deletePrefix: boolean) =>
    isTauriRuntime()
      ? invoke<void>("delete_game", { id, deletePrefix })
      : loadPreviewApi().then((p) => p.deleteGame(id)),
  launchGame: (gameId: string) =>
    isTauriRuntime()
      ? invoke<void>("launch_game", { gameId })
      : loadPreviewApi().then((p) => p.launchGame(gameId)),
  stopGame: (gameId: string) =>
    isTauriRuntime()
      ? invoke<void>("stop_game", { gameId })
      : loadPreviewApi().then((p) => p.stopGame(gameId)),
  getRunningGames: () =>
    isTauriRuntime()
      ? invoke<string[]>("get_running_games")
      : loadPreviewApi().then((p) => p.getRunningGames()),
  startExeInstaller: (
    installerPath: string,
    customName: string | null,
    runnerId: string | null
  ) =>
    isTauriRuntime()
      ? invoke<InstallerInspection>("start_exe_installer", {
          installerPath,
          customName,
          runnerId,
        })
      : loadPreviewApi().then((p) =>
          p.startExeInstaller(installerPath, customName, runnerId)
        ),
  inspectPortableExe: (
    exePath: string,
    customName: string | null,
    runnerId: string | null
  ) =>
    isTauriRuntime()
      ? invoke<InstallerInspection>("inspect_portable_exe", {
          exePath,
          customName,
          runnerId,
        })
      : loadPreviewApi().then((p) =>
          p.inspectPortableExe(exePath, customName, runnerId)
        ),
  finalizeGameInstall: (request: FinalizeInstallRequest) =>
    isTauriRuntime()
      ? invoke<Game>("finalize_game_install", { request })
      : loadPreviewApi().then((p) => p.finalizeGameInstall(request)),
  runGameWinetricks: (gameId: string, verbs: string[]) =>
    isTauriRuntime()
      ? invoke<void>("run_game_winetricks", { gameId, verbs })
      : loadPreviewApi().then((p) => p.runGameWinetricks()),
  refreshGameMetadata: (gameId: string) =>
    isTauriRuntime()
      ? invoke<Game>("refresh_game_metadata", { gameId })
      : loadPreviewApi().then((p) => p.refreshGameMetadata(gameId)),
  toggleDesktopShortcut: (gameId: string, enable: boolean) =>
    isTauriRuntime()
      ? invoke<Game>("toggle_desktop_shortcut", { gameId, enable })
      : loadPreviewApi().then((p) => p.toggleDesktopShortcut(gameId, enable)),
  getSystemCapabilities: () =>
    isTauriRuntime()
      ? invoke<SystemCapabilities>("get_system_capabilities")
      : loadPreviewApi().then((p) => p.getSystemCapabilities()),
  getBootstrapStatus: () =>
    isTauriRuntime()
      ? invoke<RunnerBootstrapStatus>("get_bootstrap_status")
      : loadPreviewApi().then((p) => p.getBootstrapStatus()),
  bootstrapRunners: () =>
    isTauriRuntime()
      ? invoke<RunnerBootstrapStatus>("bootstrap_runners")
      : loadPreviewApi().then((p) => p.bootstrapRunners()),
  listInstalledRunners: () =>
    isTauriRuntime()
      ? invoke<Runner[]>("list_installed_runners")
      : loadPreviewApi().then((p) => p.listInstalledRunners()),
  fetchRemoteReleases: (kind: "ge-proton" | "umu") =>
    isTauriRuntime()
      ? invoke<RemoteRelease[]>("fetch_remote_releases", { kind })
      : loadPreviewApi().then((p) => p.fetchRemoteReleases(kind)),
  installRemoteRelease: (release: RemoteRelease) =>
    isTauriRuntime()
      ? invoke<Runner>("install_remote_release", { release })
      : loadPreviewApi().then((p) => p.installRemoteRelease(release)),
  setDefaultRunner: (runnerId: string) =>
    isTauriRuntime()
      ? invoke<void>("set_default_runner", { runnerId })
      : loadPreviewApi().then((p) => p.setDefaultRunner(runnerId)),
  deleteRunner: (runnerId: string) =>
    isTauriRuntime()
      ? invoke<void>("delete_runner", { runnerId })
      : loadPreviewApi().then((p) => p.deleteRunner(runnerId)),
  getAppSettings: () =>
    isTauriRuntime()
      ? invoke<AppSettings>("get_app_settings")
      : loadPreviewApi().then((p) => p.getAppSettings()),
  saveAppSettings: (settings: AppSettings) =>
    isTauriRuntime()
      ? invoke<AppSettings>("save_app_settings", { settings })
      : loadPreviewApi().then((p) => p.saveAppSettings(settings)),
  readGameLog: (gameId: string) =>
    isTauriRuntime()
      ? invoke<string>("read_game_log", { gameId })
      : loadPreviewApi().then((p) => p.readGameLog(gameId)),
  openPrefixFolder: (gameId: string) =>
    isTauriRuntime()
      ? invoke<void>("open_prefix_folder", { gameId })
      : loadPreviewApi().then((p) => p.openPrefixFolder()),
  cancelInstallCleanup: (gameId: string) =>
    isTauriRuntime()
      ? invoke<void>("cancel_install_cleanup", { gameId })
      : loadPreviewApi().then((p) => p.cancelInstallCleanup(gameId)),
  setCustomGameCover: (gameId: string, sourceImagePath: string) =>
    isTauriRuntime()
      ? invoke<Game>("set_custom_game_cover", { gameId, sourceImagePath })
      : loadPreviewApi().then((p) =>
          p.setCustomGameCover(gameId, sourceImagePath)
        ),
  runPrefixTool: (gameId: string, tool: "winecfg" | "kill-wineserver") =>
    isTauriRuntime()
      ? invoke<void>("run_prefix_tool", { gameId, tool })
      : loadPreviewApi().then((p) => p.runPrefixTool(gameId, tool)),
  previewLaunchPlan: (gameId: string, draft?: GameSettingsUpdate) =>
    isTauriRuntime()
      ? invoke<LaunchPlanPreview>("preview_launch_plan", {
          gameId,
          draft: draft ?? null,
        })
      : loadPreviewApi().then((p) => p.previewLaunchPlan(gameId, draft)),
  scanGameDependencies: (gameId: string) =>
    isTauriRuntime()
      ? invoke<PreLaunchScanReport>("scan_game_dependencies", { gameId })
      : loadPreviewApi().then((p) => p.scanGameDependencies(gameId)),
  applyRecommendedBoost: (gameId: string) =>
    isTauriRuntime()
      ? invoke<Game>("apply_recommended_boost", { gameId })
      : loadPreviewApi().then((p) => p.applyRecommendedBoost(gameId)),
  clearShaderCache: (gameId: string) =>
    isTauriRuntime()
      ? invoke<number>("clear_shader_cache", { gameId })
      : loadPreviewApi().then((p) => p.clearShaderCache(gameId)),
};

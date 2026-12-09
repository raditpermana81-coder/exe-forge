import type {
  AppSettings,
  DownloadProgressEvent,
  FinalizeInstallRequest,
  Game,
  GameSettingsUpdate,
  InstallerInspection,
  InstallLogEvent,
  LaunchPlanPreview,
  PreLaunchScanReport,
  RemoteRelease,
  Runner,
  RunnerBootstrapStatus,
  SystemCapabilities,
} from "../types/game";

export function isTauriRuntime(): boolean {
  return (
    typeof window !== "undefined" &&
    "__TAURI_INTERNALS__" in window &&
    Boolean((window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__)
  );
}

function makePosterDataUrl(
  title: string,
  subtitle: string,
  bgHex: string,
  accentHex: string
): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="600" height="340" viewBox="0 0 600 340">
    <rect width="600" height="340" fill="${bgHex}"/>
    <rect x="0" y="0" width="600" height="3" fill="${accentHex}"/>
    <text x="300" y="168" text-anchor="middle" fill="#f4f4f5" font-family="Inter, sans-serif" font-size="32" font-weight="700" letter-spacing="-0.5">${title}</text>
    <text x="300" y="200" text-anchor="middle" fill="#a1a1aa" font-family="Inter, sans-serif" font-size="14" font-weight="500">${subtitle}</text>
  </svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

export type PreviewListeners = {
  onDownloadProgress?: (ev: DownloadProgressEvent) => void;
  onInstallLog?: (ev: InstallLogEvent) => void;
};

const listeners: PreviewListeners = {};

export function registerPreviewListeners(next: PreviewListeners) {
  listeners.onDownloadProgress = next.onDownloadProgress;
  listeners.onInstallLog = next.onInstallLog;
}

const nowSec = Math.floor(Date.now() / 1000);

let mockGames: Game[] = [
  {
    id: "demo-hollow-knight",
    name: "Hollow Knight",
    install_type: "installer",
    exe_path:
      "/home/user/.local/share/exeforge/prefixes/demo-hollow-knight/drive_c/Games/Hollow Knight/hollow_knight.exe",
    working_dir:
      "/home/user/.local/share/exeforge/prefixes/demo-hollow-knight/drive_c/Games/Hollow Knight",
    prefix_path:
      "/home/user/.local/share/exeforge/prefixes/demo-hollow-knight",
    runner_id: "GE-Proton9-25",
    cover_path: makePosterDataUrl(
      "Hollow Knight",
      "Team Cherry · GE-Proton9-25",
      "#18181b",
      "#3b82f6"
    ),
    icon_path: null,
    launch_args: "",
    use_gamemode: true,
    use_mangohud: true,
    use_fsr: true,
    dxvk_async: false,
    use_esync: true,
    use_fsync: true,
    use_nvapi: false,
    boost_profile: "balanced",
    fps_limit: 0,
    cpu_limit: 0,
    low_vram_mode: false,
    custom_env_json: "{}",
    dll_overrides_json: "{}",
    auto_install_deps: true,
    desktop_entry_path:
      "/home/user/.local/share/applications/exeforge-demo-hollow-knight.desktop",
    created_at: nowSec - 86400,
    last_played_at: nowSec - 3600,
  },
  {
    id: "demo-celeste",
    name: "Celeste",
    install_type: "portable",
    exe_path: "/home/user/Games/Celeste/Celeste.exe",
    working_dir: "/home/user/Games/Celeste",
    prefix_path: "/home/user/.local/share/exeforge/prefixes/demo-celeste",
    runner_id: "GE-Proton9-25",
    cover_path: makePosterDataUrl(
      "Celeste",
      "Maddy Makes Games · Portable",
      "#1b1b1e",
      "#52525b"
    ),
    icon_path: null,
    launch_args: "--windowed",
    use_gamemode: true,
    use_mangohud: false,
    use_fsr: true,
    dxvk_async: true,
    use_esync: true,
    use_fsync: true,
    use_nvapi: false,
    boost_profile: "ultra",
    fps_limit: 60,
    cpu_limit: 0,
    low_vram_mode: true,
    custom_env_json: "{}",
    dll_overrides_json: "{}",
    auto_install_deps: true,
    desktop_entry_path: null,
    created_at: nowSec - 172800,
    last_played_at: null,
  },
];

let mockRunners: Runner[] = [
  {
    id: "GE-Proton9-25",
    name: "GE-Proton9-25",
    kind: "ge-proton",
    install_path: "/home/user/.local/share/exeforge/runners/GE-Proton9-25",
    is_default: true,
    is_managed: true,
  },
  {
    id: "umu-1.4.4",
    name: "1.4.4",
    kind: "umu",
    install_path: "/home/user/.local/share/exeforge/runners/umu-launcher/umu-run",
    is_default: true,
    is_managed: true,
  },
];

let mockSettings: AppSettings = {
  steamgriddb_api_key: "",
  auto_bootstrap_runners: true,
  auto_desktop_shortcut: true,
  default_gamemode: true,
  default_mangohud: false,
  default_fsr: true,
};

const mockRunning = new Set<string>();

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

export const previewApi = {
  listGames: async (): Promise<Game[]> => [...mockGames],
  getGame: async (id: string): Promise<Game | null> =>
    mockGames.find((g) => g.id === id) ?? null,
  updateGameSettings: async (update: GameSettingsUpdate): Promise<Game> => {
    mockGames = mockGames.map((g) =>
      g.id === update.id ? { ...g, ...update } : g
    );
    const found = mockGames.find((g) => g.id === update.id);
    if (!found) throw new Error("Game tidak ditemukan");
    return found;
  },
  deleteGame: async (id: string): Promise<void> => {
    mockRunning.delete(id);
    mockGames = mockGames.filter((g) => g.id !== id);
  },
  launchGame: async (gameId: string): Promise<void> => {
    mockRunning.add(gameId);
  },
  stopGame: async (gameId: string): Promise<void> => {
    mockRunning.delete(gameId);
  },
  getRunningGames: async (): Promise<string[]> => Array.from(mockRunning),
  startExeInstaller: async (
    installerPath: string,
    customName: string | null,
    runnerId: string | null
  ): Promise<InstallerInspection> => {
    const jobId = `sim-${Date.now()}`;
    const isIso = installerPath.toLowerCase().endsWith(".iso");
    const cleanName =
      customName?.trim() ||
      installerPath
        .split(/[/\\]/)
        .pop()
        ?.replace(/\.(exe|msi|iso)$/i, "")
        .replace(/[_.-]+/g, " ")
        .replace(/\b(setup|install|installer|x64|win64|gog|iso|dvd|disc)\b/gi, "")
        .trim() ||
      "Sample Windows Game";

    if (isIso) {
      listeners.onInstallLog?.({
        job_id: jobId,
        stage: "mounting-iso",
        line: `[SIMULASI] Membuka file ISO ${installerPath} via udisksctl/7z...`,
      });
      await sleep(400);
      listeners.onInstallLog?.({
        job_id: jobId,
        stage: "mounting-iso",
        line: "[SIMULASI] Membaca autorun.inf → menemukan Setup.exe di dalam ISO!",
      });
      await sleep(300);
    }

    listeners.onInstallLog?.({
      job_id: jobId,
      stage: "preparing-prefix",
      line: `[SIMULASI] Prefix terisolasi dibuat: ~/.local/share/exeforge/prefixes/${jobId}`,
    });
    await sleep(350);
    listeners.onInstallLog?.({
      job_id: jobId,
      stage: "running-installer",
      line: `[SIMULASI] Menjalankan ${isIso ? "Setup.exe (dari ISO)" : installerPath} via umu-run (GE-Proton9-25)...`,
    });
    await sleep(500);
    listeners.onInstallLog?.({
      job_id: jobId,
      stage: "running-installer",
      line: "[SIMULASI] Installer selesai (exit code 0).",
    });
    listeners.onInstallLog?.({
      job_id: jobId,
      stage: "detecting-exe",
      line: "[SIMULASI] Snapshot diff mendeteksi 2 file .exe baru di drive_c/",
    });
    await sleep(300);

    const slug = cleanName.toLowerCase().replace(/\s+/g, "_");
    return {
      game_id: jobId,
      prefix_path: `/home/user/.local/share/exeforge/prefixes/${jobId}`,
      runner_id: runnerId || "GE-Proton9-25",
      suggested_name: cleanName,
      candidates: [
        {
          path: `/home/user/.local/share/exeforge/prefixes/${jobId}/drive_c/Games/${cleanName}/${slug}.exe`,
          file_name: `${slug}.exe`,
          relative_path: `Games/${cleanName}/${slug}.exe`,
          size_bytes: 28_400_000,
          score: 135,
          reason: "folder game standar, binary besar, cocok nama game",
        },
        {
          path: `/home/user/.local/share/exeforge/prefixes/${jobId}/drive_c/Games/${cleanName}/Launcher.exe`,
          file_name: "Launcher.exe",
          relative_path: `Games/${cleanName}/Launcher.exe`,
          size_bytes: 1_900_000,
          score: 55,
          reason: "folder game standar",
        },
      ],
      arch: "x64",
      graphics_api: "dx11",
      compat_tier: "modern",
      compat_summary: "Modern 64-bit · DirectX 11",
      recommended_verbs: ["vcrun2022", "d3dcompiler_47"],
      imported_dlls: [
        "KERNEL32.dll",
        "VCRUNTIME140.dll",
        "MSVCP140.dll",
        "d3dcompiler_47.dll",
        "XINPUT1_4.dll",
      ],
      detected_dlls: [
        {
          stem: "version",
          file_name: "version.dll",
          category: "proxy",
          default_enabled: true,
          enabled: true,
          reason: "Mod loader / proxy DLL",
        },
      ],
      runtime_requirements: [
        {
          verb: "vcrun2022",
          label: "Visual C++ 2022",
          triggered_by: ["VCRUNTIME140.dll", "MSVCP140.dll"],
          installed: false,
        },
        {
          verb: "d3dcompiler_47",
          label: "DirectX Shader Compiler 47",
          triggered_by: ["d3dcompiler_47.dll"],
          installed: false,
        },
      ],
      icon_path: null,
      installer_exit_code: 0,
    };
  },
  inspectPortableExe: async (
    exePath: string,
    customName: string | null,
    runnerId: string | null
  ): Promise<InstallerInspection> => {
    const jobId = `sim-port-${Date.now()}`;
    const fileName = exePath.split(/[/\\]/).pop() || "Game.exe";
    const cleanName =
      customName?.trim() || fileName.replace(/\.exe$/i, "").replace(/[_.-]+/g, " ");
    return {
      game_id: jobId,
      prefix_path: `/home/user/.local/share/exeforge/prefixes/${jobId}`,
      runner_id: runnerId || "GE-Proton9-25",
      suggested_name: cleanName,
      candidates: [
        {
          path: exePath,
          file_name: fileName,
          relative_path: exePath,
          size_bytes: 18_500_000,
          score: 100,
          reason: "Game portable pilihan pengguna",
        },
      ],
      arch: "x64",
      graphics_api: "dx11",
      compat_tier: "modern",
      compat_summary: "Modern 64-bit · DirectX 11",
      recommended_verbs: ["vcrun2022"],
      imported_dlls: ["KERNEL32.dll", "VCRUNTIME140.dll"],
      detected_dlls: [],
      runtime_requirements: [
        {
          verb: "vcrun2022",
          label: "Visual C++ 2022",
          triggered_by: ["VCRUNTIME140.dll"],
          installed: false,
        },
      ],
      icon_path: null,
      installer_exit_code: 0,
    };
  },
  finalizeGameInstall: async (req: FinalizeInstallRequest): Promise<Game> => {
    if (req.winetricks_verbs.length > 0) {
      listeners.onInstallLog?.({
        job_id: req.game_id,
        stage: "installing-deps",
        line: `[SIMULASI] Memasang winetricks -q ${req.winetricks_verbs.join(" ")}...`,
      });
      await sleep(350);
    }
    const created: Game = {
      id: req.game_id,
      name: req.name,
      install_type: req.install_type,
      exe_path: req.exe_path,
      working_dir: req.exe_path.replace(/[/\\][^/\\]+$/, ""),
      prefix_path: req.prefix_path,
      runner_id: req.runner_id,
      cover_path: makePosterDataUrl(
        req.name.slice(0, 22),
        `${req.runner_id} · ${req.install_type}`,
        "#1a1a1e",
        "#3b82f6"
      ),
      icon_path: req.icon_path,
      launch_args: "",
      use_gamemode: mockSettings.default_gamemode,
      use_mangohud: mockSettings.default_mangohud,
      use_fsr: mockSettings.default_fsr,
      dxvk_async: false,
      use_esync: true,
      use_fsync: true,
      use_nvapi: false,
      boost_profile: "balanced",
      fps_limit: 0,
      cpu_limit: 0,
      low_vram_mode: false,
      custom_env_json: "{}",
      dll_overrides_json: req.dll_overrides_json ?? "{}",
      auto_install_deps: true,
      desktop_entry_path: req.create_desktop_shortcut
        ? `/home/user/.local/share/applications/exeforge-${req.game_id}.desktop`
        : null,
      created_at: Math.floor(Date.now() / 1000),
      last_played_at: null,
    };
    mockGames = [created, ...mockGames];
    return created;
  },
  runGameWinetricks: async (): Promise<void> => {
    await sleep(300);
  },
  refreshGameMetadata: async (gameId: string): Promise<Game> => {
    const found = mockGames.find((g) => g.id === gameId);
    if (!found) throw new Error("Game tidak ditemukan");
    return found;
  },
  toggleDesktopShortcut: async (
    gameId: string,
    enable: boolean
  ): Promise<Game> => {
    mockGames = mockGames.map((g) =>
      g.id === gameId
        ? {
            ...g,
            desktop_entry_path: enable
              ? `/home/user/.local/share/applications/exeforge-${g.id}.desktop`
              : null,
          }
        : g
    );
    const found = mockGames.find((g) => g.id === gameId);
    if (!found) throw new Error("Game tidak ditemukan");
    return found;
  },
  getSystemCapabilities: async (): Promise<SystemCapabilities> => ({
    has_gamemode: true,
    has_mangohud: true,
    has_gamescope: false,
    has_vulkaninfo: true,
    has_winetricks: true,
    has_umu_system: true,
    has_iso_tools: true,
    has_ntsync: true,
    gpu_vendor: "nvidia",
    gpu_name: "NVIDIA GeForce GTX 1650",
    gpu_vram_mb: 4096,
    cpu_threads: 32,
    is_low_vram: true,
  }),
  getBootstrapStatus: async (): Promise<RunnerBootstrapStatus> => ({
    has_umu: mockRunners.some((r) => r.kind === "umu"),
    umu_path: mockRunners.find((r) => r.kind === "umu")?.install_path ?? null,
    has_proton: mockRunners.some((r) => r.kind === "ge-proton"),
    default_proton:
      mockRunners.find((r) => r.kind === "ge-proton" && r.is_default) ?? null,
    needs_bootstrap: false,
  }),
  bootstrapRunners: async (): Promise<RunnerBootstrapStatus> =>
    previewApi.getBootstrapStatus(),
  listInstalledRunners: async (): Promise<Runner[]> => [...mockRunners],
  fetchRemoteReleases: async (
    kind: "ge-proton" | "umu"
  ): Promise<RemoteRelease[]> =>
    kind === "ge-proton"
      ? [
          {
            tag_name: "GE-Proton9-27",
            name: "GE-Proton9-27",
            kind: "ge-proton",
            download_url: "https://github.com/GloriousEggroll/proton-ge-custom",
            asset_name: "GE-Proton9-27.tar.gz",
            size_bytes: 472_000_000,
            published_at: "2026-11-20T00:00:00Z",
          },
          {
            tag_name: "GE-Proton9-25",
            name: "GE-Proton9-25",
            kind: "ge-proton",
            download_url: "https://github.com/GloriousEggroll/proton-ge-custom",
            asset_name: "GE-Proton9-25.tar.gz",
            size_bytes: 468_000_000,
            published_at: "2026-10-15T00:00:00Z",
          },
        ]
      : [
          {
            tag_name: "1.4.4",
            name: "umu-launcher 1.4.4",
            kind: "umu",
            download_url: "https://github.com/Open-Wine-Components/umu-launcher",
            asset_name: "umu-launcher-1.4.4-zipapp.tar",
            size_bytes: 18_200_000,
            published_at: "2026-11-10T00:00:00Z",
          },
        ],
  installRemoteRelease: async (rel: RemoteRelease): Promise<Runner> => {
    for (const pct of [25, 65, 100]) {
      listeners.onDownloadProgress?.({
        runner_name: rel.tag_name,
        kind: rel.kind,
        downloaded: Math.round((rel.size_bytes * pct) / 100),
        total: rel.size_bytes,
        percent: pct,
        stage: pct === 100 ? "completed" : "downloading",
        message:
          pct === 100
            ? `${rel.tag_name} siap digunakan.`
            : `[SIMULASI] Mengunduh ${rel.tag_name} (${pct}%)`,
      });
      await sleep(220);
    }
    const runner: Runner = {
      id: rel.kind === "umu" ? `umu-${rel.tag_name}` : rel.tag_name,
      name: rel.tag_name,
      kind: rel.kind,
      install_path: `/home/user/.local/share/exeforge/runners/${rel.tag_name}`,
      is_default: false,
    };
    mockRunners = [...mockRunners, runner];
    return runner;
  },
  setDefaultRunner: async (runnerId: string): Promise<void> => {
    const target = mockRunners.find((r) => r.id === runnerId);
    if (!target) return;
    mockRunners = mockRunners.map((r) =>
      r.kind === target.kind ? { ...r, is_default: r.id === runnerId } : r
    );
  },
  deleteRunner: async (runnerId: string): Promise<void> => {
    mockRunners = mockRunners.filter((r) => r.id !== runnerId);
  },
  getAppSettings: async (): Promise<AppSettings> => ({ ...mockSettings }),
  saveAppSettings: async (settings: AppSettings): Promise<AppSettings> => {
    mockSettings = { ...settings };
    return mockSettings;
  },
  readGameLog: async (gameId: string): Promise<string> =>
    `=== ExeForge Preview Log (${gameId}) ===\n[SIMULASI] gamemoderun mangohud umu-run ...\n[OUT] Proton: Upgrading prefix...\n[OUT] fsync: up and running.`,
  openPrefixFolder: async (): Promise<void> => {},
  cancelInstallCleanup: async (_gameId: string): Promise<void> => {},
  setCustomGameCover: async (
    gameId: string,
    _sourceImagePath: string
  ): Promise<Game> => {
    const found = mockGames.find((g) => g.id === gameId);
    if (!found) throw new Error("Game tidak ditemukan");
    return found;
  },
  runPrefixTool: async (
    _gameId: string,
    _tool: "winecfg" | "kill-wineserver"
  ): Promise<void> => {},
  previewLaunchPlan: async (
    gameId: string,
    draft?: GameSettingsUpdate
  ): Promise<LaunchPlanPreview> => {
    const base = mockGames.find((x) => x.id === gameId);
    const g = base && draft ? { ...base, ...draft } : base;
    return {
      plan: {
        program: g?.use_gamemode ? "gamemoderun" : "/usr/bin/umu-run",
        args: g?.use_gamemode
          ? ["/usr/bin/umu-run", g.exe_path]
          : [g?.exe_path ?? "/games/game.exe"],
        env: {
          WINEPREFIX: g?.prefix_path ?? "/tmp/pfx",
          PROTON_USE_NTSYNC: g?.use_esync && g?.use_fsync ? "1" : "0",
          VKD3D_CONFIG: g?.low_vram_mode ? "no_upload_hvv,nodxr" : "",
          DXVK_CONFIG: g?.low_vram_mode ? "dxgi.maxDeviceMemory=3072" : "",
          ...(g && g.fps_limit > 0
            ? {
                DXVK_FRAME_RATE: String(g.fps_limit),
                VKD3D_FRAME_RATE: String(g.fps_limit),
              }
            : {}),
        },
        working_dir: g?.working_dir ?? "/games",
      },
      detected_proxy_dlls: [],
      scan_report: {
        exe_path: g?.exe_path ?? "/games/game.exe",
        arch: "x64",
        graphics_api: "dx11",
        compat_tier: "modern",
        compat_summary: "Modern 64-bit · DirectX 11",
        detected_dlls: [],
        effective_winedlloverrides: null,
        required_runtimes: [],
        missing_verbs: [],
        installer_tool: "winetricks",
      },
      shader_cache_bytes: 6_350_000,
      warnings: [],
    };
  },
  scanGameDependencies: async (gameId: string): Promise<PreLaunchScanReport> => {
    const g = mockGames.find((x) => x.id === gameId);
    return {
      exe_path: g?.exe_path ?? "/games/game.exe",
      arch: "x64",
      graphics_api: "dx11",
      compat_tier: "modern",
      compat_summary: "Modern 64-bit · DirectX 11",
      detected_dlls: [],
      effective_winedlloverrides: null,
      required_runtimes: [],
      missing_verbs: [],
      installer_tool: "winetricks",
    };
  },
  applyRecommendedBoost: async (gameId: string): Promise<Game> => {
    mockGames = mockGames.map((g) =>
      g.id === gameId
        ? {
            ...g,
            use_gamemode: true,
            use_esync: true,
            use_fsync: true,
            use_nvapi: true,
            boost_profile: "ultra",
            low_vram_mode: false,
            cpu_limit: 16,
          }
        : g
    );
    const found = mockGames.find((g) => g.id === gameId);
    if (!found) throw new Error("Game tidak ditemukan");
    return found;
  },
  clearShaderCache: async (_gameId: string): Promise<number> => 6_350_000,
};

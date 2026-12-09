import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Boxes,
  Download,
  Gamepad2,
  HelpCircle,
  Loader2,
  Search,
  Settings,
  X,
} from "lucide-react";
import { DropZone } from "./components/DropZone";
import { GameGrid } from "./components/GameGrid";
import { GameSettingsDrawer } from "./components/GameSettingsDrawer";
import { InstallModal } from "./components/InstallModal";
import { RunnerManager } from "./components/RunnerManager";
import { SettingsModal } from "./components/SettingsModal";
import { useTauriEvents } from "./hooks/useTauriEvents";
import {
  api,
  type AppSettings,
  type Game,
  type GameStatusEvent,
  type InstallerInspection,
  type PreLaunchStatusEvent,
  type Runner,
  type RunnerBootstrapStatus,
  type SystemCapabilities,
} from "./types/game";
import { isTauriRuntime } from "./utils/previewMock";

const DEFAULT_SETTINGS: AppSettings = {
  steamgriddb_api_key: "",
  auto_bootstrap_runners: true,
  auto_desktop_shortcut: true,
  default_gamemode: true,
  default_mangohud: false,
  default_fsr: true,
};

export function App() {
  const [games, setGames] = useState<Game[]>([]);
  const [runners, setRunners] = useState<Runner[]>([]);
  const [runningIds, setRunningIds] = useState<string[]>([]);
  const [capabilities, setCapabilities] = useState<SystemCapabilities | null>(
    null
  );
  const [bootstrapStatus, setBootstrapStatus] =
    useState<RunnerBootstrapStatus | null>(null);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);

  const [searchQuery, setSearchQuery] = useState("");
  const [typeFilter, setTypeFilter] = useState<"all" | "installer" | "portable">(
    "all"
  );
  const [sortBy, setSortBy] = useState<"recent" | "newest" | "name">("recent");
  const [dropMode, setDropMode] = useState<"installer" | "portable">(
    "installer"
  );
  const [selectedGame, setSelectedGame] = useState<Game | null>(null);
  const [boostingId, setBoostingId] = useState<string | null>(null);
  const [runnerModalOpen, setRunnerModalOpen] = useState(false);
  const [settingsModalOpen, setSettingsModalOpen] = useState(false);
  const [showGuide, setShowGuide] = useState(false);
  const [bootstrappingBanner, setBootstrappingBanner] = useState(false);
  const didAutoBootstrapRef = useRef(false);

  const [toast, setToast] = useState<{ text: string; isError: boolean } | null>(
    null
  );

  // Install modal state
  const [installOpen, setInstallOpen] = useState(false);
  const [installPhase, setInstallPhase] = useState<
    "running" | "review" | "finalizing" | "error"
  >("running");
  const [installMode, setInstallMode] = useState<"installer" | "portable">(
    "installer"
  );
  const [installSourcePath, setInstallSourcePath] = useState("");
  const [inspection, setInspection] = useState<InstallerInspection | null>(
    null
  );
  const [installError, setInstallError] = useState<string | null>(null);

  const notify = useCallback((text: string, isError = false) => {
    setToast({ text, isError });
    setTimeout(() => {
      setToast((curr) => (curr?.text === text ? null : curr));
    }, 4500);
  }, []);

  const refreshAll = useCallback(async () => {
    try {
      const [gList, rList, rIds, caps, boot, appSet] = await Promise.all([
        api.listGames(),
        api.listInstalledRunners(),
        api.getRunningGames(),
        api.getSystemCapabilities(),
        api.getBootstrapStatus(),
        api.getAppSettings(),
      ]);
      setGames(gList);
      setRunners(rList);
      setRunningIds(rIds);
      setCapabilities(caps);
      setBootstrapStatus(boot);
      setSettings(appSet);
    } catch {
      // Ignore outside Tauri
    }
  }, []);

  useEffect(() => {
    void refreshAll();
  }, [refreshAll]);

  const startInstallFlow = useCallback(
    async (
      filePath: string,
      mode: "installer" | "portable",
      customName: string,
      runnerId: string | null
    ) => {
      setInstallMode(mode);
      setInstallSourcePath(filePath);
      setInspection(null);
      setInstallError(null);
      setInstallPhase("running");
      setInstallOpen(true);

      try {
        const result =
          mode === "installer"
            ? await api.startExeInstaller(
                filePath,
                customName || null,
                runnerId
              )
            : await api.inspectPortableExe(
                filePath,
                customName || null,
                runnerId
              );
        if (
          mode === "installer" &&
          result.candidates.length === 1 &&
          result.candidates[0].path === filePath
        ) {
          setInstallMode("portable");
        }
        setInspection(result);
        setInstallPhase("review");
      } catch (err) {
        setInstallError(String(err));
        setInstallPhase("error");
      }
    },
    []
  );

  const handleExeDropped = useCallback(
    (filePath: string) => {
      if (installOpen) return;
      const defaultProton =
        runners.find((r) => r.kind === "ge-proton" && r.is_default)?.id ??
        runners.find((r) => r.kind === "ge-proton")?.id ??
        null;
      const modeForDrop = filePath.toLowerCase().endsWith(".iso")
        ? "installer"
        : dropMode;
      if (modeForDrop !== dropMode) {
        setDropMode(modeForDrop);
      }
      void startInstallFlow(filePath, modeForDrop, "", defaultProton);
    },
    [dropMode, installOpen, runners, startInstallFlow]
  );

  const handleGameStatus = useCallback(
    (ev: GameStatusEvent) => {
      setRunningIds((prev) =>
        ev.running
          ? Array.from(new Set([...prev, ev.game_id]))
          : prev.filter((id) => id !== ev.game_id)
      );
      if (!ev.running && ev.error) {
        notify(`Game berhenti dengan error: ${ev.error}`, true);
      }
      if (!ev.running) {
        void api.listGames().then(setGames).catch(() => {});
      }
    },
    [notify]
  );

  const handlePreLaunchStatus = useCallback(
    (ev: PreLaunchStatusEvent) => {
      if (
        ev.stage === "installing-deps" ||
        ev.stage === "deps-ready" ||
        ev.is_warning
      ) {
        notify(ev.message, ev.is_warning);
      }
    },
    [notify]
  );

  const { downloadProgress, installLogs, clearInstallLogs, isDraggingFile } =
    useTauriEvents({
      onExeDropped: handleExeDropped,
      onGameStatus: handleGameStatus,
      onPreLaunchStatus: handlePreLaunchStatus,
    });

  const handleStartFromDropZone = (
    filePath: string,
    mode: "installer" | "portable",
    customName: string,
    runnerId: string | null
  ) => {
    clearInstallLogs();
    void startInstallFlow(filePath, mode, customName, runnerId);
  };

  const handleFinalizeInstall = async (params: {
    name: string;
    exePath: string;
    verbs: string[];
    dllOverridesJson: string;
    createDesktopShortcut: boolean;
  }) => {
    if (!inspection) return;
    setInstallPhase("finalizing");
    try {
      const created = await api.finalizeGameInstall({
        game_id: inspection.game_id,
        name: params.name,
        exe_path: params.exePath,
        prefix_path: inspection.prefix_path,
        runner_id: inspection.runner_id,
        install_type: installMode,
        winetricks_verbs: params.verbs,
        dll_overrides_json: params.dllOverridesJson,
        icon_path: inspection.icon_path,
        create_desktop_shortcut: params.createDesktopShortcut,
      });
      setGames((prev) => [created, ...prev]);
      setInstallOpen(false);
      clearInstallLogs();
      notify(`"${created.name}" ditambahkan ke koleksi.`);
    } catch (err) {
      setInstallError(String(err));
      setInstallPhase("error");
    }
  };

  const handleLaunchGame = async (gameId: string) => {
    try {
      await api.launchGame(gameId);
      setRunningIds((prev) => Array.from(new Set([...prev, gameId])));
      if (!isTauriRuntime()) {
        notify("Mode preview: game disimulasikan berjalan.");
      }
    } catch (err) {
      notify(String(err), true);
    }
  };

  const handleStopGame = async (gameId: string) => {
    try {
      await api.stopGame(gameId);
      setRunningIds((prev) => prev.filter((id) => id !== gameId));
      notify("Game dihentikan.");
    } catch (err) {
      notify(String(err), true);
    }
  };

  const handleBoostGame = async (gameId: string) => {
    setBoostingId(gameId);
    try {
      const updated = await api.applyRecommendedBoost(gameId);
      setGames((prev) => prev.map((g) => (g.id === updated.id ? updated : g)));
      setSelectedGame((curr) => (curr?.id === updated.id ? updated : curr));
      const profileLabel =
        updated.boost_profile === "ultra"
          ? "Boost Ultra"
          : updated.boost_profile === "balanced"
            ? "Seimbang (Aman)"
            : "Standar";
      const notes = [
        profileLabel,
        updated.fps_limit > 0 ? `${updated.fps_limit} FPS` : null,
        updated.low_vram_mode ? "Hemat VRAM" : null,
        updated.cpu_limit > 0 ? `${updated.cpu_limit} Thread` : null,
        updated.use_gamemode ? "GameMode" : null,
      ].filter(Boolean);
      notify(`"${updated.name}" dioptimalkan (${notes.join(" · ")}).`);
    } catch (err) {
      notify(String(err), true);
    } finally {
      setBoostingId(null);
    }
  };

  const handleQuickBootstrap = useCallback(async () => {
    setBootstrappingBanner(true);
    try {
      const status = await api.bootstrapRunners();
      setBootstrapStatus(status);
      const rList = await api.listInstalledRunners();
      setRunners(rList);
      notify("Mesin GE-Proton & UMU berhasil disiapkan.");
    } catch (err) {
      notify(String(err), true);
    } finally {
      setBootstrappingBanner(false);
    }
  }, [notify]);

  useEffect(() => {
    if (
      isTauriRuntime() &&
      bootstrapStatus?.needs_bootstrap &&
      settings.auto_bootstrap_runners &&
      !bootstrappingBanner &&
      !didAutoBootstrapRef.current
    ) {
      didAutoBootstrapRef.current = true;
      void handleQuickBootstrap();
    }
  }, [
    bootstrapStatus,
    settings.auto_bootstrap_runners,
    bootstrappingBanner,
    handleQuickBootstrap,
  ]);

  const filteredGames = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    const list = games.filter((g) => {
      const matchSearch = !q || g.name.toLowerCase().includes(q);
      const matchType =
        typeFilter === "all" || g.install_type === typeFilter;
      return matchSearch && matchType;
    });
    return [...list].sort((a, b) => {
      if (sortBy === "name") {
        return a.name.localeCompare(b.name);
      }
      if (sortBy === "newest") {
        return b.created_at - a.created_at;
      }
      const ta = a.last_played_at ?? a.created_at;
      const tb = b.last_played_at ?? b.created_at;
      return tb - ta;
    });
  }, [games, searchQuery, typeFilter, sortBy]);

  return (
    <div className="min-h-screen bg-[#111113] text-zinc-100 flex flex-col">
      {/* Top Navbar */}
      <header className="sticky top-0 z-30 border-b border-zinc-800 bg-[#111113]/95 backdrop-blur-sm">
        <div className="max-w-7xl mx-auto px-5 py-3 flex flex-wrap items-center justify-between gap-4">
          <div className="flex items-center gap-3">
            <div className="w-8 h-8 rounded-lg bg-zinc-800 border border-zinc-700 flex items-center justify-center text-zinc-100">
              <Gamepad2 className="w-4 h-4" />
            </div>
            <div>
              <div className="flex items-center gap-2">
                <h1 className="text-sm font-semibold tracking-tight text-zinc-100">
                  ExeForge
                </h1>
                {!isTauriRuntime() && (
                  <span className="px-1.5 py-0.5 rounded bg-zinc-800 border border-zinc-700 text-[10px] font-medium text-zinc-400">
                    Preview
                  </span>
                )}
              </div>
              <p className="text-[11px] text-zinc-400">
                Installer & launcher game Windows (.exe / .iso) untuk Linux
              </p>
            </div>
          </div>

          <div className="flex items-center gap-2">
            <div className="relative">
              <Search className="w-3.5 h-3.5 text-zinc-500 absolute left-3 top-1/2 -translate-y-1/2" />
              <input
                type="text"
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
                placeholder="Cari game..."
                className="bg-[#161619] border border-zinc-800 rounded-lg pl-8 pr-3 py-1.5 text-xs text-zinc-200 placeholder:text-zinc-500 focus:outline-none focus:border-zinc-600 w-44 sm:w-52"
              />
            </div>

            <button
              type="button"
              onClick={() => setShowGuide((v) => !v)}
              className={`px-2.5 py-1.5 rounded-lg border text-xs font-medium flex items-center gap-1.5 transition ${
                showGuide
                  ? "bg-zinc-800 border-zinc-600 text-zinc-100"
                  : "bg-[#161619] hover:bg-zinc-800 border-zinc-800 text-zinc-300"
              }`}
            >
              <HelpCircle className="w-3.5 h-3.5 text-zinc-400" />
              <span className="hidden sm:inline">Panduan</span>
            </button>

            <button
              type="button"
              onClick={() => setRunnerModalOpen(true)}
              className="px-2.5 py-1.5 rounded-lg bg-[#161619] hover:bg-zinc-800 border border-zinc-800 text-xs font-medium text-zinc-300 flex items-center gap-1.5 transition"
            >
              <Boxes className="w-3.5 h-3.5 text-zinc-400" />
              <span>Mesin Game</span>
              {bootstrapStatus?.needs_bootstrap && (
                <span className="w-1.5 h-1.5 rounded-full bg-amber-400" />
              )}
            </button>

            <button
              type="button"
              onClick={() => setSettingsModalOpen(true)}
              className="p-1.5 rounded-lg bg-[#161619] hover:bg-zinc-800 border border-zinc-800 text-zinc-400 hover:text-zinc-100 transition"
              title="Pengaturan"
            >
              <Settings className="w-4 h-4" />
            </button>
          </div>
        </div>
      </header>

      {/* Main Content */}
      <main className="flex-1 max-w-7xl w-full mx-auto px-5 py-6 space-y-6">
        {showGuide && (
          <div className="rounded-xl border border-zinc-800 bg-[#161619] p-4 space-y-3">
            <div className="flex items-center justify-between">
              <h2 className="text-xs font-semibold text-zinc-200">
                Cara Pakai ExeForge
              </h2>
              <button
                type="button"
                onClick={() => setShowGuide(false)}
                className="p-1 rounded text-zinc-400 hover:text-zinc-100"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
            <div className="grid grid-cols-1 md:grid-cols-3 gap-3 text-xs">
              <div className="rounded-lg bg-[#111113] border border-zinc-800 p-3">
                <div className="font-medium text-zinc-200 mb-1">
                  1. Siapkan Mesin
                </div>
                <p className="text-zinc-400 leading-relaxed">
                  UMU & GE-Proton diunduh otomatis lewat menu Mesin Game.
                </p>
              </div>
              <div className="rounded-lg bg-[#111113] border border-zinc-800 p-3">
                <div className="font-medium text-zinc-200 mb-1">
                  2. Tarik File .iso / .exe
                </div>
                <p className="text-zinc-400 leading-relaxed">
                  Drop file ISO, setup.exe, atau game portable ke area unggah.
                </p>
              </div>
              <div className="rounded-lg bg-[#111113] border border-zinc-800 p-3">
                <div className="font-medium text-zinc-200 mb-1">
                  3. Klik Mainkan
                </div>
                <p className="text-zinc-400 leading-relaxed">
                  Game langsung berjalan dengan optimasi dan shortcut menu.
                </p>
              </div>
            </div>
          </div>
        )}

        {bootstrapStatus?.needs_bootstrap && (
          <div className="rounded-xl border border-amber-900/60 bg-amber-950/20 p-4 flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-start gap-3">
              <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
              <div>
                <h2 className="text-xs font-semibold text-amber-200">
                  Komponen Penggerak Game Belum Terpasang
                </h2>
                <p className="text-xs text-amber-200/75 mt-0.5">
                  ExeForge perlu mengunduh{" "}
                  {!bootstrapStatus.has_umu ? "UMU-Launcher" : ""}
                  {!bootstrapStatus.has_umu && !bootstrapStatus.has_proton
                    ? " & "
                    : ""}
                  {!bootstrapStatus.has_proton ? "GE-Proton" : ""} sekali saja
                  agar game Windows bisa dijalankan.
                </p>
              </div>
            </div>

            <button
              type="button"
              disabled={bootstrappingBanner}
              onClick={handleQuickBootstrap}
              className="px-3.5 py-1.5 rounded-lg bg-zinc-100 hover:bg-white text-zinc-950 text-xs font-semibold flex items-center gap-1.5 transition disabled:opacity-60"
            >
              {bootstrappingBanner ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <Download className="w-3.5 h-3.5" />
              )}
              {bootstrappingBanner ? "Memasang..." : "Pasang Otomatis"}
            </button>
          </div>
        )}

        {downloadProgress && !runnerModalOpen && (
          <div className="rounded-lg border border-zinc-800 bg-[#161619] px-4 py-3 space-y-1.5">
            <div className="flex justify-between text-xs text-zinc-300">
              <span>{downloadProgress.message}</span>
              <span>{downloadProgress.percent.toFixed(0)}%</span>
            </div>
            <div className="h-1.5 rounded-full bg-zinc-900 overflow-hidden">
              <div
                className="h-full bg-zinc-200 transition-all"
                style={{ width: `${downloadProgress.percent}%` }}
              />
            </div>
          </div>
        )}

        <DropZone
          runners={runners}
          isDraggingFile={isDraggingFile}
          mode={dropMode}
          onModeChange={setDropMode}
          onStartInstall={handleStartFromDropZone}
          disabled={installOpen}
        />

        <section className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex flex-wrap items-center gap-2.5">
              <h2 className="text-sm font-semibold text-zinc-200">
                Koleksi Game ({filteredGames.length})
              </h2>
              {capabilities && (capabilities.gpu_name || capabilities.has_ntsync) && (
                <span className="px-2 py-0.5 rounded-md bg-[#161619] border border-zinc-800 text-[11px] text-zinc-400">
                  {capabilities.gpu_name
                    ? capabilities.gpu_name.replace(/^NVIDIA GeForce\s+/i, "")
                    : capabilities.gpu_vendor.toUpperCase()}
                  {capabilities.gpu_vram_mb
                    ? ` ${Math.round(capabilities.gpu_vram_mb / 1024)}GB`
                    : ""}
                  {capabilities.has_ntsync ? " · NTSync" : ""}
                </span>
              )}
              {runningIds.length > 0 && (
                <span className="text-xs text-emerald-400">
                  {runningIds.length} sedang berjalan
                </span>
              )}
            </div>

            {games.length > 0 && (
              <div className="flex flex-wrap items-center gap-2">
                <div className="inline-flex rounded-lg bg-[#161619] p-1 border border-zinc-800 text-xs">
                  {[
                    { id: "all" as const, label: "Semua" },
                    { id: "installer" as const, label: "Terpasang" },
                    { id: "portable" as const, label: "Portable" },
                  ].map((f) => (
                    <button
                      key={f.id}
                      type="button"
                      onClick={() => setTypeFilter(f.id)}
                      className={`px-2.5 py-1 rounded-md font-medium transition ${
                        typeFilter === f.id
                          ? "bg-zinc-800 text-zinc-100"
                          : "text-zinc-400 hover:text-zinc-200"
                      }`}
                    >
                      {f.label}
                    </button>
                  ))}
                </div>

                <select
                  value={sortBy}
                  onChange={(e) =>
                    setSortBy(e.target.value as "recent" | "newest" | "name")
                  }
                  aria-label="Urutkan koleksi"
                  className="bg-[#161619] border border-zinc-800 rounded-lg px-2.5 py-1.5 text-xs text-zinc-300 focus:outline-none focus:border-zinc-600"
                >
                  <option value="recent">Terakhir Dimainkan</option>
                  <option value="newest">Terbaru Ditambahkan</option>
                  <option value="name">Nama (A–Z)</option>
                </select>
              </div>
            )}
          </div>

          <GameGrid
            games={filteredGames}
            runningIds={runningIds}
            boostingId={boostingId}
            onLaunch={handleLaunchGame}
            onStop={handleStopGame}
            onBoost={(id) => void handleBoostGame(id)}
            onOpenSettings={setSelectedGame}
          />
        </section>
      </main>

      {/* Modals & Drawers */}
      <InstallModal
        isOpen={installOpen}
        phase={installPhase}
        mode={installMode}
        sourcePath={installSourcePath}
        inspection={inspection}
        errorMessage={installError}
        logs={installLogs}
        defaultDesktopShortcut={settings.auto_desktop_shortcut}
        onFinalize={handleFinalizeInstall}
        onRetryAsPortable={() => {
          const defaultProton =
            runners.find((r) => r.kind === "ge-proton" && r.is_default)?.id ??
            runners.find((r) => r.kind === "ge-proton")?.id ??
            null;
          clearInstallLogs();
          void startInstallFlow(
            installSourcePath,
            "portable",
            "",
            defaultProton
          );
        }}
        onClose={() => {
          if (inspection && installPhase !== "finalizing") {
            void api.cancelInstallCleanup(inspection.game_id).catch(() => {});
          }
          setInspection(null);
          setInstallOpen(false);
          clearInstallLogs();
        }}
      />

      <GameSettingsDrawer
        game={selectedGame}
        runners={runners}
        capabilities={capabilities}
        onClose={() => setSelectedGame(null)}
        onGameUpdated={(updated) => {
          setGames((prev) =>
            prev.map((g) => (g.id === updated.id ? updated : g))
          );
          setSelectedGame(updated);
        }}
        onGameDeleted={(id) => {
          setGames((prev) => prev.filter((g) => g.id !== id));
          setSelectedGame(null);
        }}
        onNotify={notify}
      />

      <RunnerManager
        isOpen={runnerModalOpen}
        runners={runners}
        bootstrapStatus={bootstrapStatus}
        downloadProgress={downloadProgress}
        onClose={() => setRunnerModalOpen(false)}
        onRunnersChanged={() => void refreshAll()}
        onNotify={notify}
      />

      <SettingsModal
        isOpen={settingsModalOpen}
        settings={settings}
        capabilities={capabilities}
        onClose={() => setSettingsModalOpen(false)}
        onSaved={setSettings}
        onNotify={notify}
      />

      {toast && (
        <div
          className={`fixed bottom-5 right-5 z-50 px-3.5 py-2 rounded-lg border text-xs font-medium shadow-lg ${
            toast.isError
              ? "bg-red-950 border-red-800 text-red-100"
              : "bg-zinc-900 border-zinc-700 text-zinc-100"
          }`}
        >
          {toast.text}
        </div>
      )}
    </div>
  );
}

export default App;

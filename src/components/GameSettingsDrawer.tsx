import React, { useEffect, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  ChevronDown,
  Cpu,
  FileText,
  FolderOpen,
  ImagePlus,
  MonitorUp,
  Power,
  RefreshCw,
  Save,
  Sparkles,
  Terminal,
  Trash2,
  Wrench,
  X,
  Zap,
} from "lucide-react";
import {
  api,
  formatBytes,
  isDllOverrideEnabled,
  parseDllOverridesConfig,
  toggleDllOverrideJson,
  type Game,
  type GameSettingsUpdate,
  type LaunchPlanPreview,
  type Runner,
  type SystemCapabilities,
} from "../types/game";

interface GameSettingsDrawerProps {
  game: Game | null;
  runners: Runner[];
  capabilities: SystemCapabilities | null;
  onClose: () => void;
  onGameUpdated: (game: Game) => void;
  onGameDeleted: (gameId: string) => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

const WINETRICKS_FRIENDLY: Array<{ verb: string; label: string }> = [
  { verb: "vcrun2022", label: "Visual C++ 2022" },
  { verb: "d3dcompiler_47", label: "DirectX Shader" },
  { verb: "d3dx9", label: "DirectX 9" },
  { verb: "dotnet48", label: ".NET 4.8" },
  { verb: "mf", label: "Pemutar Video" },
];

function gameToForm(g: Game): GameSettingsUpdate {
  return {
    id: g.id,
    name: g.name,
    exe_path: g.exe_path,
    working_dir: g.working_dir,
    runner_id: g.runner_id,
    launch_args: g.launch_args,
    use_gamemode: g.use_gamemode,
    use_mangohud: g.use_mangohud,
    use_fsr: g.use_fsr,
    dxvk_async: g.dxvk_async,
    use_esync: g.use_esync,
    use_fsync: g.use_fsync,
    use_nvapi: g.use_nvapi,
    boost_profile: g.boost_profile || "balanced",
    fps_limit: g.fps_limit ?? 0,
    cpu_limit: g.cpu_limit ?? 0,
    low_vram_mode: Boolean(g.low_vram_mode),
    custom_env_json: g.custom_env_json || "{}",
    dll_overrides_json: g.dll_overrides_json || "{}",
    auto_install_deps: g.auto_install_deps ?? true,
  };
}

const FPS_PRESETS = [50, 60, 75, 90, 100, 120, 144];
const CPU_PRESETS = [4, 6, 8, 12, 16, 24];

export const GameSettingsDrawer: React.FC<GameSettingsDrawerProps> = ({
  game,
  runners,
  capabilities,
  onClose,
  onGameUpdated,
  onGameDeleted,
  onNotify,
}) => {
  const [form, setForm] = useState<GameSettingsUpdate | null>(null);
  const [saving, setSaving] = useState(false);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [customVerb, setCustomVerb] = useState("");
  const [deletePrefix, setDeletePrefix] = useState(true);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [logText, setLogText] = useState<string | null>(null);
  const [launchPreview, setLaunchPreview] = useState<LaunchPlanPreview | null>(
    null
  );
  const [showLaunchPlan, setShowLaunchPlan] = useState(false);
  const [showLocalNonProxyDlls, setShowLocalNonProxyDlls] = useState(false);
  const [showAdvanced, setShowAdvanced] = useState(false);

  const gameId = game?.id ?? null;

  // Only reset drawer form & panels when switching to a different game or closing,
  // so saving/updating cover/toggling shortcut never wipes unsaved edits or collapses Inspeksi Env.
  useEffect(() => {
    if (game) {
      setForm(gameToForm(game));
      setLogText(null);
      setShowLaunchPlan(false);
      setConfirmDelete(false);
    } else {
      setForm(null);
      setLaunchPreview(null);
      setShowAdvanced(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [gameId]);

  // Live-preview launch plan & warnings from current draft form (debounced)
  useEffect(() => {
    if (!gameId || !form || form.id !== gameId) return;
    let cancelled = false;
    const timer = window.setTimeout(() => {
      void api
        .previewLaunchPlan(gameId, form)
        .then((res) => {
          if (!cancelled) setLaunchPreview(res);
        })
        .catch(() => {
          if (!cancelled) setLaunchPreview(null);
        });
    }, 120);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [gameId, form]);

  useEffect(() => {
    if (!gameId) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !saving && busyAction === null) {
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [gameId, saving, busyAction, onClose]);

  if (!game || !form) return null;

  const isDirty = JSON.stringify(form) !== JSON.stringify(gameToForm(game));
  const hostThreads = capabilities?.cpu_threads ?? 32;
  const cpuOptions = Array.from(
    new Set([
      ...CPU_PRESETS.filter((n) => n < hostThreads),
      ...(form.cpu_limit > 0 ? [form.cpu_limit] : []),
    ])
  ).sort((a, b) => a - b);
  const fpsOptions = Array.from(
    new Set([
      ...FPS_PRESETS,
      ...(form.fps_limit > 0 ? [form.fps_limit] : []),
    ])
  ).sort((a, b) => a - b);

  const protonRunners = runners.filter((r) => r.kind === "ge-proton");

  const handleBrowseExe = async () => {
    const selected = await openDialog({
      multiple: false,
      directory: false,
      defaultPath: form.working_dir,
      filters: [{ name: "File Game Windows", extensions: ["exe"] }],
    });
    if (typeof selected === "string" && selected.length > 0) {
      const idx = selected.lastIndexOf("/");
      const parent = idx > 0 ? selected.slice(0, idx) : form.working_dir;
      setForm({ ...form, exe_path: selected, working_dir: parent });
    }
  };

  const handleBrowseWorkingDir = async () => {
    const selected = await openDialog({
      multiple: false,
      directory: true,
      defaultPath: form.working_dir,
      title: "Pilih Folder Kerja Game",
    });
    if (typeof selected === "string" && selected.length > 0) {
      setForm({ ...form, working_dir: selected });
    }
  };

  const handlePickCustomCover = async () => {
    const selected = await openDialog({
      multiple: false,
      directory: false,
      title: "Pilih Gambar Cover Game",
      filters: [
        {
          name: "Gambar Cover",
          extensions: ["png", "jpg", "jpeg", "webp"],
        },
      ],
    });
    if (typeof selected === "string" && selected.length > 0) {
      setBusyAction("custom-cover");
      try {
        const updated = await api.setCustomGameCover(game.id, selected);
        onGameUpdated(updated);
        onNotify("Cover lokal berhasil dipasang.");
      } catch (err) {
        onNotify(String(err), true);
      } finally {
        setBusyAction(null);
      }
    }
  };

  const handleRunPrefixTool = async (tool: "winecfg" | "kill-wineserver") => {
    setBusyAction(tool);
    try {
      await api.runPrefixTool(game.id, tool);
      onNotify(
        tool === "winecfg"
          ? "Winecfg dibuka untuk prefix game ini."
          : "Wineserver berhasil dihentikan."
      );
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setBusyAction(null);
    }
  };

  const handleAutoBoost = async () => {
    setBusyAction("auto-boost");
    try {
      const updated = await api.applyRecommendedBoost(game.id);
      setForm(gameToForm(updated));
      onGameUpdated(updated);
      const profileLabel =
        updated.boost_profile === "ultra"
          ? "Boost Ultra"
          : updated.boost_profile === "balanced"
            ? "Seimbang (Aman)"
            : "Standar";
      const notes = [
        profileLabel,
        updated.fps_limit > 0 ? `${updated.fps_limit} FPS` : null,
        updated.cpu_limit > 0 ? `${updated.cpu_limit} Thread` : null,
        updated.low_vram_mode ? "Hemat VRAM" : null,
      ].filter(Boolean);
      onNotify(`Auto-Boost aktif untuk "${updated.name}" (${notes.join(" · ")}).`);
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setBusyAction(null);
    }
  };

  const handleClearShaderCache = async () => {
    setBusyAction("clear-cache");
    try {
      const freed = await api.clearShaderCache(game.id);
      const preview = await api
        .previewLaunchPlan(game.id, form)
        .catch(() => null);
      setLaunchPreview(preview);
      onNotify(
        freed > 0
          ? `Cache shader dibersihkan (${formatBytes(freed)} dibebaskan).`
          : "Cache shader sudah bersih."
      );
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setBusyAction(null);
    }
  };

  const handleSave = async () => {
    try {
      const parsed: unknown = JSON.parse(form.custom_env_json || "{}");
      if (
        typeof parsed !== "object" ||
        parsed === null ||
        Array.isArray(parsed)
      ) {
        onNotify(
          'Format Variabel Environment harus berupa objek JSON, mis. {"KEY":"VALUE"}.',
          true
        );
        return;
      }
    } catch {
      onNotify("Format pengaturan tambahan (JSON) tidak valid.", true);
      return;
    }

    setSaving(true);
    try {
      const updated = await api.updateGameSettings(form);
      setForm(gameToForm(updated));
      onGameUpdated(updated);
      onNotify("Pengaturan game disimpan.");
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setSaving(false);
    }
  };

  const handleToggleShortcut = async () => {
    setBusyAction("shortcut");
    try {
      const enable = !game.desktop_entry_path;
      const updated = await api.toggleDesktopShortcut(game.id, enable);
      onGameUpdated(updated);
      onNotify(
        enable
          ? "Shortcut ditambahkan ke Menu Aplikasi Linux."
          : "Shortcut dihapus dari Menu Aplikasi."
      );
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setBusyAction(null);
    }
  };

  const handleRefreshMetadata = async () => {
    setBusyAction("metadata");
    try {
      const updated = await api.refreshGameMetadata(game.id);
      onGameUpdated(updated);
      onNotify("Cover dan ikon diperbarui.");
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setBusyAction(null);
    }
  };

  const handleRunWinetricks = async (verbs: string[]) => {
    if (verbs.length === 0) return;
    setBusyAction(`wt:${verbs.join(",")}`);
    try {
      await api.runGameWinetricks(game.id, verbs);
      const preview = await api
        .previewLaunchPlan(game.id, form)
        .catch(() => null);
      if (preview) setLaunchPreview(preview);
      onNotify(`Komponen (${verbs.join(", ")}) selesai dipasang.`);
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setBusyAction(null);
    }
  };

  const handleOpenPrefix = async () => {
    try {
      await api.openPrefixFolder(game.id);
    } catch (err) {
      onNotify(`Gagal membuka folder: ${String(err)}`, true);
    }
  };

  const handleViewLog = async () => {
    setBusyAction("log");
    try {
      const text = await api.readGameLog(game.id);
      setLogText(text);
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setBusyAction(null);
    }
  };

  const handleDelete = async () => {
    setBusyAction("delete");
    try {
      await api.deleteGame(game.id, deletePrefix);
      onGameDeleted(game.id);
      onClose();
      onNotify(`"${game.name}" dihapus dari koleksi.`);
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setBusyAction(null);
    }
  };

  return (
    <div className="fixed inset-0 z-50 bg-black/65 flex justify-end">
      <div className="w-full max-w-lg bg-[#161619] border-l border-zinc-800 h-full flex flex-col shadow-2xl">
        {/* Header */}
        <div className="px-5 py-4 border-b border-zinc-800 flex items-center justify-between">
          <div>
            <h2 className="text-sm font-semibold text-zinc-100">Atur Game</h2>
            <p className="text-xs text-zinc-400 truncate max-w-sm">
              {game.name}
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1.5 rounded-lg text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800"
            aria-label="Tutup"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Body */}
        <div className="flex-1 overflow-y-auto p-5 space-y-4">
          <div>
            <label className="block text-xs font-medium text-zinc-300 mb-1.5">
              Nama Tampilan Game
            </label>
            <input
              type="text"
              value={form.name}
              onChange={(e) => setForm({ ...form, name: e.target.value })}
              className="w-full rounded-lg bg-[#111113] border border-zinc-800 px-3 py-2 text-xs text-zinc-100 focus:outline-none focus:border-zinc-500"
            />
          </div>

          <div className="rounded-lg border border-zinc-800 bg-[#121215] p-4 space-y-3.5">
            <div className="flex items-start justify-between gap-3">
              <div>
                <h3 className="text-xs font-semibold text-zinc-100 flex flex-wrap items-center gap-1.5">
                  <Zap className="w-3.5 h-3.5 text-amber-400" />
                  <span>Boost &amp; Optimasi Performa</span>
                  {launchPreview?.scan_report.compat_summary &&
                    launchPreview.scan_report.compat_tier !== "unknown" && (
                      <span
                        className={`px-1.5 py-0.5 rounded border text-[10px] font-medium ${
                          launchPreview.scan_report.compat_tier === "legacy"
                            ? "bg-amber-950/50 border-amber-700/60 text-amber-200"
                            : "bg-emerald-950/40 border-emerald-800/60 text-emerald-300"
                        }`}
                      >
                        {launchPreview.scan_report.compat_summary}
                      </span>
                    )}
                </h3>
                {capabilities && (
                  <p className="text-[11px] text-zinc-400 mt-0.5 flex flex-wrap items-center gap-1.5">
                    <span>
                      {capabilities.gpu_name ??
                        capabilities.gpu_vendor.toUpperCase()}
                      {capabilities.gpu_vram_mb
                        ? ` (${Math.round(capabilities.gpu_vram_mb / 1024)} GB)`
                        : ""}
                    </span>
                    <span>·</span>
                    <span>{capabilities.cpu_threads} Thread</span>
                    {capabilities.has_ntsync && (
                      <>
                        <span>·</span>
                        <span className="text-emerald-400">NTSync</span>
                      </>
                    )}
                  </p>
                )}
              </div>

              <button
                type="button"
                disabled={busyAction !== null || saving}
                onClick={() => void handleAutoBoost()}
                className="px-2.5 py-1.5 rounded-md bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/40 text-[11px] font-semibold text-amber-300 flex items-center gap-1.5 shrink-0 transition disabled:opacity-50"
              >
                <Sparkles className="w-3.5 h-3.5" />
                {busyAction === "auto-boost"
                  ? "Mengoptimalkan..."
                  : "Auto-Boost PC Ini"}
              </button>
            </div>

            {launchPreview && launchPreview.warnings.length > 0 && (
              <div className="rounded-md border border-amber-900/60 bg-amber-950/20 p-2.5 space-y-1">
                {launchPreview.warnings.map((warn, idx) => (
                  <div
                    key={idx}
                    className="flex items-start gap-2 text-[11px] text-amber-200/90 leading-relaxed"
                  >
                    <AlertTriangle className="w-3.5 h-3.5 text-amber-400 shrink-0 mt-0.5" />
                    <span>{warn}</span>
                  </div>
                ))}
              </div>
            )}

            <div>
              <div className="text-xs font-medium text-zinc-300 mb-1.5">
                Profil Performa
              </div>
              <div className="grid grid-cols-3 gap-1.5">
                {[
                  {
                    id: "stock",
                    label: "Standar",
                    desc: "Default aman",
                  },
                  {
                    id: "balanced",
                    label: "Seimbang",
                    desc: "NTSync + Cache",
                  },
                  {
                    id: "ultra",
                    label: "Boost Ultra",
                    desc: "Low-Latency + Reflex",
                  },
                ].map((p) => (
                  <button
                    key={p.id}
                    type="button"
                    onClick={() => setForm({ ...form, boost_profile: p.id })}
                    className={`rounded-lg border px-2.5 py-2 text-left transition ${
                      form.boost_profile === p.id
                        ? "border-amber-500/60 bg-amber-500/10 text-zinc-100"
                        : "border-zinc-800 bg-[#111113] text-zinc-400 hover:border-zinc-700 hover:text-zinc-200"
                    }`}
                  >
                    <div className="text-xs font-semibold">{p.label}</div>
                    <div className="text-[10px] text-zinc-400 mt-0.5">
                      {p.desc}
                    </div>
                  </button>
                ))}
              </div>
            </div>

            <label className="flex items-center justify-between gap-3 py-1 cursor-pointer">
              <div>
                <div className="text-xs font-medium text-zinc-100">
                  Mode Hemat VRAM (Opsional)
                </div>
                <div className="text-[11px] text-zinc-400">
                  Opsional &mdash; biarkan nonaktif agar game mendapat 100% VRAM
                  penuh. Aktifkan hanya jika ingin membatasi VRAM yang
                  dilaporkan ke game (~3 GB pada GPU 4 GB).
                </div>
              </div>
              <input
                type="checkbox"
                checked={form.low_vram_mode}
                onChange={(e) =>
                  setForm({ ...form, low_vram_mode: e.target.checked })
                }
                className="w-4 h-4 accent-amber-400 shrink-0"
              />
            </label>

            <div className="grid grid-cols-2 gap-3 pt-1">
              <div>
                <label className="block text-xs font-medium text-zinc-300 mb-1">
                  Batas FPS (Frame Pacing)
                </label>
                <select
                  value={form.fps_limit}
                  onChange={(e) =>
                    setForm({ ...form, fps_limit: Number(e.target.value) })
                  }
                  className="w-full rounded-lg bg-[#111113] border border-zinc-800 px-2.5 py-1.5 text-xs text-zinc-200 focus:outline-none focus:border-zinc-500"
                >
                  <option value={0}>Tanpa Batas</option>
                  {fpsOptions.map((fps) => (
                    <option key={fps} value={fps}>
                      {fps === 60 ? "60 FPS (Stabil)" : `${fps} FPS`}
                    </option>
                  ))}
                </select>
              </div>

              <div>
                <label className="block text-xs font-medium text-zinc-300 mb-1 flex items-center gap-1">
                  <Cpu className="w-3 h-3 text-zinc-400" />
                  Batas Thread CPU
                </label>
                <select
                  value={form.cpu_limit}
                  onChange={(e) =>
                    setForm({ ...form, cpu_limit: Number(e.target.value) })
                  }
                  className="w-full rounded-lg bg-[#111113] border border-zinc-800 px-2.5 py-1.5 text-xs text-zinc-200 focus:outline-none focus:border-zinc-500"
                >
                  <option value={0}>Otomatis (Semua · {hostThreads}T)</option>
                  {cpuOptions.map((threads) => (
                    <option key={threads} value={threads}>
                      {threads} Thread
                      {threads === 16 && hostThreads >= 24
                        ? " (Disarankan)"
                        : ""}
                    </option>
                  ))}
                </select>
              </div>
            </div>

            <div className="pt-2 border-t border-zinc-800/80 space-y-2">
              {[
                {
                  key: "use_gamemode" as const,
                  label: "Prioritaskan Performa (GameMode)",
                  note:
                    capabilities && !capabilities.has_gamemode
                      ? "Belum terpasang di sistem (opsional)"
                      : "Fokuskan CPU & prioritas I/O saat game berjalan",
                },
                {
                  key: "use_mangohud" as const,
                  label: "Tampilkan Info FPS (MangoHud)",
                  note:
                    capabilities && !capabilities.has_mangohud
                      ? "Belum terpasang di sistem (opsional)"
                      : "Tampilkan FPS, frametime, VRAM, dan suhu GPU",
                },
                {
                  key: "use_fsr" as const,
                  label: "Tajamkan Layar Penuh (FSR)",
                  note: "Jaga ketajaman gambar saat resolusi diturunkan",
                },
              ].map((item) => (
                <label
                  key={item.key}
                  className="flex items-center justify-between gap-3 py-1 cursor-pointer"
                >
                  <div>
                    <div className="text-xs font-medium text-zinc-100">
                      {item.label}
                    </div>
                    <div className="text-[11px] text-zinc-400">{item.note}</div>
                  </div>
                  <input
                    type="checkbox"
                    checked={form[item.key]}
                    onChange={(e) =>
                      setForm({ ...form, [item.key]: e.target.checked })
                    }
                    className="w-4 h-4 accent-zinc-200 shrink-0"
                  />
                </label>
              ))}
            </div>

            <div className="pt-2.5 border-t border-zinc-800 flex items-center justify-between gap-3">
              <div>
                <div className="text-xs font-medium text-zinc-100">
                  Cache Shader Lokal
                </div>
                <div className="text-[11px] text-zinc-400">
                  {launchPreview
                    ? `Ukuran saat ini: ${formatBytes(launchPreview.shader_cache_bytes)}`
                    : "Shader disimpan per-game untuk mencegah stutter"}
                </div>
              </div>
              <button
                type="button"
                disabled={busyAction !== null}
                onClick={() => void handleClearShaderCache()}
                className="px-3 py-1.5 rounded-md bg-zinc-800 hover:bg-zinc-700 text-xs font-medium text-zinc-200 shrink-0 disabled:opacity-50"
              >
                {busyAction === "clear-cache" ? "Membersihkan..." : "Bersihkan"}
              </button>
            </div>

            <div className="pt-2.5 border-t border-zinc-800 flex items-center justify-between gap-3">
              <div>
                <div className="text-xs font-medium text-zinc-100">
                  Shortcut di Menu Aplikasi Linux
                </div>
                <div className="text-[11px] text-zinc-400">
                  {game.desktop_entry_path
                    ? "Sudah muncul di menu desktop"
                    : "Belum ditambahkan ke menu desktop"}
                </div>
              </div>
              <button
                type="button"
                disabled={busyAction !== null}
                onClick={handleToggleShortcut}
                className="px-3 py-1.5 rounded-md bg-zinc-800 hover:bg-zinc-700 text-xs font-medium text-zinc-200 flex items-center gap-1.5 shrink-0"
              >
                <MonitorUp className="w-3.5 h-3.5" />
                {game.desktop_entry_path ? "Hapus" : "Tambahkan"}
              </button>
            </div>
          </div>

          <div className="rounded-lg border border-zinc-800 bg-[#121215] p-4 space-y-3">
            <div className="flex items-center justify-between gap-2">
              <h3 className="text-xs font-semibold text-zinc-200">
                Scanner DLL Mod &amp; Runtime PE
              </h3>
              <div className="flex items-center gap-1.5">
                {launchPreview?.scan_report.compat_summary &&
                  launchPreview.scan_report.compat_tier !== "unknown" && (
                    <span
                      className={`px-1.5 py-0.5 rounded border text-[10px] font-medium ${
                        launchPreview.scan_report.compat_tier === "legacy"
                          ? "bg-amber-950/50 border-amber-700/60 text-amber-200"
                          : "bg-zinc-800 border-zinc-700 text-zinc-300"
                      }`}
                    >
                      {launchPreview.scan_report.compat_summary}
                    </span>
                  )}
                {launchPreview?.scan_report.arch && (
                  <span className="px-1.5 py-0.5 rounded bg-zinc-800 text-[10px] font-mono text-zinc-300 uppercase">
                    {launchPreview.scan_report.arch}
                  </span>
                )}
              </div>
            </div>

            <label className="flex items-center justify-between gap-3 py-0.5 cursor-pointer">
              <div>
                <div className="text-xs font-medium text-zinc-100">
                  Pasang Runtime Hilang Otomatis Saat Launch
                </div>
                <div className="text-[11px] text-zinc-400">
                  Cek PE IAT (.exe) dan pasang runtime hilang via{" "}
                  {launchPreview?.scan_report.installer_tool ??
                    "umu-run / winetricks"}{" "}
                  sebelum game jalan
                </div>
              </div>
              <input
                type="checkbox"
                checked={form.auto_install_deps}
                onChange={(e) =>
                  setForm({ ...form, auto_install_deps: e.target.checked })
                }
                className="w-4 h-4 accent-emerald-400 shrink-0"
              />
            </label>

            {launchPreview && (
              <>
                <div className="pt-2 border-t border-zinc-800 space-y-2">
                  <div className="flex items-center justify-between text-[11px]">
                    <span className="font-medium text-zinc-300">
                      Mod / Proxy DLL Terdeteksi (WINEDLLOVERRIDES)
                    </span>
                    {launchPreview.scan_report.effective_winedlloverrides && (
                      <span className="font-mono text-emerald-400 truncate max-w-[180px]">
                        {launchPreview.scan_report.effective_winedlloverrides}
                      </span>
                    )}
                  </div>

                  {(() => {
                    const dlls = launchPreview.scan_report.detected_dlls;
                    const proxyDlls = dlls.filter((d) => d.category === "proxy");
                    const localDlls = dlls.filter((d) => d.category !== "proxy");
                    const cfg = parseDllOverridesConfig(
                      form.dll_overrides_json
                    );

                    if (dlls.length === 0) {
                      return (
                        <p className="text-[11px] text-zinc-500">
                          Tidak ada proxy/mod DLL terdeteksi di folder game.
                        </p>
                      );
                    }

                    return (
                      <div className="space-y-2">
                        {proxyDlls.length > 0 && (
                          <div className="flex flex-wrap gap-1.5">
                            {proxyDlls.map((dll) => {
                              const active = isDllOverrideEnabled(cfg, dll);
                              return (
                                <button
                                  key={dll.stem}
                                  type="button"
                                  onClick={() =>
                                    setForm({
                                      ...form,
                                      dll_overrides_json: toggleDllOverrideJson(
                                        form.dll_overrides_json,
                                        dll
                                      ),
                                    })
                                  }
                                  title={`${dll.file_name} — klik untuk toggle`}
                                  className={`px-2 py-1 rounded-md border text-[11px] font-mono transition ${
                                    active
                                      ? "bg-emerald-950/40 border-emerald-700/70 text-emerald-200"
                                      : "bg-[#111113] border-zinc-800 text-zinc-400 hover:border-zinc-700"
                                  }`}
                                >
                                  {dll.stem}=n,b {active ? "✓" : "○"}
                                </button>
                              );
                            })}
                          </div>
                        )}

                        {localDlls.length > 0 && (
                          <div>
                            <button
                              type="button"
                              onClick={() =>
                                setShowLocalNonProxyDlls((v) => !v)
                              }
                              className="text-[11px] text-zinc-400 hover:text-zinc-200 underline underline-offset-2"
                            >
                              {showLocalNonProxyDlls
                                ? "Sembunyikan DLL lokal lainnya"
                                : `Lihat ${localDlls.length} DLL lokal non-sistem lainnya`}
                            </button>
                            {showLocalNonProxyDlls && (
                              <div className="flex flex-wrap gap-1.5 mt-1.5">
                                {localDlls.map((dll) => {
                                  const active = isDllOverrideEnabled(cfg, dll);
                                  return (
                                    <button
                                      key={dll.stem}
                                      type="button"
                                      onClick={() =>
                                        setForm({
                                          ...form,
                                          dll_overrides_json:
                                            toggleDllOverrideJson(
                                              form.dll_overrides_json,
                                              dll
                                            ),
                                        })
                                      }
                                      title={`${dll.file_name} — klik untuk aktifkan/matikan override`}
                                      className={`px-2 py-1 rounded-md border text-[11px] font-mono transition ${
                                        active
                                          ? "bg-emerald-950/40 border-emerald-700/70 text-emerald-200"
                                          : "bg-[#111113] border-zinc-800 text-zinc-500 hover:border-zinc-700 hover:text-zinc-300"
                                      }`}
                                    >
                                      {dll.stem}=n,b {active ? "✓" : "○"}
                                    </button>
                                  );
                                })}
                              </div>
                            )}
                          </div>
                        )}
                      </div>
                    );
                  })()}
                </div>

                {launchPreview.scan_report.required_runtimes.length > 0 && (
                  <div className="pt-2 border-t border-zinc-800 space-y-1.5">
                    <div className="flex items-center justify-between gap-2 text-[11px]">
                      <span className="font-medium text-zinc-300">
                        Kebutuhan Runtime PE IAT
                      </span>
                      {launchPreview.scan_report.missing_verbs.length > 0 && (
                        <button
                          type="button"
                          disabled={busyAction !== null}
                          onClick={() =>
                            void handleRunWinetricks(
                              launchPreview.scan_report.missing_verbs
                            )
                          }
                          className="px-2 py-0.5 rounded bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/40 text-[10px] font-semibold text-amber-300 disabled:opacity-50"
                        >
                          Pasang Semua yang Hilang
                        </button>
                      )}
                    </div>
                    <div className="space-y-1">
                      {launchPreview.scan_report.required_runtimes.map((req) => (
                        <div
                          key={req.verb}
                          className="flex items-center justify-between gap-2 text-[11px] bg-[#111113] border border-zinc-800/80 rounded-md px-2.5 py-1.5"
                        >
                          <div className="min-w-0">
                            <span className="font-medium text-zinc-200">
                              {req.label}
                            </span>{" "}
                            <span className="text-zinc-500 font-mono">
                              ({req.verb})
                            </span>
                            <div className="text-[10px] text-zinc-500 truncate">
                              {req.triggered_by.join(", ")}
                            </div>
                          </div>
                          <span
                            className={`shrink-0 text-[10px] font-medium px-1.5 py-0.5 rounded ${
                              req.installed
                                ? "bg-emerald-950/50 text-emerald-300 border border-emerald-800/60"
                                : "bg-amber-950/40 text-amber-300 border border-amber-800/60"
                            }`}
                          >
                            {req.installed ? "Terpasang" : "Belum"}
                          </span>
                        </div>
                      ))}
                    </div>
                  </div>
                )}
              </>
            )}
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
            <button
              type="button"
              onClick={handleOpenPrefix}
              className="px-3 py-2 rounded-lg bg-[#121215] hover:bg-zinc-800 border border-zinc-800 text-xs font-medium text-zinc-200 flex items-center justify-center gap-1.5 transition"
            >
              <FolderOpen className="w-3.5 h-3.5 text-zinc-400" />
              Folder Data
            </button>

            <button
              type="button"
              disabled={busyAction !== null}
              onClick={handleRefreshMetadata}
              className="px-3 py-2 rounded-lg bg-[#121215] hover:bg-zinc-800 border border-zinc-800 text-xs font-medium text-zinc-200 flex items-center justify-center gap-1.5 transition"
            >
              <RefreshCw
                className={`w-3.5 h-3.5 text-zinc-400 ${
                  busyAction === "metadata" ? "animate-spin" : ""
                }`}
              />
              Perbarui Cover
            </button>

            <button
              type="button"
              disabled={busyAction !== null}
              onClick={() => void handlePickCustomCover()}
              className="px-3 py-2 rounded-lg bg-[#121215] hover:bg-zinc-800 border border-zinc-800 text-xs font-medium text-zinc-200 flex items-center justify-center gap-1.5 transition"
            >
              <ImagePlus className="w-3.5 h-3.5 text-zinc-400" />
              Cover Lokal
            </button>
          </div>

          <div className="rounded-lg border border-zinc-800 bg-[#121215] overflow-hidden">
            <button
              type="button"
              onClick={() => setShowAdvanced((v) => !v)}
              className="w-full px-4 py-3 flex items-center justify-between text-xs font-medium text-zinc-300 hover:bg-zinc-900 transition"
            >
              <span>Opsi Lanjutan (Teknis & Troubleshooting)</span>
              <ChevronDown
                className={`w-4 h-4 transition-transform ${
                  showAdvanced ? "rotate-180" : ""
                }`}
              />
            </button>

            {showAdvanced && (
              <div className="px-4 pb-4 pt-2 border-t border-zinc-800 space-y-4">
                <div>
                  <label className="block text-xs font-medium text-zinc-300 mb-1">
                    File Game (.exe)
                  </label>
                  <div className="flex gap-2">
                    <input
                      type="text"
                      value={form.exe_path}
                      onChange={(e) =>
                        setForm({ ...form, exe_path: e.target.value })
                      }
                      className="flex-1 rounded-lg bg-[#111113] border border-zinc-800 px-3 py-1.5 text-xs text-zinc-200 focus:outline-none focus:border-zinc-500"
                    />
                    <button
                      type="button"
                      onClick={handleBrowseExe}
                      className="px-3 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-xs font-medium text-zinc-200"
                    >
                      Pilih
                    </button>
                  </div>
                </div>

                <div>
                  <label className="block text-xs font-medium text-zinc-300 mb-1">
                    Folder Kerja (Working Directory)
                  </label>
                  <div className="flex gap-2">
                    <input
                      type="text"
                      value={form.working_dir}
                      onChange={(e) =>
                        setForm({ ...form, working_dir: e.target.value })
                      }
                      className="flex-1 rounded-lg bg-[#111113] border border-zinc-800 px-3 py-1.5 text-xs text-zinc-200 focus:outline-none focus:border-zinc-500"
                    />
                    <button
                      type="button"
                      onClick={() => void handleBrowseWorkingDir()}
                      className="px-3 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-xs font-medium text-zinc-200"
                    >
                      Pilih
                    </button>
                  </div>
                </div>

                <div className="grid grid-cols-2 gap-3">
                  <div>
                    <label className="block text-xs font-medium text-zinc-300 mb-1">
                      Versi GE-Proton
                    </label>
                    <select
                      value={form.runner_id}
                      onChange={(e) =>
                        setForm({ ...form, runner_id: e.target.value })
                      }
                      className="w-full rounded-lg bg-[#111113] border border-zinc-800 px-2.5 py-1.5 text-xs text-zinc-200 focus:outline-none focus:border-zinc-500"
                    >
                      {protonRunners.map((r) => (
                        <option key={r.id} value={r.id}>
                          {r.name}
                        </option>
                      ))}
                      {!protonRunners.some((r) => r.id === form.runner_id) && (
                        <option value={form.runner_id}>{form.runner_id}</option>
                      )}
                    </select>
                  </div>

                  <div>
                    <label className="block text-xs font-medium text-zinc-300 mb-1">
                      Argumen Peluncuran
                    </label>
                    <input
                      type="text"
                      value={form.launch_args}
                      onChange={(e) =>
                        setForm({ ...form, launch_args: e.target.value })
                      }
                      placeholder="-dx11 -windowed"
                      className="w-full rounded-lg bg-[#111113] border border-zinc-800 px-3 py-1.5 text-xs text-zinc-200 focus:outline-none focus:border-zinc-500"
                    />
                  </div>
                </div>

                <div className="space-y-2 pt-1">
                  {[
                    {
                      key: "dxvk_async" as const,
                      label: "DXVK Async Shader",
                      note: "Kurangi shader stutter",
                    },
                    {
                      key: "use_esync" as const,
                      label: "Esync",
                      note: "Sinkronisasi thread Wine standar",
                    },
                    {
                      key: "use_fsync" as const,
                      label: "Fsync (Kernel Futex2)",
                      note: "Sinkronisasi modern Linux",
                    },
                    {
                      key: "use_nvapi" as const,
                      label: "NVIDIA NVAPI / DLSS",
                      note: "Aktifkan dukungan fitur GPU NVIDIA",
                    },
                  ].map((item) => (
                    <label
                      key={item.key}
                      className="flex items-center justify-between py-1 cursor-pointer"
                    >
                      <div>
                        <div className="text-xs font-medium text-zinc-200">
                          {item.label}
                        </div>
                        <div className="text-[11px] text-zinc-500">
                          {item.note}
                        </div>
                      </div>
                      <input
                        type="checkbox"
                        checked={form[item.key]}
                        onChange={(e) =>
                          setForm({ ...form, [item.key]: e.target.checked })
                        }
                        className="w-4 h-4 accent-zinc-200"
                      />
                    </label>
                  ))}
                </div>

                <div>
                  <label className="block text-xs font-medium text-zinc-300 mb-1">
                    Variabel Environment (JSON)
                  </label>
                  <textarea
                    rows={2}
                    value={form.custom_env_json}
                    onChange={(e) =>
                      setForm({ ...form, custom_env_json: e.target.value })
                    }
                    className="w-full rounded-lg bg-[#111113] border border-zinc-800 px-3 py-2 font-mono text-[11px] text-zinc-200 focus:outline-none focus:border-zinc-500"
                  />
                </div>

                <div className="grid grid-cols-2 gap-2 pt-1">
                  <button
                    type="button"
                    disabled={busyAction !== null}
                    onClick={() => void handleRunPrefixTool("winecfg")}
                    className="px-3 py-1.5 rounded-lg bg-zinc-900 hover:bg-zinc-800 border border-zinc-700 text-xs font-medium text-zinc-200 flex items-center justify-center gap-1.5 disabled:opacity-50"
                  >
                    <Wrench className="w-3.5 h-3.5 text-zinc-400" />
                    Buka Winecfg
                  </button>
                  <button
                    type="button"
                    disabled={busyAction !== null}
                    onClick={() => void handleRunPrefixTool("kill-wineserver")}
                    className="px-3 py-1.5 rounded-lg bg-zinc-900 hover:bg-zinc-800 border border-zinc-700 text-xs font-medium text-zinc-200 flex items-center justify-center gap-1.5 disabled:opacity-50"
                  >
                    <Power className="w-3.5 h-3.5 text-zinc-400" />
                    Hentikan Wineserver
                  </button>
                </div>

                <div className="pt-2 border-t border-zinc-800 space-y-2">
                  <div className="text-xs font-medium text-zinc-300 flex items-center gap-1.5">
                    <Wrench className="w-3.5 h-3.5 text-zinc-400" />
                    Pasang Komponen Windows (Winetricks)
                  </div>
                  <div className="flex flex-wrap gap-1.5">
                    {WINETRICKS_FRIENDLY.map((item) => (
                      <button
                        key={item.verb}
                        type="button"
                        disabled={busyAction !== null}
                        onClick={() => handleRunWinetricks([item.verb])}
                        className="px-2.5 py-1 rounded-md bg-zinc-900 hover:bg-zinc-800 border border-zinc-700 text-[11px] font-medium text-zinc-200 disabled:opacity-50"
                      >
                        + {item.label}
                      </button>
                    ))}
                  </div>
                  <div className="flex gap-2">
                    <input
                      type="text"
                      value={customVerb}
                      onChange={(e) => setCustomVerb(e.target.value)}
                      placeholder="Kode winetricks lain (mis. vcrun2015)"
                      className="flex-1 rounded-md bg-[#111113] border border-zinc-800 px-2.5 py-1.5 text-xs text-zinc-200 focus:outline-none focus:border-zinc-500"
                    />
                    <button
                      type="button"
                      disabled={busyAction !== null || !customVerb.trim()}
                      onClick={() => {
                        const list = customVerb
                          .trim()
                          .split(/\s+/)
                          .filter(Boolean);
                        void handleRunWinetricks(list);
                        setCustomVerb("");
                      }}
                      className="px-3 py-1.5 rounded-md bg-zinc-800 hover:bg-zinc-700 disabled:opacity-50 text-xs font-medium text-zinc-100"
                    >
                      Pasang
                    </button>
                  </div>
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                  <button
                    type="button"
                    disabled={busyAction !== null}
                    onClick={handleViewLog}
                    className="px-3 py-2 rounded-lg bg-zinc-900 hover:bg-zinc-800 border border-zinc-800 text-xs font-medium text-zinc-200 flex items-center justify-center gap-2"
                  >
                    <FileText className="w-3.5 h-3.5 text-zinc-400" />
                    Lihat Log Terakhir
                  </button>

                  <button
                    type="button"
                    onClick={() => setShowLaunchPlan((v) => !v)}
                    className="px-3 py-2 rounded-lg bg-zinc-900 hover:bg-zinc-800 border border-zinc-800 text-xs font-medium text-zinc-200 flex items-center justify-center gap-2"
                  >
                    <Terminal className="w-3.5 h-3.5 text-zinc-400" />
                    {showLaunchPlan ? "Tutup Env Aktif" : "Inspeksi Env Aktif"}
                  </button>
                </div>

                {showLaunchPlan && launchPreview && (
                  <div className="rounded-lg border border-zinc-800 bg-[#111113] p-3 space-y-2 text-[11px] font-mono text-zinc-300">
                    <div className="text-zinc-400 break-all">
                      <span className="text-zinc-500">$ </span>
                      {launchPreview.plan.program}{" "}
                      {launchPreview.plan.args.join(" ")}
                    </div>
                    {launchPreview.detected_proxy_dlls.length > 0 && (
                      <div className="text-emerald-400">
                        Proxy DLL terdeteksi:{" "}
                        {launchPreview.detected_proxy_dlls.join(", ")}
                      </div>
                    )}
                    <div className="max-h-36 overflow-y-auto space-y-0.5 text-zinc-400 border-t border-zinc-800 pt-2">
                      {Object.entries(launchPreview.plan.env).map(([k, v]) => (
                        <div key={k} className="break-all">
                          <span className="text-zinc-300">{k}</span>={v}
                        </div>
                      ))}
                    </div>
                  </div>
                )}

                {logText !== null && (
                  <pre className="rounded-lg border border-zinc-800 bg-[#111113] p-3 text-[11px] font-mono text-zinc-400 max-h-36 overflow-y-auto whitespace-pre-wrap break-all">
                    {logText}
                  </pre>
                )}
              </div>
            )}
          </div>

          <div className="rounded-lg border border-red-900/50 bg-red-950/15 p-3.5 space-y-2.5">
            <label className="flex items-center gap-2 text-xs text-red-200 cursor-pointer">
              <input
                type="checkbox"
                checked={deletePrefix}
                onChange={(e) => setDeletePrefix(e.target.checked)}
                className="accent-red-500"
              />
              Hapus juga folder ruang game & data save
            </label>
            {confirmDelete ? (
              <div className="flex gap-2">
                <button
                  type="button"
                  disabled={busyAction !== null}
                  onClick={handleDelete}
                  className="flex-1 py-2 rounded-lg bg-red-600 hover:bg-red-500 text-xs font-semibold text-white flex items-center justify-center gap-1.5 transition"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  Yakin Hapus Permanen?
                </button>
                <button
                  type="button"
                  disabled={busyAction !== null}
                  onClick={() => setConfirmDelete(false)}
                  className="px-3.5 py-2 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-xs font-medium text-zinc-200 transition"
                >
                  Batal
                </button>
              </div>
            ) : (
              <button
                type="button"
                disabled={busyAction !== null}
                onClick={() => setConfirmDelete(true)}
                className="w-full py-2 rounded-lg bg-red-950/50 hover:bg-red-900/60 border border-red-900/70 text-xs font-medium text-red-200 flex items-center justify-center gap-2 transition"
              >
                <Trash2 className="w-3.5 h-3.5" />
                Hapus Game dari Koleksi
              </button>
            )}
          </div>
        </div>

        <div className="px-5 py-3.5 border-t border-zinc-800 bg-[#121215] flex items-center justify-between gap-2">
          <div className="text-[11px] text-amber-300/90">
            {isDirty ? "Perubahan belum disimpan" : ""}
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              className="px-4 py-1.5 rounded-lg border border-zinc-700 text-xs font-medium text-zinc-300 hover:bg-zinc-800"
            >
              Tutup
            </button>
            <button
              type="button"
              disabled={saving}
              onClick={handleSave}
              className="px-4 py-1.5 rounded-lg bg-zinc-100 hover:bg-white disabled:opacity-50 text-xs font-semibold text-zinc-950 flex items-center gap-1.5"
            >
              <Save className="w-3.5 h-3.5" />
              {saving ? "Menyimpan..." : "Simpan"}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};

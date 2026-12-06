import React, { useEffect, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  ChevronDown,
  FileText,
  FolderOpen,
  MonitorUp,
  RefreshCw,
  Save,
  Trash2,
  Wrench,
  X,
} from "lucide-react";
import {
  api,
  type Game,
  type GameSettingsUpdate,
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
  const [logText, setLogText] = useState<string | null>(null);
  const [showAdvanced, setShowAdvanced] = useState(false);

  useEffect(() => {
    if (game) {
      setForm({
        id: game.id,
        name: game.name,
        exe_path: game.exe_path,
        working_dir: game.working_dir,
        runner_id: game.runner_id,
        launch_args: game.launch_args,
        use_gamemode: game.use_gamemode,
        use_mangohud: game.use_mangohud,
        use_fsr: game.use_fsr,
        dxvk_async: game.dxvk_async,
        use_esync: game.use_esync,
        use_fsync: game.use_fsync,
        use_nvapi: game.use_nvapi,
        custom_env_json: game.custom_env_json || "{}",
      });
      setLogText(null);
      setShowAdvanced(false);
    } else {
      setForm(null);
    }
  }, [game]);

  if (!game || !form) return null;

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

  const handleSave = async () => {
    try {
      JSON.parse(form.custom_env_json || "{}");
    } catch {
      onNotify("Format pengaturan tambahan (JSON) tidak valid.", true);
      return;
    }

    setSaving(true);
    try {
      const updated = await api.updateGameSettings(form);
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

          <div className="rounded-lg border border-zinc-800 bg-[#121215] p-4 space-y-3">
            <h3 className="text-xs font-semibold text-zinc-200">
              Kenyamanan & Performa
            </h3>

            {[
              {
                key: "use_gamemode" as const,
                label: "Prioritaskan Performa (GameMode)",
                note:
                  capabilities && !capabilities.has_gamemode
                    ? "Belum terpasang di sistem (opsional)"
                    : "Fokuskan CPU & performa saat game berjalan",
              },
              {
                key: "use_mangohud" as const,
                label: "Tampilkan Info FPS (MangoHud)",
                note:
                  capabilities && !capabilities.has_mangohud
                    ? "Belum terpasang di sistem (opsional)"
                    : "Tampilkan FPS, suhu, dan beban GPU di layar",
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

          <div className="grid grid-cols-2 gap-2.5">
            <button
              type="button"
              onClick={handleOpenPrefix}
              className="px-3 py-2 rounded-lg bg-[#121215] hover:bg-zinc-800 border border-zinc-800 text-xs font-medium text-zinc-200 flex items-center justify-center gap-2 transition"
            >
              <FolderOpen className="w-3.5 h-3.5 text-zinc-400" />
              Buka Folder Data
            </button>

            <button
              type="button"
              disabled={busyAction !== null}
              onClick={handleRefreshMetadata}
              className="px-3 py-2 rounded-lg bg-[#121215] hover:bg-zinc-800 border border-zinc-800 text-xs font-medium text-zinc-200 flex items-center justify-center gap-2 transition"
            >
              <RefreshCw
                className={`w-3.5 h-3.5 text-zinc-400 ${
                  busyAction === "metadata" ? "animate-spin" : ""
                }`}
              />
              Perbarui Cover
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

                <button
                  type="button"
                  disabled={busyAction !== null}
                  onClick={handleViewLog}
                  className="w-full px-3 py-2 rounded-lg bg-zinc-900 hover:bg-zinc-800 border border-zinc-800 text-xs font-medium text-zinc-200 flex items-center justify-center gap-2"
                >
                  <FileText className="w-3.5 h-3.5 text-zinc-400" />
                  Lihat Log Eksekusi Terakhir
                </button>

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
            <button
              type="button"
              disabled={busyAction !== null}
              onClick={handleDelete}
              className="w-full py-2 rounded-lg bg-red-950/50 hover:bg-red-900/60 border border-red-900/70 text-xs font-medium text-red-200 flex items-center justify-center gap-2 transition"
            >
              <Trash2 className="w-3.5 h-3.5" />
              Hapus Game dari Koleksi
            </button>
          </div>
        </div>

        <div className="px-5 py-3.5 border-t border-zinc-800 bg-[#121215] flex justify-end gap-2">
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
  );
};

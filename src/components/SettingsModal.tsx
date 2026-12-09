import React, { useEffect, useState } from "react";
import { CheckCircle2, KeyRound, Save, X, XCircle } from "lucide-react";
import { api, type AppSettings, type SystemCapabilities } from "../types/game";

interface SettingsModalProps {
  isOpen: boolean;
  settings: AppSettings;
  capabilities: SystemCapabilities | null;
  onClose: () => void;
  onSaved: (settings: AppSettings) => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

export const SettingsModal: React.FC<SettingsModalProps> = ({
  isOpen,
  settings,
  capabilities,
  onClose,
  onSaved,
  onNotify,
}) => {
  const [form, setForm] = useState<AppSettings>(settings);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setForm(settings);
  }, [settings, isOpen]);

  useEffect(() => {
    if (!isOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !saving) {
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [isOpen, saving, onClose]);

  if (!isOpen) return null;

  const handleSave = async () => {
    setSaving(true);
    try {
      const saved = await api.saveAppSettings(form);
      onSaved(saved);
      onNotify("Pengaturan disimpan.");
      onClose();
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setSaving(false);
    }
  };

  const capRows = [
    {
      label: "Kernel NTSync (/dev/ntsync)",
      ok: capabilities?.has_ntsync ?? false,
    },
    {
      label: "GameMode (optimasi CPU/GPU)",
      ok: capabilities?.has_gamemode ?? false,
    },
    {
      label: "MangoHud (penghitung FPS)",
      ok: capabilities?.has_mangohud ?? false,
    },
    {
      label: "Gamescope (micro-compositor)",
      ok: capabilities?.has_gamescope ?? false,
    },
    {
      label: "Dukungan Vulkan (vulkaninfo)",
      ok: capabilities?.has_vulkaninfo ?? false,
    },
    {
      label: "Winetricks",
      ok: capabilities?.has_winetricks ?? false,
    },
    {
      label: "UMU Bawaan Sistem",
      ok: capabilities?.has_umu_system ?? false,
    },
    {
      label: "Pembuka File ISO (udisksctl / 7z / bsdtar)",
      ok: capabilities?.has_iso_tools ?? false,
    },
  ];

  return (
    <div className="fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4">
      <div className="w-full max-w-lg rounded-xl border border-zinc-800 bg-[#161619] shadow-2xl overflow-hidden flex flex-col">
        <div className="px-5 py-4 border-b border-zinc-800 flex items-center justify-between">
          <div>
            <h2 className="text-sm font-semibold text-zinc-100">
              Pengaturan ExeForge
            </h2>
            <p className="text-xs text-zinc-400 mt-0.5">
              Preferensi default untuk game baru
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

        <div className="p-5 space-y-5 overflow-y-auto max-h-[78vh]">
          <div>
            <label className="text-xs font-medium text-zinc-200 flex items-center gap-1.5 mb-1.5">
              <KeyRound className="w-3.5 h-3.5 text-zinc-400" />
              SteamGridDB API Key (Opsional)
            </label>
            <input
              type="password"
              value={form.steamgriddb_api_key}
              onChange={(e) =>
                setForm({ ...form, steamgriddb_api_key: e.target.value })
              }
              placeholder="Kosongkan jika ingin memakai ikon asli .exe"
              className="w-full rounded-lg bg-[#111113] border border-zinc-800 px-3 py-2 text-xs text-zinc-100 focus:outline-none focus:border-zinc-500"
            />
            <p className="text-[11px] text-zinc-400 mt-1.5 leading-relaxed">
              Opsional untuk mengambil poster cover otomatis. Jika kosong atau
              offline, ExeForge mengambil ikon langsung dari file game.
            </p>
          </div>

          <div className="rounded-lg border border-zinc-800 bg-[#121215] p-4 space-y-2.5">
            <h3 className="text-xs font-semibold text-zinc-200">
              Default Game Baru
            </h3>
            {[
              {
                key: "auto_bootstrap_runners" as const,
                label: "Tawarkan pasang Proton & UMU otomatis bila belum ada",
              },
              {
                key: "auto_desktop_shortcut" as const,
                label: "Langsung buat shortcut di Menu Aplikasi Linux",
              },
              {
                key: "default_gamemode" as const,
                label: "Aktifkan GameMode secara default",
              },
              {
                key: "default_mangohud" as const,
                label: "Tampilkan info FPS (MangoHud) secara default",
              },
              {
                key: "default_fsr" as const,
                label: "Aktifkan ketajaman gambar FSR secara default",
              },
            ].map((opt) => (
              <label
                key={opt.key}
                className="flex items-center justify-between gap-3 py-1 cursor-pointer text-xs text-zinc-200"
              >
                <span>{opt.label}</span>
                <input
                  type="checkbox"
                  checked={form[opt.key]}
                  onChange={(e) =>
                    setForm({ ...form, [opt.key]: e.target.checked })
                  }
                  className="w-4 h-4 accent-zinc-200 shrink-0"
                />
              </label>
            ))}
          </div>

          <div className="rounded-lg border border-zinc-800 bg-[#121215] p-4 space-y-2">
            <h3 className="text-xs font-semibold text-zinc-200 mb-2">
              Diagnostik Sistem Linux
            </h3>
            {capabilities && (
              <div className="pb-2 mb-2 border-b border-zinc-800/80 space-y-1 text-xs">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-zinc-400">GPU Terdeteksi</span>
                  <span className="text-zinc-100 font-medium truncate">
                    {capabilities.gpu_name ?? capabilities.gpu_vendor.toUpperCase()}
                    {capabilities.gpu_vram_mb
                      ? ` · ${capabilities.gpu_vram_mb} MiB`
                      : ""}
                  </span>
                </div>
                <div className="flex items-center justify-between gap-2">
                  <span className="text-zinc-400">CPU Thread</span>
                  <span className="text-zinc-100 font-medium">
                    {capabilities.cpu_threads} Thread
                  </span>
                </div>
              </div>
            )}
            {capRows.map((row) => (
              <div
                key={row.label}
                className="flex items-center justify-between text-xs gap-2"
              >
                <span className="text-zinc-300">{row.label}</span>
                {row.ok ? (
                  <span className="text-emerald-400 flex items-center gap-1 font-medium shrink-0">
                    <CheckCircle2 className="w-3.5 h-3.5" /> Siap
                  </span>
                ) : (
                  <span className="text-zinc-500 flex items-center gap-1 shrink-0">
                    <XCircle className="w-3.5 h-3.5" /> Opsional
                  </span>
                )}
              </div>
            ))}
          </div>
        </div>

        <div className="px-5 py-3.5 border-t border-zinc-800 bg-[#121215] flex justify-end gap-2">
          <button
            type="button"
            onClick={onClose}
            className="px-4 py-1.5 rounded-lg border border-zinc-700 text-xs font-medium text-zinc-300 hover:bg-zinc-800"
          >
            Batal
          </button>
          <button
            type="button"
            disabled={saving}
            onClick={handleSave}
            className="px-4 py-1.5 rounded-lg bg-zinc-100 hover:bg-white text-xs font-semibold text-zinc-950 flex items-center gap-1.5"
          >
            <Save className="w-3.5 h-3.5" />
            {saving ? "Menyimpan..." : "Simpan"}
          </button>
        </div>
      </div>
    </div>
  );
};

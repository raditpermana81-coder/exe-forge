import React, { useRef, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  ChevronDown,
  Disc3,
  FolderOpen,
  PackagePlus,
  Upload,
} from "lucide-react";
import type { Runner } from "../types/game";
import { isTauriRuntime } from "../utils/previewMock";

interface DropZoneProps {
  runners: Runner[];
  isDraggingFile: boolean;
  mode: "installer" | "portable";
  onModeChange: (mode: "installer" | "portable") => void;
  onStartInstall: (
    filePath: string,
    mode: "installer" | "portable",
    customName: string,
    runnerId: string | null
  ) => void;
  disabled?: boolean;
}

export const DropZone: React.FC<DropZoneProps> = ({
  runners,
  isDraggingFile,
  mode,
  onModeChange,
  onStartInstall,
  disabled = false,
}) => {
  const protonRunners = runners.filter((r) => r.kind === "ge-proton");
  const defaultRunner =
    protonRunners.find((r) => r.is_default)?.id ?? protonRunners[0]?.id ?? "";

  const [customName, setCustomName] = useState("");
  const [selectedRunner, setSelectedRunner] = useState<string>(defaultRunner);
  const [showAdvancedPick, setShowAdvancedPick] = useState(false);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const activeRunnerId =
    (selectedRunner && protonRunners.some((r) => r.id === selectedRunner)
      ? selectedRunner
      : defaultRunner) || null;

  const handleBrowse = async () => {
    if (disabled) return;
    if (!isTauriRuntime()) {
      fileInputRef.current?.click();
      return;
    }
    const selected = await openDialog({
      multiple: false,
      directory: false,
      title:
        mode === "installer"
          ? "Pilih File Installer / ISO (.exe, .msi, .iso)"
          : "Pilih File Game Portable (.exe)",
      filters: [
        {
          name:
            mode === "installer"
              ? "Installer / ISO Game Windows"
              : "File Game Windows",
          extensions: mode === "installer" ? ["exe", "msi", "iso"] : ["exe"],
        },
      ],
    });
    if (typeof selected === "string" && selected.length > 0) {
      onStartInstall(selected, mode, customName.trim(), activeRunnerId);
      setCustomName("");
    }
  };

  const handleBrowserFilePicked = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (file) {
      onStartInstall(file.name, mode, customName.trim(), activeRunnerId);
      setCustomName("");
      e.target.value = "";
    }
  };

  return (
    <div
      className={`rounded-xl border transition-colors p-4 ${
        isDraggingFile
          ? "border-zinc-400 bg-zinc-900"
          : "border-zinc-800 bg-[#161619]"
      }`}
    >
      <div className="flex flex-wrap items-center justify-between gap-3 mb-3.5">
        <div className="inline-flex rounded-lg bg-[#111113] p-1 border border-zinc-800">
          <button
            type="button"
            onClick={() => onModeChange("installer")}
            className={`px-3 py-1.5 rounded-md text-xs font-medium flex items-center gap-2 transition ${
              mode === "installer"
                ? "bg-zinc-800 text-zinc-100"
                : "text-zinc-400 hover:text-zinc-200"
            }`}
          >
            <PackagePlus className="w-3.5 h-3.5" />
            Pasang Installer / ISO
          </button>
          <button
            type="button"
            onClick={() => onModeChange("portable")}
            className={`px-3 py-1.5 rounded-md text-xs font-medium flex items-center gap-2 transition ${
              mode === "portable"
                ? "bg-zinc-800 text-zinc-100"
                : "text-zinc-400 hover:text-zinc-200"
            }`}
          >
            <FolderOpen className="w-3.5 h-3.5" />
            Game Portable
          </button>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <input
            type="text"
            value={customName}
            onChange={(e) => setCustomName(e.target.value)}
            placeholder="Nama game (opsional)"
            className="bg-[#111113] border border-zinc-800 rounded-lg px-3 py-1.5 text-xs text-zinc-200 placeholder:text-zinc-500 focus:outline-none focus:border-zinc-600 w-52"
          />

          <button
            type="button"
            onClick={() => setShowAdvancedPick((v) => !v)}
            className="px-2.5 py-1.5 rounded-lg bg-[#111113] border border-zinc-800 text-xs text-zinc-400 hover:text-zinc-200 flex items-center gap-1 transition"
          >
            <span>Versi Proton</span>
            <ChevronDown
              className={`w-3.5 h-3.5 transition-transform ${
                showAdvancedPick ? "rotate-180" : ""
              }`}
            />
          </button>
        </div>
      </div>

      {showAdvancedPick && (
        <div className="mb-3 rounded-lg bg-[#111113] border border-zinc-800 px-3 py-2 flex flex-wrap items-center justify-between gap-2 text-xs">
          <span className="text-zinc-400">
            Versi compatibility layer untuk instalasi ini:
          </span>
          <select
            value={activeRunnerId ?? ""}
            onChange={(e) => setSelectedRunner(e.target.value)}
            className="bg-zinc-900 border border-zinc-700 rounded-md px-2.5 py-1 text-xs text-zinc-200 focus:outline-none focus:border-zinc-500"
          >
            {protonRunners.length === 0 ? (
              <option value="">Belum ada GE-Proton</option>
            ) : (
              protonRunners.map((r) => (
                <option key={r.id} value={r.id}>
                  {r.name} {r.is_default ? "(Default)" : ""}
                </option>
              ))
            )}
          </select>
        </div>
      )}

      <input
        ref={fileInputRef}
        type="file"
        accept={mode === "installer" ? ".exe,.msi,.iso" : ".exe"}
        onChange={handleBrowserFilePicked}
        className="hidden"
      />

      <button
        type="button"
        disabled={disabled}
        onClick={handleBrowse}
        onDragOver={(e) => e.preventDefault()}
        onDrop={(e) => {
          e.preventDefault();
          if (disabled || isTauriRuntime()) return;
          const file = e.dataTransfer.files?.[0];
          if (file) {
            const effectiveMode = file.name.toLowerCase().endsWith(".iso")
              ? "installer"
              : mode;
            onStartInstall(
              file.name,
              effectiveMode,
              customName.trim(),
              activeRunnerId
            );
            setCustomName("");
          }
        }}
        className={`w-full rounded-lg border border-dashed py-6 px-4 flex flex-col items-center justify-center gap-2 transition cursor-pointer ${
          isDraggingFile
            ? "border-zinc-400 bg-zinc-800/40"
            : "border-zinc-700 hover:border-zinc-500 hover:bg-zinc-900/60"
        } disabled:opacity-50 disabled:cursor-not-allowed`}
      >
        <div className="w-9 h-9 rounded-lg bg-zinc-800 border border-zinc-700 flex items-center justify-center text-zinc-300">
          {mode === "installer" ? (
            <Disc3 className="w-4 h-4" />
          ) : (
            <Upload className="w-4 h-4" />
          )}
        </div>
        <div className="text-sm font-medium text-zinc-100">
          {isDraggingFile
            ? "Lepaskan file di sini"
            : mode === "installer"
              ? "Tarik file .iso atau setup.exe ke sini, atau klik untuk memilih"
              : "Tarik file .exe game portable ke sini, atau klik untuk memilih"}
        </div>
        <div className="text-xs text-zinc-400 max-w-lg text-center">
          {mode === "installer"
            ? "ExeForge membuka ISO, menjalankan installer, mendeteksi file game utama, dan menyiapkan prefix secara otomatis."
            : "Membuat ruang jalan terisolasi untuk folder game yang sudah ada tanpa memindahkan file Anda."}
        </div>
      </button>

      {!isTauriRuntime() && (
        <div className="mt-3 flex flex-wrap items-center justify-between gap-2 text-xs text-zinc-500">
          <span>Demo preview:</span>
          <div className="flex flex-wrap items-center gap-2">
            {mode === "installer" && (
              <button
                type="button"
                disabled={disabled}
                onClick={() =>
                  onStartInstall(
                    "Witcher_3_GOG.iso",
                    "installer",
                    customName.trim(),
                    activeRunnerId
                  )
                }
                className="px-2.5 py-1 rounded-md bg-zinc-900 hover:bg-zinc-800 border border-zinc-800 text-xs text-zinc-300 transition"
              >
                Simulasi .iso (Witcher 3)
              </button>
            )}
            <button
              type="button"
              disabled={disabled}
              onClick={() =>
                onStartInstall(
                  mode === "installer"
                    ? "Setup_Hades_II_v1.0.exe"
                    : "Stardew_Valley.exe",
                  mode,
                  customName.trim(),
                  activeRunnerId
                )
              }
              className="px-2.5 py-1 rounded-md bg-zinc-900 hover:bg-zinc-800 border border-zinc-800 text-xs text-zinc-300 transition"
            >
              {mode === "installer"
                ? "Simulasi .exe (Hades II)"
                : "Simulasi Portable (Stardew Valley)"}
            </button>
          </div>
        </div>
      )}
    </div>
  );
};

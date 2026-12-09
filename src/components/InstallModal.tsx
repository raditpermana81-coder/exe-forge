import React, { useEffect, useRef, useState } from "react";
import {
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  FileCode2,
  Loader2,
  Terminal,
  X,
} from "lucide-react";
import {
  formatBytes,
  isDllOverrideEnabled,
  parseDllOverridesConfig,
  toggleDllOverrideJson,
  type InstallerInspection,
  type InstallLogEvent,
} from "../types/game";

interface InstallModalProps {
  isOpen: boolean;
  phase: "running" | "review" | "finalizing" | "error";
  mode: "installer" | "portable";
  sourcePath: string;
  inspection: InstallerInspection | null;
  errorMessage: string | null;
  logs: InstallLogEvent[];
  defaultDesktopShortcut: boolean;
  onFinalize: (params: {
    name: string;
    exePath: string;
    verbs: string[];
    dllOverridesJson: string;
    createDesktopShortcut: boolean;
  }) => void;
  onRetryAsPortable?: () => void;
  onClose: () => void;
}

const VERB_FRIENDLY_LABELS: Record<string, { title: string; hint: string }> = {
  vcrun2022: {
    title: "Visual C++ 2022",
    hint: "Runtime umum untuk game Windows modern",
  },
  vcrun2013: {
    title: "Visual C++ 2013",
    hint: "Dipakai game keluaran 2013–2017",
  },
  vcrun2012: {
    title: "Visual C++ 2012",
    hint: "Runtime pendukung game klasik",
  },
  vcrun2010: {
    title: "Visual C++ 2010",
    hint: "Runtime pendukung game lawas",
  },
  d3dcompiler_47: {
    title: "DirectX Shader Compiler",
    hint: "Agar efek grafis dan shader berjalan normal",
  },
  d3dcompiler_43: {
    title: "DirectX 9/11 Shader Klasik",
    hint: "Komponen grafis DirectX 9–11",
  },
  d3dx9: {
    title: "DirectX 9 Klasik",
    hint: "Dibutuhkan game DirectX 9",
  },
  dotnet48: {
    title: ".NET Framework 4.8",
    hint: "Dibutuhkan launcher atau game berbasis .NET",
  },
  mf: {
    title: "Pemutar Video Game",
    hint: "Mencegah cutscene video layar hitam",
  },
  xact: {
    title: "Audio Klasik (XACT)",
    hint: "Untuk audio game Windows lama",
  },
  physx: {
    title: "NVIDIA PhysX",
    hint: "Simulasi fisika untuk game tertentu",
  },
};

export const InstallModal: React.FC<InstallModalProps> = ({
  isOpen,
  phase,
  mode,
  sourcePath,
  inspection,
  errorMessage,
  logs,
  defaultDesktopShortcut,
  onFinalize,
  onRetryAsPortable,
  onClose,
}) => {
  const [gameName, setGameName] = useState("");
  const [selectedExe, setSelectedExe] = useState("");
  const [selectedVerbs, setSelectedVerbs] = useState<string[]>([]);
  const [dllOverridesJson, setDllOverridesJson] = useState("{}");
  const [customVerb, setCustomVerb] = useState("");
  const [createShortcut, setCreateShortcut] = useState(defaultDesktopShortcut);
  const [showOtherCandidates, setShowOtherCandidates] = useState(false);
  const [showLogs, setShowLogs] = useState(false);
  const logEndRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (inspection) {
      setGameName(inspection.suggested_name);
      setSelectedExe(inspection.candidates[0]?.path ?? "");
      setSelectedVerbs(inspection.recommended_verbs);
      setDllOverridesJson("{}");
      setCreateShortcut(defaultDesktopShortcut);
      setShowOtherCandidates(false);
    }
  }, [inspection, defaultDesktopShortcut]);

  useEffect(() => {
    if (showLogs) {
      logEndRef.current?.scrollIntoView({ behavior: "smooth" });
    }
  }, [logs, showLogs]);

  useEffect(() => {
    if (!isOpen || phase === "running" || phase === "finalizing") return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [isOpen, phase, onClose]);

  if (!isOpen) return null;

  const latestStage = logs[logs.length - 1]?.stage ?? "preparing-prefix";

  const toggleVerb = (verb: string) => {
    setSelectedVerbs((prev) =>
      prev.includes(verb) ? prev.filter((v) => v !== verb) : [...prev, verb]
    );
  };

  const handleAddCustomVerb = () => {
    const trimmed = customVerb.trim();
    if (!trimmed) return;
    if (!selectedVerbs.includes(trimmed)) {
      setSelectedVerbs((prev) => [...prev, trimmed]);
    }
    setCustomVerb("");
  };

  const isIsoSource = sourcePath.toLowerCase().endsWith(".iso");

  const stages = [
    {
      key: "preparing-prefix",
      label: isIsoSource ? "Buka ISO & Ruang" : "Siapkan Ruang",
    },
    {
      key: "running-installer",
      label: mode === "installer" ? "Proses Installer" : "Periksa File",
    },
    { key: "detecting-exe", label: "Konfirmasi Game" },
    { key: "installing-deps", label: "Selesai" },
  ];

  const activeStepIndex =
    phase === "review"
      ? 2
      : phase === "finalizing"
        ? 3
        : latestStage === "detecting-exe" || latestStage === "ready-to-finalize"
          ? 2
          : latestStage === "running-installer"
            ? 1
            : 0;

  const chosenCandidate =
    inspection?.candidates.find((c) => c.path === selectedExe) ??
    inspection?.candidates[0];

  return (
    <div className="fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4">
      <div className="w-full max-w-2xl rounded-xl border border-zinc-800 bg-[#161619] shadow-2xl overflow-hidden flex flex-col max-h-[90vh]">
        {/* Header */}
        <div className="px-5 py-4 border-b border-zinc-800 flex items-center justify-between">
          <div>
            <h2 className="text-sm font-semibold text-zinc-100">
              {mode === "installer"
                ? "Memasang Game Baru"
                : "Menyiapkan Game Portable"}
            </h2>
            <p className="text-xs text-zinc-400 truncate max-w-lg mt-0.5">
              {sourcePath}
            </p>
          </div>
          {phase !== "running" && phase !== "finalizing" && (
            <button
              type="button"
              onClick={onClose}
              className="p-1.5 rounded-lg text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800"
              aria-label="Tutup"
            >
              <X className="w-4 h-4" />
            </button>
          )}
        </div>

        {/* Stepper */}
        <div className="px-5 py-2.5 bg-[#121215] border-b border-zinc-800 grid grid-cols-4 gap-2">
          {stages.map((st, idx) => {
            const done = idx < activeStepIndex;
            const current = idx === activeStepIndex;
            return (
              <div
                key={st.key}
                className={`flex items-center gap-2 text-xs font-medium ${
                  done
                    ? "text-emerald-400"
                    : current
                      ? "text-zinc-100"
                      : "text-zinc-500"
                }`}
              >
                {done ? (
                  <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                ) : current && (phase === "running" || phase === "finalizing") ? (
                  <Loader2 className="w-3.5 h-3.5 shrink-0 animate-spin" />
                ) : (
                  <span className="w-4 h-4 rounded-full border border-current flex items-center justify-center text-[10px] shrink-0">
                    {idx + 1}
                  </span>
                )}
                <span className="truncate">{st.label}</span>
              </div>
            );
          })}
        </div>

        {/* Content */}
        <div className="p-5 overflow-y-auto space-y-4">
          {phase === "running" && (
            <div className="rounded-lg bg-[#121215] border border-zinc-800 p-4 flex items-start gap-3">
              <Loader2 className="w-4 h-4 text-zinc-300 animate-spin shrink-0 mt-0.5" />
              <div>
                <div className="text-sm font-medium text-zinc-100">
                  {latestStage === "mounting-iso"
                    ? "Membuka file .iso game..."
                    : mode === "installer"
                      ? "Menjalankan installer game..."
                      : "Memeriksa file game..."}
                </div>
                <p className="text-xs text-zinc-400 mt-1 leading-relaxed">
                  {latestStage === "mounting-iso"
                    ? "Membaca isi ISO dan mencari file installer di dalamnya."
                    : mode === "installer"
                      ? "Ikuti langkah pada jendela installer yang muncul hingga selesai. Setelah ditutup, ExeForge akan mendeteksi file game utamanya."
                      : "Menyiapkan prefix terisolasi dan memeriksa dependensi file .exe."}
                </p>
              </div>
            </div>
          )}

          {phase === "finalizing" && (
            <div className="rounded-lg bg-[#121215] border border-zinc-800 p-4 flex items-start gap-3">
              <Loader2 className="w-4 h-4 text-zinc-300 animate-spin shrink-0 mt-0.5" />
              <div>
                <div className="text-sm font-medium text-zinc-100">
                  Menyelesaikan pengaturan game...
                </div>
                <p className="text-xs text-zinc-400 mt-1">
                  Memasang komponen pendukung yang dipilih dan menyimpan ke
                  koleksi.
                </p>
              </div>
            </div>
          )}

          {phase === "error" && errorMessage && (
            <div className="rounded-lg bg-red-950/30 border border-red-900/60 p-4 text-xs text-red-200 space-y-1.5">
              <div className="font-semibold text-sm">Instalasi Gagal</div>
              <p className="leading-relaxed">{errorMessage}</p>
              <p className="text-red-300/80 pt-1">
                Pastikan UMU-Launcher & GE-Proton sudah terpasang di menu Mesin
                Game, lalu cek detail log di bawah jika perlu.
              </p>
            </div>
          )}

          {phase === "review" && inspection && (
            <div className="space-y-4">
              <div>
                <label className="block text-xs font-medium text-zinc-300 mb-1.5">
                  Nama Game
                </label>
                <input
                  type="text"
                  value={gameName}
                  onChange={(e) => setGameName(e.target.value)}
                  className="w-full rounded-lg bg-[#111113] border border-zinc-800 px-3 py-2 text-sm text-zinc-100 focus:outline-none focus:border-zinc-500"
                />
              </div>

              {inspection.compat_tier === "legacy" && (
                <div className="rounded-lg border border-amber-800/60 bg-amber-950/25 px-3.5 py-2.5 text-xs text-amber-200 leading-relaxed">
                  <span className="font-semibold">
                    {inspection.compat_summary || "Game Klasik 32-bit / DirectX 9"}
                  </span>{" "}
                  terdeteksi — ExeForge otomatis menerapkan setelan aman universal
                  (profil <span className="font-mono">Seimbang</span>, kunci{" "}
                  <span className="font-mono">60 FPS</span>, batas maksimal{" "}
                  <span className="font-mono">8 Thread</span>, tanpa NVAPI/FSR/GameMode).
                </div>
              )}

              <div className="rounded-lg border border-zinc-800 bg-[#121215] p-3.5 space-y-2.5">
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-2 text-xs font-medium text-zinc-200">
                    <FileCode2 className="w-4 h-4 text-zinc-400" />
                    File Game yang Akan Dijalankan
                  </div>
                  {inspection.candidates.length > 1 && (
                    <button
                      type="button"
                      onClick={() => setShowOtherCandidates((v) => !v)}
                      className="text-xs text-zinc-400 hover:text-zinc-200 underline underline-offset-2"
                    >
                      {showOtherCandidates
                        ? "Tutup pilihan"
                        : `Ganti file (${inspection.candidates.length} opsi)`}
                    </button>
                  )}
                </div>

                {chosenCandidate && (
                  <div className="rounded-md bg-zinc-900 border border-zinc-700 px-3 py-2 flex items-center justify-between gap-2">
                    <div className="min-w-0">
                      <div className="text-xs font-medium text-zinc-100 truncate">
                        {chosenCandidate.file_name}
                      </div>
                      <div className="text-[11px] text-zinc-400 truncate">
                        {chosenCandidate.relative_path}
                      </div>
                    </div>
                    <span className="text-[11px] text-zinc-400 shrink-0">
                      {formatBytes(chosenCandidate.size_bytes)}
                    </span>
                  </div>
                )}

                {showOtherCandidates && inspection.candidates.length > 1 && (
                  <div className="space-y-1.5 pt-1 max-h-40 overflow-y-auto pr-1">
                    {inspection.candidates.map((cand, idx) => (
                      <label
                        key={cand.path}
                        className={`flex items-start gap-2.5 p-2 rounded-md border cursor-pointer transition ${
                          selectedExe === cand.path
                            ? "border-zinc-500 bg-zinc-800/70"
                            : "border-zinc-800 bg-[#111113] hover:border-zinc-700"
                        }`}
                      >
                        <input
                          type="radio"
                          name="exe-candidate"
                          checked={selectedExe === cand.path}
                          onChange={() => setSelectedExe(cand.path)}
                          className="mt-0.5 accent-zinc-200"
                        />
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center justify-between gap-2">
                            <span className="text-xs font-medium text-zinc-100 truncate">
                              {cand.file_name}
                              {idx === 0 && (
                                <span className="ml-2 text-[10px] px-1.5 py-0.5 rounded bg-zinc-800 text-zinc-300 border border-zinc-700">
                                  Disarankan
                                </span>
                              )}
                            </span>
                            <span className="text-[11px] text-zinc-400 shrink-0">
                              {formatBytes(cand.size_bytes)}
                            </span>
                          </div>
                          <div className="text-[11px] text-zinc-500 truncate">
                            {cand.relative_path}
                          </div>
                        </div>
                      </label>
                    ))}
                  </div>
                )}
              </div>

              <div className="rounded-lg border border-zinc-800 bg-[#121215] p-3.5 space-y-2.5">
                <div className="flex items-center justify-between">
                  <span className="text-xs font-medium text-zinc-200">
                    Komponen Pendukung Tambahan
                  </span>
                  <span className="text-[11px] text-zinc-500">Opsional</span>
                </div>

                {inspection.recommended_verbs.length === 0 &&
                selectedVerbs.length === 0 ? (
                  <p className="text-xs text-zinc-400">
                    Tidak ada komponen tambahan yang wajib dipasang.
                  </p>
                ) : (
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                    {Array.from(
                      new Set([
                        ...inspection.recommended_verbs,
                        ...selectedVerbs,
                      ])
                    ).map((verb) => {
                      const active = selectedVerbs.includes(verb);
                      const friendly = VERB_FRIENDLY_LABELS[verb];
                      return (
                        <button
                          key={verb}
                          type="button"
                          onClick={() => toggleVerb(verb)}
                          className={`text-left px-3 py-2 rounded-lg border transition ${
                            active
                              ? "bg-zinc-800 border-zinc-600 text-zinc-100"
                              : "bg-[#111113] border-zinc-800 text-zinc-400"
                          }`}
                        >
                          <div className="text-xs font-medium flex items-center justify-between">
                            <span>{friendly?.title ?? verb}</span>
                            <span className="text-[11px]">
                              {active ? "Dipasang" : "Lewati"}
                            </span>
                          </div>
                          {friendly && (
                            <div className="text-[11px] text-zinc-400 mt-0.5">
                              {friendly.hint}
                            </div>
                          )}
                          {(() => {
                            const reqInfo = inspection.runtime_requirements?.find(
                              (r) => r.verb === verb
                            );
                            return reqInfo && reqInfo.triggered_by.length > 0 ? (
                              <div className="text-[10px] text-zinc-500 mt-0.5 truncate">
                                IAT: {reqInfo.triggered_by.join(", ")}
                              </div>
                            ) : null;
                          })()}
                        </button>
                      );
                    })}
                  </div>
                )}

                <div className="flex gap-2 pt-1">
                  <input
                    type="text"
                    value={customVerb}
                    onChange={(e) => setCustomVerb(e.target.value)}
                    placeholder="Tambah kode winetricks manual (opsional)"
                    className="flex-1 rounded-md bg-[#111113] border border-zinc-800 px-2.5 py-1.5 text-xs text-zinc-200 placeholder:text-zinc-500 focus:outline-none focus:border-zinc-600"
                  />
                  <button
                    type="button"
                    onClick={handleAddCustomVerb}
                    className="px-3 py-1.5 rounded-md bg-zinc-800 hover:bg-zinc-700 text-xs font-medium text-zinc-200"
                  >
                    Tambah
                  </button>
                </div>
              </div>

              {(inspection.detected_dlls?.length ?? 0) > 0 && (
                <div className="rounded-lg border border-zinc-800 bg-[#121215] p-3.5 space-y-2">
                  <div className="flex items-center justify-between">
                    <span className="text-xs font-medium text-zinc-200">
                      Scanner DLL Mod / Proxy Lokal (WINEDLLOVERRIDES)
                    </span>
                    <span className="text-[11px] text-zinc-500">
                      {inspection.arch}
                    </span>
                  </div>
                  <div className="flex flex-wrap gap-1.5">
                    {inspection.detected_dlls!.map((dll) => {
                      const cfg = parseDllOverridesConfig(dllOverridesJson);
                      const active = isDllOverrideEnabled(cfg, dll);
                      return (
                        <button
                          key={dll.stem}
                          type="button"
                          onClick={() =>
                            setDllOverridesJson((prev) =>
                              toggleDllOverrideJson(prev, dll)
                            )
                          }
                          title={`${dll.file_name} (${dll.reason})`}
                          className={`px-2.5 py-1 rounded-md border text-[11px] font-mono transition ${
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
                </div>
              )}

              <label className="flex items-center gap-2.5 text-xs text-zinc-200 cursor-pointer">
                <input
                  type="checkbox"
                  checked={createShortcut}
                  onChange={(e) => setCreateShortcut(e.target.checked)}
                  className="w-4 h-4 accent-zinc-200"
                />
                <span>Buat shortcut di Menu Aplikasi Linux</span>
              </label>
            </div>
          )}

          {/* Collapsible Technical Log */}
          <div className="rounded-lg border border-zinc-800 bg-[#111113] overflow-hidden">
            <button
              type="button"
              onClick={() => setShowLogs((v) => !v)}
              className="w-full px-3.5 py-2 flex items-center justify-between text-xs font-medium text-zinc-400 bg-[#141417] hover:text-zinc-200 transition"
            >
              <span className="flex items-center gap-2">
                <Terminal className="w-3.5 h-3.5" />
                Detail Teknis / Log Proses ({logs.length} baris)
              </span>
              {showLogs ? (
                <ChevronUp className="w-3.5 h-3.5" />
              ) : (
                <ChevronDown className="w-3.5 h-3.5" />
              )}
            </button>

            {showLogs && (
              <div className="p-3 h-40 overflow-y-auto font-mono text-[11px] text-zinc-300 space-y-1">
                {logs.length === 0 ? (
                  <div className="text-zinc-500">Menunggu catatan proses...</div>
                ) : (
                  logs.map((entry, idx) => (
                    <div key={idx} className="leading-relaxed break-all">
                      <span className="text-zinc-500">[{entry.stage}]</span>{" "}
                      <span>{entry.line}</span>
                    </div>
                  ))
                )}
                <div ref={logEndRef} />
              </div>
            )}
          </div>
        </div>

        {/* Footer */}
        {phase === "review" && (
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
              disabled={!selectedExe || !gameName.trim()}
              onClick={() =>
                onFinalize({
                  name: gameName.trim(),
                  exePath: selectedExe,
                  verbs: selectedVerbs,
                  dllOverridesJson,
                  createDesktopShortcut: createShortcut,
                })
              }
              className="px-4 py-1.5 rounded-lg bg-zinc-100 hover:bg-white disabled:opacity-50 text-xs font-semibold text-zinc-950 transition"
            >
              Tambahkan ke Koleksi
            </button>
          </div>
        )}

        {phase === "error" && (
          <div className="px-5 py-3.5 border-t border-zinc-800 bg-[#121215] flex items-center justify-end gap-2">
            {mode === "installer" &&
              sourcePath.toLowerCase().endsWith(".exe") &&
              onRetryAsPortable && (
                <button
                  type="button"
                  onClick={onRetryAsPortable}
                  className="px-4 py-1.5 rounded-lg bg-zinc-100 hover:bg-white text-xs font-semibold text-zinc-950 transition"
                >
                  Tambahkan Sebagai Game Portable
                </button>
              )}
            <button
              type="button"
              onClick={onClose}
              className="px-4 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-xs font-medium text-zinc-100"
            >
              Tutup
            </button>
          </div>
        )}
      </div>
    </div>
  );
};

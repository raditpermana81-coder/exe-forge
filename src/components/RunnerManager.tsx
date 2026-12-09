import React, { useEffect, useState } from "react";
import {
  CheckCircle2,
  Download,
  Loader2,
  RefreshCw,
  Star,
  Trash2,
  X,
} from "lucide-react";
import {
  api,
  formatBytes,
  type DownloadProgressEvent,
  type RemoteRelease,
  type Runner,
  type RunnerBootstrapStatus,
} from "../types/game";

interface RunnerManagerProps {
  isOpen: boolean;
  runners: Runner[];
  bootstrapStatus: RunnerBootstrapStatus | null;
  downloadProgress: DownloadProgressEvent | null;
  onClose: () => void;
  onRunnersChanged: () => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

export const RunnerManager: React.FC<RunnerManagerProps> = ({
  isOpen,
  runners,
  bootstrapStatus,
  downloadProgress,
  onClose,
  onRunnersChanged,
  onNotify,
}) => {
  const [tab, setTab] = useState<"ge-proton" | "umu">("ge-proton");
  const [remoteReleases, setRemoteReleases] = useState<RemoteRelease[]>([]);
  const [loadingRemote, setLoadingRemote] = useState(false);
  const [installingTag, setInstallingTag] = useState<string | null>(null);
  const [bootstrapping, setBootstrapping] = useState(false);

  const loadReleases = async (kind: "ge-proton" | "umu") => {
    setLoadingRemote(true);
    try {
      const list = await api.fetchRemoteReleases(kind);
      setRemoteReleases(list);
    } catch (err) {
      onNotify(`Gagal memuat daftar versi ${kind}: ${String(err)}`, true);
      setRemoteReleases([]);
    } finally {
      setLoadingRemote(false);
    }
  };

  useEffect(() => {
    if (isOpen) {
      void loadReleases(tab);
    }
  }, [isOpen, tab]);

  useEffect(() => {
    if (!isOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !bootstrapping && installingTag === null) {
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [isOpen, bootstrapping, installingTag, onClose]);

  if (!isOpen) return null;

  const handleBootstrap = async () => {
    setBootstrapping(true);
    try {
      await api.bootstrapRunners();
      onRunnersChanged();
      onNotify("Mesin GE-Proton & UMU siap dipakai.");
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setBootstrapping(false);
    }
  };

  const handleInstallRelease = async (rel: RemoteRelease) => {
    setInstallingTag(rel.tag_name);
    try {
      await api.installRemoteRelease(rel);
      onRunnersChanged();
      onNotify(`${rel.tag_name} berhasil dipasang.`);
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setInstallingTag(null);
    }
  };

  const handleSetDefault = async (runnerId: string) => {
    try {
      await api.setDefaultRunner(runnerId);
      onRunnersChanged();
      onNotify("Versi utama diperbarui.");
    } catch (err) {
      onNotify(String(err), true);
    }
  };

  const handleDelete = async (runnerId: string) => {
    try {
      await api.deleteRunner(runnerId);
      onRunnersChanged();
      onNotify("Runner dihapus.");
    } catch (err) {
      onNotify(String(err), true);
    }
  };

  return (
    <div className="fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4">
      <div className="w-full max-w-3xl rounded-xl border border-zinc-800 bg-[#161619] shadow-2xl overflow-hidden flex flex-col max-h-[90vh]">
        <div className="px-5 py-4 border-b border-zinc-800 flex items-center justify-between">
          <div>
            <h2 className="text-sm font-semibold text-zinc-100">
              Mesin Penggerak Game (GE-Proton & UMU)
            </h2>
            <p className="text-xs text-zinc-400 mt-0.5">
              Compatibility layer untuk menjalankan game Windows di Linux.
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

        <div className="p-5 overflow-y-auto space-y-5">
          <div className="rounded-lg border border-zinc-800 bg-[#121215] p-4 flex flex-wrap items-center justify-between gap-3">
            <div className="space-y-1 text-xs">
              <div className="font-semibold text-zinc-200">
                Status Komponen Saat Ini
              </div>
              <div className="flex flex-wrap gap-3 text-zinc-300">
                <span>
                  UMU-Launcher:{" "}
                  <strong
                    className={
                      bootstrapStatus?.has_umu
                        ? "text-emerald-400"
                        : "text-amber-400"
                    }
                  >
                    {bootstrapStatus?.has_umu ? "Siap" : "Belum Terpasang"}
                  </strong>
                </span>
                <span>
                  GE-Proton:{" "}
                  <strong
                    className={
                      bootstrapStatus?.has_proton
                        ? "text-emerald-400"
                        : "text-amber-400"
                    }
                  >
                    {bootstrapStatus?.has_proton
                      ? bootstrapStatus.default_proton?.name ?? "Siap"
                      : "Belum Terpasang"}
                  </strong>
                </span>
              </div>
            </div>

            <button
              type="button"
              disabled={bootstrapping || installingTag !== null}
              onClick={handleBootstrap}
              className="px-3.5 py-1.5 rounded-lg bg-zinc-100 hover:bg-white disabled:opacity-50 text-xs font-semibold text-zinc-950 flex items-center gap-1.5 transition"
            >
              {bootstrapping ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <Download className="w-3.5 h-3.5" />
              )}
              {bootstrapStatus?.needs_bootstrap
                ? "Pasang Otomatis"
                : "Periksa Versi Terbaru"}
            </button>
          </div>

          {downloadProgress && (
            <div className="rounded-lg border border-zinc-700 bg-[#121215] p-3.5 space-y-2">
              <div className="flex items-center justify-between text-xs">
                <span className="font-medium text-zinc-200">
                  {downloadProgress.message}
                </span>
                <span className="text-zinc-300 font-medium">
                  {downloadProgress.percent.toFixed(0)}%
                </span>
              </div>
              <div className="w-full h-1.5 rounded-full bg-zinc-900 overflow-hidden">
                <div
                  className="h-full bg-zinc-200 transition-all duration-200"
                  style={{ width: `${downloadProgress.percent}%` }}
                />
              </div>
            </div>
          )}

          <div>
            <h3 className="text-xs font-semibold text-zinc-300 mb-2">
              Sudah Terpasang ({runners.length})
            </h3>
            {runners.length === 0 ? (
              <div className="rounded-lg border border-dashed border-zinc-800 p-4 text-xs text-zinc-400 text-center">
                Belum ada komponen terpasang.
              </div>
            ) : (
              <div className="space-y-2">
                {runners.map((runner) => {
                  const isSystemRunner =
                    runner.is_managed !== undefined
                      ? !runner.is_managed
                      : runner.install_path.startsWith("/usr/") ||
                        runner.install_path.includes(
                          "/Steam/compatibilitytools.d/"
                        );
                  return (
                  <div
                    key={runner.id}
                    className="rounded-lg border border-zinc-800 bg-[#121215] px-3.5 py-2.5 flex items-center justify-between gap-3"
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <span className="text-xs font-semibold text-zinc-100">
                          {runner.name}
                        </span>
                        <span className="text-[10px] px-1.5 py-0.5 rounded bg-zinc-800 text-zinc-400 uppercase">
                          {runner.kind}
                        </span>
                        {isSystemRunner && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-zinc-900 border border-zinc-700 text-zinc-400">
                            Sistem
                          </span>
                        )}
                        {runner.is_default && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-zinc-800 border border-zinc-700 text-zinc-200 font-medium">
                            Utama
                          </span>
                        )}
                      </div>
                      <div className="text-[11px] text-zinc-500 truncate mt-0.5">
                        {runner.install_path}
                      </div>
                    </div>

                    <div className="flex items-center gap-1.5 shrink-0">
                      {!runner.is_default && (
                        <button
                          type="button"
                          onClick={() => handleSetDefault(runner.id)}
                          title="Jadikan versi utama"
                          className="p-1.5 rounded-md bg-zinc-900 hover:bg-zinc-800 border border-zinc-800 text-zinc-400 hover:text-zinc-100"
                        >
                          <Star className="w-3.5 h-3.5" />
                        </button>
                      )}
                      {!isSystemRunner && (
                        <button
                          type="button"
                          onClick={() => handleDelete(runner.id)}
                          title="Hapus versi ini"
                          className="p-1.5 rounded-md bg-zinc-900 hover:bg-red-950/60 border border-zinc-800 text-zinc-400 hover:text-red-300"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      )}
                    </div>
                  </div>
                  );
                })}
              </div>
            )}
          </div>

          <div>
            <div className="flex items-center justify-between mb-2.5">
              <div className="inline-flex rounded-lg bg-[#111113] p-1 border border-zinc-800">
                <button
                  type="button"
                  onClick={() => setTab("ge-proton")}
                  className={`px-3 py-1 rounded-md text-xs font-medium ${
                    tab === "ge-proton"
                      ? "bg-zinc-800 text-zinc-100"
                      : "text-zinc-400 hover:text-zinc-200"
                  }`}
                >
                  GE-Proton
                </button>
                <button
                  type="button"
                  onClick={() => setTab("umu")}
                  className={`px-3 py-1 rounded-md text-xs font-medium ${
                    tab === "umu"
                      ? "bg-zinc-800 text-zinc-100"
                      : "text-zinc-400 hover:text-zinc-200"
                  }`}
                >
                  UMU-Launcher
                </button>
              </div>

              <button
                type="button"
                onClick={() => void loadReleases(tab)}
                disabled={loadingRemote}
                className="text-xs text-zinc-400 hover:text-zinc-100 flex items-center gap-1.5"
              >
                <RefreshCw
                  className={`w-3.5 h-3.5 ${loadingRemote ? "animate-spin" : ""}`}
                />
                Segarkan
              </button>
            </div>

            {loadingRemote ? (
              <div className="py-8 flex items-center justify-center gap-2 text-xs text-zinc-400">
                <Loader2 className="w-4 h-4 animate-spin" />
                Memuat daftar rilis...
              </div>
            ) : (
              <div className="space-y-2 max-h-60 overflow-y-auto pr-1">
                {remoteReleases.map((rel) => {
                  const alreadyInstalled = runners.some(
                    (r) => r.name === rel.tag_name && r.kind === rel.kind
                  );
                  const isInstalling = installingTag === rel.tag_name;

                  return (
                    <div
                      key={rel.tag_name}
                      className="rounded-lg border border-zinc-800 bg-[#121215] px-3.5 py-2.5 flex items-center justify-between gap-3"
                    >
                      <div className="min-w-0">
                        <div className="text-xs font-semibold text-zinc-100">
                          {rel.tag_name}
                        </div>
                        <div className="text-[11px] text-zinc-400 truncate">
                          {rel.asset_name} · {formatBytes(rel.size_bytes)}
                        </div>
                      </div>

                      {alreadyInstalled ? (
                        <span className="px-2.5 py-1 rounded-md bg-zinc-800 text-zinc-300 text-xs font-medium flex items-center gap-1 shrink-0">
                          <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400" />
                          Terpasang
                        </span>
                      ) : (
                        <button
                          type="button"
                          disabled={installingTag !== null || bootstrapping}
                          onClick={() => void handleInstallRelease(rel)}
                          className="px-3 py-1.5 rounded-md bg-zinc-800 hover:bg-zinc-700 text-xs font-medium text-zinc-100 flex items-center gap-1.5 disabled:opacity-50 shrink-0 transition"
                        >
                          {isInstalling ? (
                            <Loader2 className="w-3.5 h-3.5 animate-spin" />
                          ) : (
                            <Download className="w-3.5 h-3.5" />
                          )}
                          {isInstalling ? "Memasang..." : "Pasang"}
                        </button>
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};

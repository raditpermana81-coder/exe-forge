import React from "react";
import { Gamepad2, Play, SlidersHorizontal, Square, Zap } from "lucide-react";
import { toAssetUrl, type Game } from "../types/game";

interface GameGridProps {
  games: Game[];
  runningIds: string[];
  boostingId?: string | null;
  onLaunch: (gameId: string) => void;
  onStop: (gameId: string) => void;
  onBoost: (gameId: string) => void;
  onOpenSettings: (game: Game) => void;
}

function formatFriendlyTime(ts: number | null): string {
  if (!ts) return "Siap dimainkan";
  const diffSec = Math.max(0, Math.floor(Date.now() / 1000) - ts);
  if (diffSec < 120) return "Dimainkan baru saja";
  if (diffSec < 3600) return `Dimainkan ${Math.floor(diffSec / 60)} menit lalu`;
  if (diffSec < 86400) return `Dimainkan ${Math.floor(diffSec / 3600)} jam lalu`;
  return `Dimainkan ${Math.floor(diffSec / 86400)} hari lalu`;
}

export const GameGrid: React.FC<GameGridProps> = ({
  games,
  runningIds,
  boostingId = null,
  onLaunch,
  onStop,
  onBoost,
  onOpenSettings,
}) => {
  if (games.length === 0) {
    return (
      <div className="rounded-xl border border-zinc-800 bg-[#161619] py-14 px-6 text-center">
        <div className="mx-auto w-11 h-11 rounded-lg bg-zinc-800 border border-zinc-700 flex items-center justify-center text-zinc-400 mb-3">
          <Gamepad2 className="w-5 h-5" />
        </div>
        <h3 className="text-sm font-semibold text-zinc-200">
          Koleksi Game Kosong
        </h3>
        <p className="text-xs text-zinc-400 max-w-md mx-auto mt-1">
          Tarik file <code>.iso</code> atau <code>.exe</code> ke area di atas
          untuk mulai memasang game pertama Anda.
        </p>
      </div>
    );
  }

  return (
    <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 gap-4">
      {games.map((game) => {
        const isRunning = runningIds.includes(game.id);
        const coverUrl = toAssetUrl(game.cover_path);
        const iconUrl = toAssetUrl(game.icon_path);

        const isUltraBoost = game.boost_profile === "ultra";
        const activeFlags = [
          isUltraBoost ? "Boost Ultra" : null,
          game.low_vram_mode ? "Hemat VRAM" : null,
          game.fps_limit > 0 ? `${game.fps_limit} FPS` : null,
          game.cpu_limit > 0 ? `${game.cpu_limit}T` : null,
          game.use_gamemode ? "GameMode" : null,
          game.use_mangohud ? "MangoHud" : null,
          game.use_fsr ? "FSR" : null,
          game.desktop_entry_path ? "Menu" : null,
        ].filter(Boolean);

        return (
          <div
            key={game.id}
            className="group rounded-xl border border-zinc-800 bg-[#161619] overflow-hidden flex flex-col transition-colors hover:border-zinc-700"
          >
            {/* Cover Artwork */}
            <div className="relative h-52 w-full bg-[#1a1a1e] overflow-hidden flex items-center justify-center border-b border-zinc-800/80">
              {coverUrl ? (
                <>
                  <img
                    src={coverUrl}
                    alt=""
                    aria-hidden="true"
                    className="absolute inset-0 w-full h-full object-cover opacity-35 blur-md scale-110"
                  />
                  <img
                    src={coverUrl}
                    alt={game.name}
                    className="relative z-10 max-h-full max-w-full object-contain"
                  />
                </>
              ) : iconUrl ? (
                <div className="flex flex-col items-center gap-2 p-6">
                  <img
                    src={iconUrl}
                    alt={game.name}
                    className="w-16 h-16 object-contain"
                  />
                </div>
              ) : (
                <Gamepad2 className="w-10 h-10 text-zinc-600" />
              )}

              <div className="absolute z-20 top-2.5 left-2.5 right-2.5 flex items-center justify-between gap-2">
                <div className="flex items-center gap-1.5 min-w-0">
                  <span className="px-2 py-0.5 rounded bg-zinc-950/80 border border-zinc-700/80 text-[10px] font-medium text-zinc-300 shrink-0">
                    {game.install_type === "portable" ? "Portable" : "Terpasang"}
                  </span>
                  {game.runner_id && (
                    <span
                      className="px-1.5 py-0.5 rounded bg-zinc-950/80 border border-zinc-700/80 text-[10px] text-zinc-400 truncate max-w-[115px]"
                      title={game.runner_id}
                    >
                      {game.runner_id}
                    </span>
                  )}
                </div>

                {isRunning && (
                  <span className="px-2 py-0.5 rounded bg-zinc-950/85 border border-emerald-700/70 text-[10px] font-medium text-emerald-400 flex items-center gap-1.5 shrink-0">
                    <span className="w-1.5 h-1.5 rounded-full bg-emerald-400" />
                    Berjalan
                  </span>
                )}
              </div>
            </div>

            {/* Body */}
            <div className="p-3.5 flex-1 flex flex-col justify-between gap-3">
              <div>
                <h3
                  className="text-sm font-semibold text-zinc-100 truncate"
                  title={game.name}
                >
                  {game.name}
                </h3>
                <p className="text-xs text-zinc-400 truncate mt-0.5">
                  {formatFriendlyTime(game.last_played_at)}
                </p>
                {activeFlags.length > 0 && (
                  <p className="text-[11px] text-zinc-500 truncate mt-2">
                    {activeFlags.join(" · ")}
                  </p>
                )}
              </div>

              <div className="flex items-center gap-2">
                {isRunning ? (
                  <button
                    type="button"
                    onClick={() => onStop(game.id)}
                    className="flex-1 py-1.5 px-3 rounded-lg bg-red-600 hover:bg-red-500 text-white text-xs font-medium flex items-center justify-center gap-1.5 transition"
                  >
                    <Square className="w-3 h-3 fill-current" />
                    Hentikan
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={() => onLaunch(game.id)}
                    className="flex-1 py-1.5 px-3 rounded-lg bg-zinc-100 hover:bg-white text-zinc-950 text-xs font-semibold flex items-center justify-center gap-1.5 transition"
                  >
                    <Play className="w-3 h-3 fill-current" />
                    Mainkan
                  </button>
                )}

                <button
                  type="button"
                  disabled={boostingId === game.id}
                  onClick={() => onBoost(game.id)}
                  title={
                    isUltraBoost
                      ? "Boost Ultra aktif (klik untuk terapkan ulang sesuai PC)"
                      : "Aktifkan Auto-Boost performa untuk game ini"
                  }
                  className={`p-1.5 rounded-lg border transition flex items-center justify-center disabled:opacity-50 ${
                    isUltraBoost
                      ? "bg-amber-500/15 border-amber-500/40 text-amber-300 hover:bg-amber-500/25"
                      : "bg-zinc-900 hover:bg-zinc-800 border-zinc-800 text-zinc-400 hover:text-amber-300"
                  }`}
                >
                  <Zap className="w-3.5 h-3.5" />
                </button>

                <button
                  type="button"
                  onClick={() => onOpenSettings(game)}
                  title="Atur game"
                  className="px-2.5 py-1.5 rounded-lg bg-zinc-900 hover:bg-zinc-800 border border-zinc-800 text-zinc-300 hover:text-zinc-100 transition flex items-center gap-1 text-xs"
                >
                  <SlidersHorizontal className="w-3.5 h-3.5" />
                  <span>Atur</span>
                </button>
              </div>
            </div>
          </div>
        );
      })}
    </div>
  );
};

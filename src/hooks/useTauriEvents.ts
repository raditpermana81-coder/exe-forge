import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import type {
  DownloadProgressEvent,
  GameStatusEvent,
  InstallLogEvent,
  PreLaunchStatusEvent,
} from "../types/game";
import { isTauriRuntime } from "../utils/runtime";

interface UseTauriEventsOptions {
  onExeDropped?: (filePath: string) => void;
  onGameStatus?: (event: GameStatusEvent) => void;
  onPreLaunchStatus?: (event: PreLaunchStatusEvent) => void;
}

export function useTauriEvents(options: UseTauriEventsOptions) {
  const [downloadProgress, setDownloadProgress] =
    useState<DownloadProgressEvent | null>(null);
  const [installLogs, setInstallLogs] = useState<InstallLogEvent[]>([]);
  const [isDraggingFile, setIsDraggingFile] = useState(false);

  const onExeDroppedRef = useRef(options.onExeDropped);
  const onGameStatusRef = useRef(options.onGameStatus);
  const onPreLaunchStatusRef = useRef(options.onPreLaunchStatus);
  onExeDroppedRef.current = options.onExeDropped;
  onGameStatusRef.current = options.onGameStatus;
  onPreLaunchStatusRef.current = options.onPreLaunchStatus;

  const clearInstallLogs = () => setInstallLogs([]);

  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];

    if (!isTauriRuntime()) {
      let releasePreview: (() => void) | undefined;
      if (import.meta.env.DEV) {
        void import("../utils/previewMock").then(({ registerPreviewListeners }) => {
          if (!active) return;
          registerPreviewListeners({
            onDownloadProgress: (ev) => {
              if (!active) return;
              setDownloadProgress(ev);
              if (ev.stage === "completed" || ev.stage === "error") {
                setTimeout(() => {
                  if (active) setDownloadProgress(null);
                }, ev.stage === "error" ? 3500 : 2200);
              }
            },
            onInstallLog: (ev) => {
              if (!active) return;
              setInstallLogs((prev) => [...prev.slice(-400), ev]);
            },
          });
          releasePreview = () => registerPreviewListeners({});
        });
      }
      return () => {
        active = false;
        releasePreview?.();
      };
    }

    const setup = async () => {
      try {
        const u1 = await listen<DownloadProgressEvent>(
          "download-progress",
          (ev) => {
            if (!active) return;
            setDownloadProgress(ev.payload);
            if (
              ev.payload.stage === "completed" ||
              ev.payload.stage === "error"
            ) {
              setTimeout(
                () => {
                  if (active) setDownloadProgress(null);
                },
                ev.payload.stage === "error" ? 3500 : 2500
              );
            }
          }
        );
        unlisteners.push(u1);

        const u2 = await listen<InstallLogEvent>("install-log", (ev) => {
          if (!active) return;
          setInstallLogs((prev) => [...prev.slice(-400), ev.payload]);
        });
        unlisteners.push(u2);

        const u3 = await listen<GameStatusEvent>("game-status", (ev) => {
          if (!active) return;
          onGameStatusRef.current?.(ev.payload);
        });
        unlisteners.push(u3);

        const uPre = await listen<PreLaunchStatusEvent>(
          "prelaunch-status",
          (ev) => {
            if (!active) return;
            onPreLaunchStatusRef.current?.(ev.payload);
          }
        );
        unlisteners.push(uPre);

        const win = getCurrentWebviewWindow();
        const u4 = await win.onDragDropEvent((event) => {
          if (!active) return;
          const payload = event.payload;
          if (payload.type === "enter" || payload.type === "over") {
            setIsDraggingFile(true);
          } else if (payload.type === "leave") {
            setIsDraggingFile(false);
          } else if (payload.type === "drop") {
            setIsDraggingFile(false);
            const exeFile = payload.paths.find((p) => {
              const low = p.toLowerCase();
              return (
                low.endsWith(".exe") ||
                low.endsWith(".msi") ||
                low.endsWith(".iso")
              );
            });
            if (exeFile) {
              setInstallLogs([]);
              onExeDroppedRef.current?.(exeFile);
            }
          }
        });
        unlisteners.push(u4);
      } catch {
        // Ignore when running outside Tauri webview (e.g., plain browser preview)
      }
    };

    void setup();

    return () => {
      active = false;
      for (const unlisten of unlisteners) {
        unlisten();
      }
    };
  }, []);

  return {
    downloadProgress,
    installLogs,
    clearInstallLogs,
    isDraggingFile,
  };
}

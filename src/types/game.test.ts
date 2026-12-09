import { afterEach, describe, expect, it } from "vitest";
import {
  formatBytes,
  isDllOverrideEnabled,
  parseDllOverridesConfig,
  toAssetUrl,
  toggleDllOverrideJson,
  type DetectedDll,
} from "./game";
import { isTauriRuntime } from "../utils/runtime";

const proxyDll: DetectedDll = {
  stem: "version",
  file_name: "version.dll",
  category: "proxy",
  default_enabled: true,
  enabled: true,
  reason: "Mod loader / proxy DLL",
};

const localDll: DetectedDll = {
  stem: "bink2w64",
  file_name: "bink2w64.dll",
  category: "local",
  default_enabled: false,
  enabled: false,
  reason: "DLL lokal non-sistem",
};

describe("parseDllOverridesConfig", () => {
  it("handles null, empty, and malformed JSON safely", () => {
    expect(parseDllOverridesConfig(null)).toEqual({ disabled: [], enabled: [] });
    expect(parseDllOverridesConfig(undefined)).toEqual({ disabled: [], enabled: [] });
    expect(parseDllOverridesConfig("   ")).toEqual({ disabled: [], enabled: [] });
    expect(parseDllOverridesConfig("{bad-json")).toEqual({ disabled: [], enabled: [] });
  });

  it("ignores non-array fields and preserves valid arrays", () => {
    expect(
      parseDllOverridesConfig(
        JSON.stringify({ disabled: "not-array", enabled: ["dinput8"] })
      )
    ).toEqual({ disabled: [], enabled: ["dinput8"] });

    expect(
      parseDllOverridesConfig(
        JSON.stringify({ disabled: ["dxgi"], enabled: ["bink2w64"] })
      )
    ).toEqual({ disabled: ["dxgi"], enabled: ["bink2w64"] });
  });
});

describe("isDllOverrideEnabled & toggleDllOverrideJson", () => {
  it("enables proxy DLLs by default and toggles them off cleanly", () => {
    expect(isDllOverrideEnabled({ disabled: [], enabled: [] }, proxyDll)).toBe(true);

    const disabledJson = toggleDllOverrideJson("{}", proxyDll);
    expect(JSON.parse(disabledJson)).toEqual({ disabled: ["version"], enabled: [] });
    expect(isDllOverrideEnabled(parseDllOverridesConfig(disabledJson), proxyDll)).toBe(
      false
    );

    const reEnabledJson = toggleDllOverrideJson(disabledJson, proxyDll);
    expect(JSON.parse(reEnabledJson)).toEqual({ disabled: [], enabled: [] });
    expect(
      isDllOverrideEnabled(parseDllOverridesConfig(reEnabledJson), proxyDll)
    ).toBe(true);
  });

  it("disables local non-proxy DLLs by default, toggles case-insensitively, and preserves others", () => {
    expect(isDllOverrideEnabled({ disabled: [], enabled: [] }, localDll)).toBe(false);

    const baseJson = JSON.stringify({ disabled: ["DXGI"], enabled: ["bink2w64"] });
    expect(
      isDllOverrideEnabled(parseDllOverridesConfig(baseJson), {
        ...localDll,
        stem: "BINK2W64",
      })
    ).toBe(true);

    const toggledOff = toggleDllOverrideJson(baseJson, {
      ...localDll,
      stem: "BINK2W64",
    });
    expect(JSON.parse(toggledOff)).toEqual({ disabled: ["DXGI"], enabled: [] });

    const toggledOn = toggleDllOverrideJson(toggledOff, localDll);
    expect(JSON.parse(toggledOn)).toEqual({
      disabled: ["DXGI"],
      enabled: ["bink2w64"],
    });
  });
});

describe("formatBytes", () => {
  it("formats zero, negative, and scaled byte units", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(-10)).toBe("0 B");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(5 * 1024 * 1024)).toBe("5.0 MB");
    expect(formatBytes(2.5 * 1024 * 1024 * 1024)).toBe("2.5 GB");
  });
});

describe("toAssetUrl & isTauriRuntime", () => {
  const originalWindow = (globalThis as { window?: unknown }).window;

  afterEach(() => {
    if (originalWindow === undefined) {
      delete (globalThis as { window?: unknown }).window;
    } else {
      (globalThis as { window?: unknown }).window = originalWindow;
    }
  });

  it("returns null for empty paths, passes through URLs, and nulls local paths outside Tauri", () => {
    expect(toAssetUrl(null)).toBeNull();
    expect(toAssetUrl(undefined)).toBeNull();
    expect(toAssetUrl("")).toBeNull();
    expect(toAssetUrl("data:image/png;base64,AAA")).toBe("data:image/png;base64,AAA");
    expect(toAssetUrl("https://example.com/cover.png")).toBe(
      "https://example.com/cover.png"
    );
    expect(toAssetUrl("/home/user/.local/share/exeforge/covers/g1.png")).toBeNull();
  });

  it("detects Tauri runtime only when window.__TAURI_INTERNALS__ is truthy", () => {
    delete (globalThis as { window?: unknown }).window;
    expect(isTauriRuntime()).toBe(false);

    (globalThis as { window?: unknown }).window = {};
    expect(isTauriRuntime()).toBe(false);

    (globalThis as { window?: unknown }).window = { __TAURI_INTERNALS__: undefined };
    expect(isTauriRuntime()).toBe(false);

    (globalThis as { window?: unknown }).window = { __TAURI_INTERNALS__: {} };
    expect(isTauriRuntime()).toBe(true);
  });
});

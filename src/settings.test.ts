import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

import {
  createOverlaySettingsSaver,
  DEFAULT_TEXT_COLORS,
  getSettings,
  patchOverlaySettings,
  saveSettings,
  updateSettings,
  type OverlayDraftPatch,
  type Settings,
} from "./settings";

function makeSettings(overrides: Partial<Settings> = {}): Settings {
  return {
    language: "en",
    overlay: {
      scale: 1,
      position: { x: 40, y: 80 },
      opacity: 0.95,
      hiddenSections: [],
      twoColumns: true,
      currencyBar: true,
      pinnedStays: true,
      strikeRemoved: true,
    },
    textColors: { ...DEFAULT_TEXT_COLORS },
    ...overrides,
  } as Settings;
}

/** Simulates the backend atomic patch_overlay_settings command under WRITE_LOCK. */
function applyBackendPatch(state: Settings, patch: OverlayDraftPatch): Settings {
  return {
    ...state,
    overlay: { ...state.overlay, ...(patch.overlay ?? {}) },
    textColors: { ...state.textColors, ...(patch.textColors ?? {}) },
  };
}

describe("createOverlaySettingsSaver", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("sends only edited fields and preserves interleaved unrelated changes without losing updates", async () => {
    let backend = makeSettings({ language: "en" });
    let ui = backend;
    const sentPatches: OverlayDraftPatch[] = [];
    let releasePatch!: () => void;

    const saver = createOverlaySettingsSaver({
      patch: async (patch) => {
        sentPatches.push(structuredClone(patch));
        await new Promise<void>((res) => {
          releasePatch = res;
        });
        // Backend acquires WRITE_LOCK after another window saved language = "fr", then merges patch.
        backend = applyBackendPatch(backend, patch);
        return structuredClone(backend);
      },
      onUpdate: (next) => {
        ui = next;
      },
    });

    // User drags scale slider (60 ms debounce) -> UI updates immediately.
    saver.schedule(ui, { overlay: { scale: 1.4 } }, 60);
    expect(ui.overlay.scale).toBe(1.4);

    // Debounce fires and IPC starts.
    await vi.advanceTimersByTimeAsync(60);
    expect(sentPatches).toEqual([{ overlay: { scale: 1.4 } }]);

    // Another window saves language = "fr" before the patch acquires the backend lock and emits settings-changed.
    backend = { ...backend, language: "fr" };
    saver.onExternal(backend);
    expect(ui.language).toBe("fr");
    expect(ui.overlay.scale).toBe(1.4); // in-flight slider draft does not jump back

    // Backend patch completes under lock: both language = "fr" and scale = 1.4 are preserved.
    releasePatch();
    await saver.flush();
    expect(backend.language).toBe("fr");
    expect(backend.overlay.scale).toBe(1.4);
    expect(backend.overlay.position).toEqual({ x: 40, y: 80 });
    expect(ui.language).toBe("fr");
    expect(ui.overlay.scale).toBe(1.4);
  });

  it("cancels pending debounced colour change when resetColors runs immediately", async () => {
    let backend = makeSettings();
    let ui = backend;
    const sentPatches: OverlayDraftPatch[] = [];

    const saver = createOverlaySettingsSaver({
      patch: async (patch) => {
        sentPatches.push(structuredClone(patch));
        backend = applyBackendPatch(backend, patch);
        return structuredClone(backend);
      },
      onUpdate: (next) => {
        ui = next;
      },
    });

    saver.schedule(ui, { textColors: { currentMods: "#123456" } }, 60);
    saver.schedule(ui, { textColors: { ...DEFAULT_TEXT_COLORS } }, 0);
    await vi.advanceTimersByTimeAsync(100);

    expect(sentPatches).toEqual([{ textColors: { ...DEFAULT_TEXT_COLORS } }]);
    expect(backend.textColors.currentMods).toBe(DEFAULT_TEXT_COLORS.currentMods);
  });

  it("serialises edits arriving while a patch is in flight without losing the newest value", async () => {
    let backend = makeSettings();
    let ui = backend;
    let releaseFirst!: () => void;
    let calls = 0;

    const saver = createOverlaySettingsSaver({
      patch: async (patch) => {
        calls++;
        if (calls === 1) {
          await new Promise<void>((res) => {
            releaseFirst = res;
          });
        }
        backend = applyBackendPatch(backend, patch);
        return structuredClone(backend);
      },
      onUpdate: (next) => {
        ui = next;
      },
    });

    saver.schedule(ui, { overlay: { opacity: 0.7 } }, 0);
    await Promise.resolve();

    saver.schedule(ui, { overlay: { opacity: 0.5 } }, 0);
    expect(ui.overlay.opacity).toBe(0.5);

    releaseFirst();
    await saver.flush();

    expect(calls).toBe(2);
    expect(backend.overlay.opacity).toBe(0.5);
    expect(ui.overlay.opacity).toBe(0.5);
  });

  it("retains unsaved patches on failure instead of silently dropping them", async () => {
    let backend = makeSettings();
    let ui = backend;
    let fail = true;

    const saver = createOverlaySettingsSaver({
      patch: async (patch) => {
        if (fail) throw new Error("disk busy");
        backend = applyBackendPatch(backend, patch);
        return structuredClone(backend);
      },
      onUpdate: (next) => {
        ui = next;
      },
    });

    saver.schedule(ui, { overlay: { scale: 1.3 } }, 60);
    await expect(saver.flush()).rejects.toThrow("disk busy");
    expect(backend.overlay.scale).toBe(1);
    expect(ui.overlay.scale).toBe(1.3);

    // An external settings-changed event still keeps the unsaved draft intact.
    backend = { ...backend, language: "fr" };
    saver.onExternal(backend);
    expect(ui.language).toBe("fr");
    expect(ui.overlay.scale).toBe(1.3);

    // Subsequent edit + flush retries both the failed scale field and the new opacity field.
    fail = false;
    saver.schedule(ui, { overlay: { opacity: 0.8 } }, 0);
    await saver.flush();

    expect(backend.language).toBe("fr");
    expect(backend.overlay.scale).toBe(1.3);
    expect(backend.overlay.opacity).toBe(0.8);
  });
});

describe("serialized settings IPC queue", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it("serialises back-to-back full saves and patches in strict call order and recovers after errors", async () => {
    const order: string[] = [];
    let releaseFirst!: () => void;
    let releaseSecond!: () => void;

    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "save_settings" && args.settings.language === "fr") {
        order.push("start:save1");
        return new Promise<void>((res) => {
          releaseFirst = () => {
            order.push("end:save1");
            res();
          };
        });
      }
      if (cmd === "save_settings" && args.settings.language === "en") {
        order.push("start:save2-fail");
        return new Promise<void>((_, rej) => {
          releaseSecond = () => {
            order.push("end:save2-fail");
            rej(new Error("rename failed"));
          };
        });
      }
      if (cmd === "patch_overlay_settings") {
        order.push("start:patch3");
        return Promise.resolve(makeSettings({ overlay: { ...makeSettings().overlay, ...args.patch.overlay } }));
      }
      return Promise.resolve();
    });

    const p1 = saveSettings(makeSettings({ language: "fr" }), makeSettings());
    const p2 = saveSettings(makeSettings({ language: "en" }), makeSettings());
    const p3 = patchOverlaySettings({ overlay: { scale: 1.5 } });

    // Only the first IPC call is dispatched while it is still running.
    await Promise.resolve();
    expect(order).toEqual(["start:save1"]);

    releaseFirst();
    await p1;
    await Promise.resolve();
    expect(order).toEqual(["start:save1", "end:save1", "start:save2-fail"]);

    releaseSecond();
    await expect(p2).rejects.toThrow("rename failed");
    const patched = await p3;
    expect(patched.overlay.scale).toBe(1.5);
    expect(order).toEqual(["start:save1", "end:save1", "start:save2-fail", "end:save2-fail", "start:patch3"]);
  });

  it("serialises two concurrent read-modify-write updates without losing either edit or self-blocking", async () => {
    let backend = makeSettings({
      itemCheck: { showScore: false, compare: true } as Settings["itemCheck"],
    });
    const events: string[] = [];
    const saveResolvers: (() => void)[] = [];

    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "get_settings") {
        events.push(`get:showScore=${backend.itemCheck.showScore},compare=${backend.itemCheck.compare}`);
        return Promise.resolve(structuredClone(backend));
      }
      if (cmd === "save_settings") {
        const next = structuredClone(args.settings) as Settings;
        events.push(`save-start:showScore=${next.itemCheck.showScore},compare=${next.itemCheck.compare}`);
        return new Promise<Settings>((res) => {
          saveResolvers.push(() => {
            backend = next;
            events.push(`save-end:showScore=${next.itemCheck.showScore},compare=${next.itemCheck.compare}`);
            res(structuredClone(backend));
          });
        });
      }
      return Promise.resolve();
    });

    // Two concurrent RMW edits start in the same tick (e.g., rapid saveScore clicks).
    const p1 = updateSettings((s) => ({ ...s, itemCheck: { ...s.itemCheck, showScore: true } }));
    const p2 = updateSettings((s) => ({ ...s, itemCheck: { ...s.itemCheck, compare: false } }));

    // Flush microtasks so the first RMW finishes get_settings and enters save_settings.
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();

    // Second RMW must NOT have called get_settings while first save_settings is still pending.
    expect(events).toEqual([
      "get:showScore=false,compare=true",
      "save-start:showScore=true,compare=true",
    ]);

    // Finish first save -> second RMW now reads the updated state (showScore=true) and saves both changes.
    saveResolvers.shift()!();
    await p1;
    await Promise.resolve();
    await Promise.resolve();
    expect(events).toEqual([
      "get:showScore=false,compare=true",
      "save-start:showScore=true,compare=true",
      "save-end:showScore=true,compare=true",
      "get:showScore=true,compare=true",
      "save-start:showScore=true,compare=false",
    ]);

    saveResolvers.shift()!();
    const finalSettings = await p2;
    expect(finalSettings.itemCheck.showScore).toBe(true);
    expect(finalSettings.itemCheck.compare).toBe(false);
    expect(backend.itemCheck.showScore).toBe(true);
    expect(backend.itemCheck.compare).toBe(false);
  });

  it("makes standalone getSettings and updateSettings wait for in-flight saves and patches", async () => {
    let backend = makeSettings({ language: "en" });
    const order: string[] = [];
    let releaseSave!: () => void;
    let releasePatch!: () => void;

    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "save_settings") {
        order.push("start:save");
        const next = structuredClone(args.settings) as Settings;
        return new Promise<void>((res) => {
          releaseSave = () => {
            backend = next;
            order.push("end:save");
            res();
          };
        });
      }
      if (cmd === "patch_overlay_settings") {
        order.push("start:patch");
        return new Promise<Settings>((res) => {
          releasePatch = () => {
            backend = applyBackendPatch(backend, args.patch);
            order.push("end:patch");
            res(structuredClone(backend));
          };
        });
      }
      if (cmd === "get_settings") {
        order.push(`get:${backend.language}:${backend.overlay.scale}`);
        return Promise.resolve(structuredClone(backend));
      }
      return Promise.resolve();
    });

    const pSave = saveSettings(makeSettings({ language: "fr" }), makeSettings());
    const pPatch = patchOverlaySettings({ overlay: { scale: 1.5 } });
    const pGet = getSettings();
    const pNoop = updateSettings(() => null);

    await Promise.resolve();
    expect(order).toEqual(["start:save"]);

    releaseSave();
    await pSave;
    await Promise.resolve();
    expect(order).toEqual(["start:save", "end:save", "start:patch"]);

    releasePatch();
    await pPatch;
    const read = await pGet;
    const noopResult = await pNoop;

    expect(read.language).toBe("fr");
    expect(read.overlay.scale).toBe(1.5);
    expect(noopResult.overlay.scale).toBe(1.5);
    // No-op updateSettings returned null -> read current state without issuing save_settings.
    expect(order).toEqual(["start:save", "end:save", "start:patch", "end:patch", "get:fr:1.5", "get:fr:1.5"]);
  });

  it("recovers the settings queue after errors in read, mutate, and write", async () => {
    let backend = makeSettings({ language: "en" });
    let failGet = true;
    let failSave = true;

    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "get_settings") {
        if (failGet) {
          failGet = false;
          return Promise.reject(new Error("read failed"));
        }
        return Promise.resolve(structuredClone(backend));
      }
      if (cmd === "save_settings") {
        if (failSave) {
          failSave = false;
          return Promise.reject(new Error("write failed"));
        }
        backend = structuredClone(args.settings);
        return Promise.resolve(structuredClone(backend));
      }
      return Promise.resolve();
    });

    const pReadFail = updateSettings((s) => ({ ...s, language: "fr" }));
    const pMutateFail = updateSettings(() => {
      throw new Error("bad transform");
    });
    const pWriteFail = updateSettings((s) => ({ ...s, language: "fr" }));
    const pRecover = updateSettings((s) => ({ ...s, language: "fr" }));
    const pFinalRead = getSettings();

    await expect(pReadFail).rejects.toThrow("read failed");
    await expect(pMutateFail).rejects.toThrow("bad transform");
    await expect(pWriteFail).rejects.toThrow("write failed");
    await expect(pRecover).resolves.toMatchObject({ language: "fr" });
    await expect(pFinalRead).resolves.toMatchObject({ language: "fr" });
    expect(backend.language).toBe("fr");
  });
});

describe("two windows saving at once over a slow shared backend", () => {
  type Window = typeof import("./settings");
  const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === "object" && !Array.isArray(v);
  /** As the backend (settings.rs, merge_changes): what changed from `base` to `next`, over `current`. */
  function mergeChanges(current: unknown, base: unknown, next: unknown): unknown {
    if (!isObject(current) || !isObject(base) || !isObject(next)) return next;
    const merged = { ...current };
    for (const [key, value] of Object.entries(next)) {
      if (JSON.stringify(base[key]) === JSON.stringify(value)) continue;
      merged[key] = key in base && key in current ? mergeChanges(current[key], base[key], value) : value;
    }
    for (const key of Object.keys(base)) if (!(key in next)) delete merged[key];
    return merged;
  }

  let backend: Settings;
  let held: (() => void)[];
  let sent: { settings: Settings; base?: Settings }[];

  /** Each window: its own settings module (own queue), as each webview has. */
  async function openWindow(): Promise<Window> {
    vi.resetModules();
    return import("./settings");
  }

  beforeEach(() => {
    invokeMock.mockReset();
    backend = makeSettings({
      itemCheck: { enabled: true, showScore: false } as Settings["itemCheck"],
      myGear: { Boots: "synthetic boots", Gloves: "synthetic gloves" },
    });
    held = [];
    sent = [];
    invokeMock.mockImplementation(async (cmd: string, args: any) => {
      if (cmd === "get_settings") return structuredClone(backend);
      if (cmd === "save_settings") {
        sent.push(structuredClone(args));
        // A slow disk: each write waits to be let through, then runs under the backend's lock.
        await new Promise<void>((r) => held.push(r));
        backend = (args.base ? mergeChanges(backend, args.base, args.settings) : structuredClone(args.settings)) as Settings;
        return structuredClone(backend);
      }
    });
  });

  async function bothWaiting(count: number) {
    for (let i = 0; i < 20 && held.length < count; i++) await Promise.resolve();
    expect(held.length).toBe(count);
  }

  it("the overlay's currency bar and the main window's gear score, saved together: both kept", async () => {
    const overlay = await openWindow();
    const main = await openWindow();
    const bar = overlay.updateSettings((fresh) => ({ ...fresh, overlay: { ...fresh.overlay, currencyBar: false } }));
    const score = main.updateSettings((fresh) => ({ ...fresh, itemCheck: { ...fresh.itemCheck, showScore: true } }));
    // Both read the same settings before either write is done.
    await bothWaiting(2);
    // Meanwhile the overlay was moved (saved by the backend alone: remember_overlay_position).
    backend = { ...backend, overlay: { ...backend.overlay, position: { x: 300, y: 40 } } };
    held.shift()!();
    await bar;
    held.shift()!();
    const result = await score;
    expect(backend.overlay.currencyBar).toBe(false);
    expect(backend.itemCheck.showScore).toBe(true);
    expect(backend.overlay.position).toEqual({ x: 300, y: 40 });
    // The window gets the settings as saved, the other window's change with its own.
    expect(result).toEqual(backend);
  });

  it("two fields of the same group, a removal and an old full save from two windows: none lost", async () => {
    const overlay = await openWindow();
    const main = await openWindow();
    const options = structuredClone(backend);
    const enabled = overlay.updateSettings((fresh) => ({ ...fresh, itemCheck: { ...fresh.itemCheck, enabled: false } }));
    const removed = main.updateSettings((fresh) => {
      const { Boots: _, ...myGear } = fresh.myGear;
      return { ...fresh, myGear, itemCheck: { ...fresh.itemCheck, showScore: true } };
    });
    // An options section that saves its whole copy, read before both changes.
    const language = main.saveSettings({ ...options, language: "fr" }, options);
    await bothWaiting(2);
    held.shift()!();
    held.shift()!();
    await Promise.all([enabled, removed]);
    await bothWaiting(1);
    held.shift()!();
    await language;
    expect(backend.itemCheck).toEqual({ enabled: false, showScore: true });
    expect(backend.myGear).toEqual({ Gloves: "synthetic gloves" });
    expect(backend.language).toBe("fr");
    // Each window sent what it read with what it wants: only the difference is applied.
    expect(sent.every((s) => s.base)).toBe(true);
  });
});

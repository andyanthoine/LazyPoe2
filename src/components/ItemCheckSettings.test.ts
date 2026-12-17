// Quick changes in the item check options: the real panel's save functions and the real settings
// queue, against a backend whose first write is held back (as a slow disk).
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DEFAULT_SKIP, UNIQUE_TYPE } from "../item/item-rules";
import type { Settings } from "../settings";
import { findAll, mount, settle, textOf, type FakeNode } from "../test-mount";
import source from "./ItemCheckSettings.vue?raw";

const host = vi.hoisted(() => ({
  invoke: (_cmd: string, _args?: any): Promise<unknown> => Promise.resolve(undefined),
  listeners: new Map<string, (e: { payload: unknown }) => unknown>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: (cmd: string, args?: unknown) => host.invoke(cmd, args) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (event: string, fn: (e: { payload: unknown }) => unknown) => {
    host.listeners.set(event, fn);
    return Promise.resolve(() => host.listeners.delete(event));
  },
}));
vi.mock("./TierMarks.vue", async () => {
  const { defineComponent, h } = await import("vue");
  return { default: defineComponent({ setup: () => () => h("tier-marks") }) };
});

const initial = {
  language: "en",
  itemCheck: { enabled: true, showScore: false },
  mapCheck: {
    active: 0,
    profiles: [
      { name: "Build A", brick: [], danger: [], wanted: [], items: { mode: "global", rules: [] } },
      { name: "Build B", brick: [], danger: [], wanted: [] },
    ],
  },
  overlay: { currencyBar: true },
  myGear: {},
} as unknown as Settings;

describe("item check options saved quickly one after another", () => {
  let backend: Settings;
  let release: () => void;
  let state: Record<string, any>;
  let unmount: () => void;
  let component: object;

  beforeEach(async () => {
    vi.resetModules();
    backend = structuredClone(initial);
    let first = true;
    const held = new Promise<void>((r) => (release = r));
    host.invoke = async (cmd, args) => {
      if (cmd === "get_settings") return structuredClone(backend);
      if (cmd === "save_settings") {
        if (first) {
          first = false;
          await held;
        }
        // As Tauri's IPC: sent as JSON.
        backend = JSON.parse(JSON.stringify(args.settings));
        // As the backend: every window hears of the saved settings.
        host.listeners.get("settings-changed")?.({ payload: structuredClone(backend) });
        // And answers with the settings as saved.
        return structuredClone(backend);
      }
      return undefined;
    };
    ({ default: component } = await import("./ItemCheckSettings.vue"));
    ({ state, unmount } = mount(component));
    await settle();
    expect(state.settings.itemCheck.showScore).toBe(false);
  });

  afterEach(() => unmount());

  /** From now on, the second save is held back too (another slow write), until `resume()`. */
  function holdSecondSave() {
    const write = host.invoke;
    let saves = 0;
    let resume!: () => void;
    const held = new Promise<void>((r) => (resume = r));
    host.invoke = async (cmd, args) => {
      if (cmd === "save_settings" && ++saves === 2) await held;
      return write(cmd, args);
    };
    return resume;
  }

  it("turning the item check off right after the gear score on keeps both", async () => {
    const score = state.saveScore({ showScore: true });
    await settle(1);
    const enabled = state.saveEnabled(false);
    release();
    await Promise.all([score, enabled]);
    expect(backend.itemCheck).toEqual({ enabled: false, showScore: true });
    expect(state.settings.itemCheck).toEqual({ enabled: false, showScore: true });
  });

  it("gear score, another profile and its rule mode at once: all kept, in the right profile", async () => {
    const saves = [state.saveScore({ showScore: true }), state.pick(1), state.setMode("perType")];
    release();
    await Promise.all(saves);
    expect(backend.itemCheck.showScore).toBe(true);
    expect(backend.mapCheck.active).toBe(1);
    expect(backend.mapCheck.profiles[1].items).toEqual({ mode: "perType", rules: [] });
    expect(backend.mapCheck.profiles[0].items).toEqual({ mode: "global", rules: [] });
  });

  it("two item types ticked quickly: both changes kept", async () => {
    state.toggleSkip("scoreSkip", UNIQUE_TYPE);
    state.toggleSkip("scoreSkip", "Helmets");
    release();
    await settle();
    expect(backend.itemCheck.scoreSkip).toEqual([...DEFAULT_SKIP.filter((t) => t !== UNIQUE_TYPE), "Helmets"]);
  });

  it("a change another window saved meanwhile is kept", async () => {
    const score = state.saveScore({ showScore: true });
    // Saved by the overlay while this panel's save waits; this panel's copy doesn't have it yet.
    backend = { ...backend, overlay: { ...backend.overlay, currencyBar: false } };
    const mode = state.setMode("exceptions");
    const picked = state.pick(1);
    release();
    await Promise.all([score, mode, picked]);
    expect(backend.overlay.currencyBar).toBe(false);
    expect(backend.itemCheck.showScore).toBe(true);
    expect(backend.mapCheck.profiles[0].items!.mode).toBe("exceptions");
    expect(backend.mapCheck.active).toBe(1);
  });

  it("gear score on, then the item check off and another rule mode while it saves: all kept", async () => {
    const score = state.saveScore({ showScore: true });
    await settle(1);
    const enabled = state.saveEnabled(false);
    const mode = state.setMode("perType");
    release();
    await Promise.all([score, enabled, mode]);
    expect(backend.itemCheck).toEqual({ showScore: true, enabled: false });
    expect(backend.mapCheck.profiles[0].items!.mode).toBe("perType");
  });

  it("three item types ticked while the second save waits: none lost, all shown meanwhile", async () => {
    const resume = holdSecondSave();
    state.toggleSkip("scoreSkip", "Boots");
    await settle(1);
    state.toggleSkip("scoreSkip", "Helmets");
    release();
    await settle();
    // The first save's answer came: the second change, still being saved, stays shown.
    expect(state.settings.itemCheck.scoreSkip).toEqual([...DEFAULT_SKIP, "Boots", "Helmets"]);
    state.toggleSkip("scoreSkip", "Gloves");
    resume();
    await settle();
    expect(backend.itemCheck.scoreSkip).toEqual([...DEFAULT_SKIP, "Boots", "Helmets", "Gloves"]);
    expect(state.settings.itemCheck.scoreSkip).toEqual(backend.itemCheck.scoreSkip);
  });

  it("the same item type clicked twice while its save waits: back as it was", async () => {
    const resume = holdSecondSave();
    state.toggleSkip("scoreSkip", "Boots");
    await settle(1);
    state.toggleSkip("scoreSkip", "Helmets");
    release();
    await settle();
    state.toggleSkip("scoreSkip", "Helmets");
    resume();
    await settle();
    expect(backend.itemCheck.scoreSkip).toEqual([...DEFAULT_SKIP, "Boots"]);
    expect(state.settings.itemCheck.scoreSkip).toEqual([...DEFAULT_SKIP, "Boots"]);
  });

  /** Saved gear, as heard from the backend (another window saved it). */
  function gearSaved(gear: Record<string, string>) {
    backend.myGear = gear;
    host.listeners.get("settings-changed")?.({ payload: structuredClone(backend) });
  }

  it("a refused removal shows the saved item again, keeps a change still waiting and says why", async () => {
    release();
    gearSaved({ Boots: "synthetic boots" });
    const write = host.invoke;
    let saves = 0;
    let refuse!: () => void;
    let resume!: () => void;
    const refused = new Promise<void>((r) => (refuse = r));
    const held = new Promise<void>((r) => (resume = r));
    host.invoke = async (cmd, args) => {
      if (cmd === "save_settings" && ++saves === 1) {
        await refused;
        throw new Error("disk write denied");
      }
      if (cmd === "save_settings") await held;
      return write(cmd, args);
    };
    const removal = state.removeGear("Boots");
    const tick = state.toggleSkip("scoreSkip", "Helmets");
    expect(state.settings.myGear).toEqual({});
    refuse();
    await expect(removal).rejects.toThrow("disk write denied");
    // Still saved: shown again, with the change still waiting.
    expect(state.settings.myGear).toEqual({ Boots: "synthetic boots" });
    expect(state.settings.itemCheck.scoreSkip).toEqual([...DEFAULT_SKIP, "Helmets"]);
    expect(state.saveError).toBe("disk write denied");
    resume();
    await tick;
    expect(backend.myGear).toEqual({ Boots: "synthetic boots" });
    expect(backend.itemCheck.scoreSkip).toEqual([...DEFAULT_SKIP, "Helmets"]);
    expect(state.settings).toEqual(backend);
    expect(state.saveError).toBe("");
  });

  it("a removal clicked twice while the disk refuses both: the item stays shown and saved", async () => {
    release();
    gearSaved({ Boots: "synthetic boots", Gloves: "synthetic gloves" });
    const write = host.invoke;
    host.invoke = async (cmd, args) => {
      if (cmd === "save_settings") throw new Error("disk write denied");
      return write(cmd, args);
    };
    const clicks = [state.removeGear("Boots"), state.removeGear("Boots")];
    expect(state.settings.myGear).toEqual({ Gloves: "synthetic gloves" });
    const results = await Promise.allSettled(clicks);
    expect(results.map((r) => r.status)).toEqual(["rejected", "rejected"]);
    expect(state.settings.myGear).toEqual({ Boots: "synthetic boots", Gloves: "synthetic gloves" });
    expect(backend.myGear).toEqual({ Boots: "synthetic boots", Gloves: "synthetic gloves" });
  });

  it("in the panel: a refused removal is shown, not thrown (no unhandled rejection)", async () => {
    unmount();
    // Item check off: the panel's rule list (v-model, DOM only) isn't rendered; the saved gear is.
    backend.itemCheck = { ...backend.itemCheck, enabled: false };
    let root: FakeNode;
    // test-mount compiles the template as plain JavaScript: its TypeScript casts left out.
    ({ root, state, unmount } = mount(component, source.replace(/ as (HTML\w+|ListingLook|const)\b/g, "")));
    release();
    await settle();
    gearSaved({ Boots: "synthetic boots" });
    await settle();
    const write = host.invoke;
    host.invoke = async (cmd, args) => {
      if (cmd === "save_settings") throw new Error("disk write denied");
      return write(cmd, args);
    };
    const forget = () => findAll(root, (n) => n.tag === "button" && n.props.title === "Forget this item (save another one from the overlay)");
    expect(forget()).toHaveLength(1);
    // As Vue calls a click handler: whatever it returns is left alone here.
    forget()[0].props.onClick();
    await settle();
    expect(forget()).toHaveLength(1);
    expect(textOf(root)).toContain("Not saved: disk write denied");
  });

  it("three verdict levels renamed while the second save waits: every name kept", async () => {
    const resume = holdSecondSave();
    state.setLevel(0, { label: "Poor" });
    await settle(1);
    state.setLevel(1, { label: "Fine" });
    release();
    await settle();
    state.setLevel(2, { label: "Great" });
    resume();
    await settle();
    expect(backend.itemCheck.levels!.map((l) => l.label)).toEqual(["Poor", "Fine", "Great"]);
    expect(backend.itemCheck.levels![1]).toMatchObject({ min: 300, max: 420 });
  });
});

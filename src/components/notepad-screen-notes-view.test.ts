// @vitest-environment view
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { defineComponent, h, nextTick, type Component } from "vue";
import { click, createViewApp, enter, ViewNode } from "./view-nodes";
import type { Settings } from "../settings";

const state = vi.hoisted(() => {
  const listeners = new Map<string, (event: { payload?: unknown }) => void>();
  const styles = new WeakMap<object, Record<string, string>>();
  vi.stubGlobal("window", { addEventListener() {}, removeEventListener() {}, clearInterval() {}, devicePixelRatio: 1, innerWidth: 320, innerHeight: 180 });
  vi.stubGlobal("localStorage", { getItem: () => null, setItem() {}, removeItem() {} });
  return {
    listeners,
    styles,
    invoke: vi.fn(),
  };
});

vi.mock("@tauri-apps/api/core", () => ({ invoke: state.invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (name: string, fn: (event: { payload?: unknown }) => void) => {
    state.listeners.set(name, fn);
    return () => { state.listeners.delete(name); };
  },
}));
vi.mock("@tauri-apps/api/app", () => ({ getVersion: async () => "0.0.0" }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: async () => {} }));

const TitleBarStub = defineComponent({
  props: { backOpen: Boolean, optionsOpen: Boolean, helpOpen: Boolean, playedPending: Boolean },
  emits: ["back", "closing", "abandonPlayed", "pinned", "toggleOptions", "toggleHelp"],
  render() {
    return this.backOpen
      ? h("button", { class: "back", onClick: () => this.$emit("back") }, "Back")
      : h("div", { class: "titlebar" });
  },
});
const empty = vi.hoisted(() => () => ({ default: { render: () => null } }));
vi.mock("./TitleBar.vue", () => ({ default: TitleBarStub }));
vi.mock("./HelpGuide.vue", empty);
vi.mock("./WhatsNew.vue", empty);
vi.mock("./SpanishNote.vue", empty);
vi.mock("./CrashDialog.vue", empty);
vi.mock("./DonateBar.vue", empty);
vi.mock("./GggNotice.vue", empty);
vi.mock("./OptionsPanel.vue", empty);
vi.mock("./HelpPage.vue", empty);
vi.mock("./WealthPanel.vue", empty);

beforeAll(() => {
  vi.stubGlobal("Document", class {});
  vi.stubGlobal("ShadowRoot", class {});
  vi.stubGlobal("document", { activeElement: null, documentElement: { dataset: {}, style: { setProperty() {} }, classList: { toggle() {} } } });
  Object.defineProperties(ViewNode.prototype, {
    style: {
      configurable: true,
      get() {
        let s = state.styles.get(this);
        if (!s) { s = {}; state.styles.set(this, s); }
        return s;
      },
    },
    focus: { configurable: true, value() {} },
    scrollIntoView: { configurable: true, value() {} },
    setPointerCapture: { configurable: true, value() {} },
    querySelector: { configurable: true, value() { return null; } },
  });
});

afterAll(() => {
  delete (ViewNode.prototype as unknown as Record<string, unknown>).style;
  delete (ViewNode.prototype as unknown as Record<string, unknown>).focus;
  delete (ViewNode.prototype as unknown as Record<string, unknown>).scrollIntoView;
  delete (ViewNode.prototype as unknown as Record<string, unknown>).setPointerCapture;
  delete (ViewNode.prototype as unknown as Record<string, unknown>).querySelector;
  vi.unstubAllGlobals();
});

const { default: MainView } = await import("../views/MainView.vue");
const { default: NotepadPanel } = await import("./NotepadPanel.vue");
const { default: NoteView } = await import("../views/NoteView.vue");
const { language } = await import("../i18n");

const flush = async () => {
  for (let i = 0; i < 6; i++) await new Promise((resolve) => setTimeout(resolve, 0));
};

function makeSettings(notepad = ["first note", "second note"]): Settings {
  return {
    language: "en",
    checkUpdates: false,
    overlay: {},
    prices: { enabled: false, league: "Standard", units: ["exalted"] },
    notepad,
    noteDetails: [],
  } as unknown as Settings;
}

beforeEach(() => {
  language.value = "en";
  state.listeners.clear();
  state.invoke.mockReset();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("MainView and NotepadPanel regressions", () => {
  it("opens a blank draft after double-clicking screen note #0, closing Notepad, and reopening via the Notepad button", async () => {
    const current = makeSettings(["first note", "second note"]);
    state.invoke.mockImplementation(async (command: string) => {
      if (command === "get_settings") return current;
      if (command === "supporter_status") return true;
      return null;
    });

    const root = new ViewNode("root");
    const app = createViewApp(MainView as unknown as Component);
    app.mount(root);
    await flush();

    // Double-click screen note #0: backend emits "open-notepad" with payload 0.
    const openNotepad = state.listeners.get("open-notepad")!;
    expect(openNotepad).toBeTypeOf("function");
    openNotepad({ payload: 0 });
    await flush();

    const textareaBefore = root.all("textarea")[0]!;
    expect(textareaBefore.value).toBe("first note");
    expect(root.all("label").some((l) => l.text.includes("Edit text"))).toBe(true);

    // Leave Notepad via TitleBar's Back button.
    await click(root.all("button", "back")[0]!);
    await flush();
    expect(root.all("section", "notepad")).toHaveLength(0);

    // Reopen Notepad via the Notepad button (no payload): must open a blank draft, not note #0.
    const notepadButton = root.all("button", "wealth-access").find((b) => b.text.includes("Notepad"))!;
    await click(notepadButton);
    await flush();

    const textareaAfter = root.all("textarea")[0]!;
    expect(textareaAfter.value).toBe("");
    expect(root.all("label").some((l) => l.text.includes("New text"))).toBe(true);

    // Double-click note #0 again, close by opening Options, then reopen with invalid payload: still blank.
    openNotepad({ payload: 0 });
    await flush();
    expect(root.all("textarea")[0]!.value).toBe("first note");

    state.listeners.get("open-options")!({ payload: null });
    await flush();
    expect(root.all("section", "notepad")).toHaveLength(0);

    openNotepad({ payload: -1 });
    await flush();
    expect(root.all("textarea")[0]!.value).toBe("");
    expect(root.all("label").some((l) => l.text.includes("New text"))).toBe(true);

    app.unmount();
  });

  it("clamps saved note appearance fields via normalizeNoteAppearance", async () => {
    let settings = makeSettings(["only note"]);
    const savedPayloads: Partial<Settings>[] = [];
    state.invoke.mockImplementation(async (command: string, args: { changes?: Partial<Settings> }) => {
      if (command === "save_settings" && args?.changes) {
        savedPayloads.push(args.changes);
        settings = { ...settings, ...args.changes };
        return settings;
      }
      return null;
    });

    const root = new ViewNode("root");
    const app = createViewApp(NotepadPanel as unknown as Component, { settings });
    app.mount(root);
    await flush();

    const savedRow = root.all("li")[0]!;
    const numberInputs = savedRow.all("input").filter((i) => i.props.type === "number");
    // Order in saved row: Background opacity, Font size, Width, Height.
    expect(numberInputs).toHaveLength(4);
    const [opacityInput, sizeInput, widthInput, heightInput] = numberInputs;

    const lastSaved = () => savedPayloads[savedPayloads.length - 1]!;

    await enter(opacityInput!, "5");
    await flush();
    expect(lastSaved().noteDetails![0]!.appearance.background).toBe(1);

    await enter(sizeInput!, "-10");
    await flush();
    expect(lastSaved().noteDetails![0]!.appearance.size).toBe(12);

    await enter(widthInput!, "0");
    await flush();
    expect(lastSaved().noteDetails![0]!.appearance.width).toBe(160);

    await enter(heightInput!, "9999");
    await flush();
    expect(lastSaved().noteDetails![0]!.appearance.height).toBe(1200);

    app.unmount();
  });
});

describe("NoteView lock cancellation", () => {
  it("cancels pending drag and resize frames and clears motion state when read_note locks or unmounts", async () => {
    vi.useFakeTimers();
    let nextFrame = 1;
    const queued = new Map<number, FrameRequestCallback>();
    const cancelled: number[] = [];
    vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => {
      const id = nextFrame++;
      queued.set(id, cb);
      return id;
    });
    vi.stubGlobal("cancelAnimationFrame", (id: number) => {
      cancelled.push(id);
      queued.delete(id);
    });

    let unlocked = true;
    const notePayload = () => ({
      text: "pinned",
      unlocked,
      details: {
        mode: "text",
        lines: [],
        title: "",
        showTitle: false,
        appearance: { pinned: true, font: "sans-serif", size: 20, color: "#e8e2d0", background: 0.8, x: 100, y: 100, width: 320, height: 180 },
      },
    });
    state.invoke.mockImplementation(async (command: string) => (command === "read_note" ? notePayload() : null));

    const root = new ViewNode("root");
    const app = createViewApp(NoteView as unknown as Component);
    app.mount(root);
    await Promise.resolve();
    await Promise.resolve();
    await nextTick();

    const section = root.all("section")[0]!;
    const pointer = (x: number, y: number) => ({ button: 0, pointerId: 1, screenX: x, screenY: y, currentTarget: section });

    // Start a drag and queue a frame.
    (section.props.onPointerdown as (e: object) => void)(pointer(100, 100));
    (section.props.onPointermove as (e: object) => void)(pointer(160, 140));
    expect(queued.size).toBe(1);
    const dragFrameId = [...queued.keys()][0]!;

    // Note locks before the animation frame fires.
    unlocked = false;
    await vi.advanceTimersByTimeAsync(160);
    await nextTick();
    expect(cancelled).toContain(dragFrameId);
    expect(queued.size).toBe(0);

    // Late pointerup after lock must not invoke move_note.
    await (section.props.onPointerup as (e: object) => Promise<void>)(pointer(160, 140));
    expect(state.invoke.mock.calls.filter(([c]) => c === "move_note")).toHaveLength(0);

    // Unlock again and test resize cancellation on lock.
    unlocked = true;
    await vi.advanceTimersByTimeAsync(160);
    await nextTick();
    const seHandle = root.all("div", "se")[0]!;
    const handlePointer = (x: number, y: number) => ({ button: 0, pointerId: 2, screenX: x, screenY: y, currentTarget: seHandle, stopPropagation() {} });
    (seHandle.props.onPointerdown as (e: object) => void)(handlePointer(420, 280));
    (seHandle.props.onPointermove as (e: object) => void)(handlePointer(480, 320));
    expect(queued.size).toBe(1);
    const resizeFrameId = [...queued.keys()][0]!;

    unlocked = false;
    await vi.advanceTimersByTimeAsync(160);
    await nextTick();
    expect(cancelled).toContain(resizeFrameId);
    expect(queued.size).toBe(0);

    // Late pointerup on handle after lock must not invoke resize_note.
    await (seHandle.props.onPointerup as (e: object) => Promise<void>)(handlePointer(480, 320));
    expect(state.invoke.mock.calls.filter(([c]) => c === "resize_note")).toHaveLength(0);

    // Unlock again, queue a drag frame, and verify unmount cancels it.
    unlocked = true;
    await vi.advanceTimersByTimeAsync(160);
    await nextTick();
    (section.props.onPointerdown as (e: object) => void)(pointer(100, 100));
    (section.props.onPointermove as (e: object) => void)(pointer(140, 120));
    const unmountFrameId = [...queued.keys()][0]!;
    app.unmount();
    expect(cancelled).toContain(unmountFrameId);
  });
});

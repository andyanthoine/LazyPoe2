// @vitest-environment view
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { nextTick, type Component } from "vue";
import { click, createViewApp, ViewNode } from "../components/view-nodes";
import { STORAGE_KEY, type Archive } from "./history";
import type { Settings } from "../settings";

const mocks = vi.hoisted(() => {
  const store = new Map<string, string>();
  const state = {
    store,
    failViewSet: false,
    invoke: vi.fn(),
    readCurrency: vi.fn(),
    recent: vi.fn(async () => []),
    sendPlayed: vi.fn(async () => {}),
    prices: {
      leagues: [{ name: "Standard", displayName: "Standard", hardcore: false, indexed: true }],
      snapshot: { league: "Standard", fetchedAt: 1000, values: { "Divine Orb": 1 }, units: { divine: 1, exalted: 0.01 } } as Record<string, unknown> | null,
      error: "",
      failed: [],
    },
  };
  vi.stubGlobal("window", { addEventListener() {}, removeEventListener() {} });
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => store.get(key) ?? null,
    setItem: (key: string, value: string) => {
      if (state.failViewSet && key === "lazypoe2-wealth-view") {
        throw Object.assign(new Error("QuotaExceededError"), { name: "QuotaExceededError" });
      }
      store.set(key, value);
    },
    removeItem: (key: string) => { store.delete(key); },
  });
  return state;
});

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));
vi.mock("../prices", () => ({
  prices: mocks.prices,
  loadLeagues: vi.fn(async () => mocks.prices.leagues),
  refreshPrices: vi.fn(async () => {}),
  currentLeague: () => "Standard",
}));
vi.mock("./reader", () => ({ readCurrency: mocks.readCurrency }));
vi.mock("./played", async () => {
  const actual = await vi.importActual<typeof import("./played")>("./played");
  return {
    ...actual,
    clientLog: { hint: "", recent: mocks.recent },
    sendPlayed: mocks.sendPlayed,
  };
});

beforeAll(() => {
  vi.stubGlobal("document", { activeElement: null });
  Object.defineProperty(ViewNode.prototype, "focus", { configurable: true, value() {} });
});

afterAll(() => {
  delete (ViewNode.prototype as unknown as Record<string, unknown>).focus;
  vi.unstubAllGlobals();
});

const { default: WealthPanel } = await import("../components/WealthPanel.vue");
const { language } = await import("../i18n");

const flush = async () => {
  for (let i = 0; i < 6; i++) await new Promise((resolve) => setTimeout(resolve, 0));
};

function seedArchive(): Archive {
  const archive: Archive = {
    version: 2,
    tabs: [{ id: "tab-1", name: "Currency", league: "Standard" }],
    points: [],
  };
  mocks.store.set(STORAGE_KEY, JSON.stringify(archive));
  return archive;
}

const settings = { playedCommand: true, prices: { enabled: true, league: "Standard", units: ["divine"] } } as unknown as Settings;

beforeEach(() => {
  language.value = "en";
  mocks.store.clear();
  mocks.failViewSet = false;
  mocks.invoke.mockReset();
  mocks.readCurrency.mockReset();
  mocks.readCurrency.mockReturnValue([{ slot: "0,0", name: "Divine Orb", count: { kind: "exact", value: 3 }, frameScore: 0.9 }]);
  mocks.recent.mockReset();
  mocks.recent.mockResolvedValue([]);
  mocks.sendPlayed.mockReset();
  mocks.sendPlayed.mockResolvedValue(undefined);
});

describe("WealthPanel storage, concurrency, and base64 capture", () => {
  it("decodes base64 capture into Uint8Array and ignores QuotaExceededError in remember()", async () => {
    seedArchive();
    mocks.failViewSet = true;
    mocks.invoke.mockResolvedValue({
      width: 2,
      height: 1,
      data: "AH//AQIDBAU=",
      game: { width: 1920, height: 1080 },
    });

    const root = new ViewNode("root");
    const app = createViewApp(WealthPanel as unknown as Component, { settings });
    app.mount(root);
    await flush();

    const refreshBtn = root.all("button", "refresh")[0]!;
    await click(refreshBtn);
    await flush();

    expect(mocks.readCurrency).toHaveBeenCalledTimes(1);
    const passed = mocks.readCurrency.mock.calls[0]![0] as { width: number; height: number; data: Uint8Array };
    expect(passed.width).toBe(2);
    expect(passed.height).toBe(1);
    expect(passed.data).toBeInstanceOf(Uint8Array);
    expect([...passed.data]).toEqual([0, 127, 255, 1, 2, 3, 4, 5]);
    const saved = JSON.parse(mocks.store.get(STORAGE_KEY)!) as Archive;
    expect(saved.points).toHaveLength(1);
    expect(root.all("p", "error")).toHaveLength(0);
    app.unmount();
  });

  it("clears confirm dialog, disables destructive buttons while busy, and skips stale refresh overwrite after concurrent delete", async () => {
    seedArchive();
    let resolveCapture!: (value: unknown) => void;
    mocks.invoke.mockImplementation(() => new Promise((resolve) => { resolveCapture = resolve; }));

    const root = new ViewNode("root");
    const app = createViewApp(WealthPanel as unknown as Component, { settings });
    app.mount(root);
    await flush();

    // Open Delete all confirmation first.
    const deleteAllBtn = () => root.all("footer")[0]!.all("button").find((b) => b.text.includes("Delete all"))!;
    await click(deleteAllBtn());
    expect(root.all("div", "confirm")).toHaveLength(1);
    expect(root.all("button", "danger")[0]!.props.disabled).toBe(false);

    // Clicking Refresh clears asking and disables Delete all.
    const refreshPromise = click(root.all("button", "refresh")[0]!);
    await nextTick();
    expect(root.all("div", "confirm")).toHaveLength(0);
    expect(deleteAllBtn().props.disabled).toBe(true);

    // Even if a delete happens concurrently while refresh is awaiting capture, stale refresh must not overwrite it.
    const setup = (app._instance as unknown as {
      setupState: { asking: string; confirmed: () => void };
    }).setupState;
    setup.asking = "all";
    await nextTick();
    expect(root.all("button", "danger")[0]!.props.disabled).toBe(true);
    setup.confirmed();
    await nextTick();
    expect(mocks.store.has(STORAGE_KEY)).toBe(false);

    resolveCapture({ width: 2, height: 1, data: "AH//AQIDBAU=", game: { width: 1920, height: 1080 } });
    await refreshPromise;
    await flush();

    expect(mocks.store.has(STORAGE_KEY)).toBe(false);
    expect(root.all("footer")).toHaveLength(0);
    app.unmount();
  });

  it("clears asking and disables Delete all while Send /played is running", async () => {
    seedArchive();
    let resolvePlayed!: () => void;
    mocks.sendPlayed.mockImplementation(() => new Promise<void>((resolve) => { resolvePlayed = resolve; }));

    const root = new ViewNode("root");
    const app = createViewApp(WealthPanel as unknown as Component, { settings });
    app.mount(root);
    await flush();

    const deleteAllBtn = () => root.all("footer")[0]!.all("button").find((b) => b.text.includes("Delete all"))!;
    await click(deleteAllBtn());
    expect(root.all("div", "confirm")).toHaveLength(1);

    const sendBtn = root.all("button").find((b) => b.text.includes("Send /played"))!;
    const sendPromise = click(sendBtn);
    await nextTick();
    expect(root.all("div", "confirm")).toHaveLength(0);
    expect(deleteAllBtn().props.disabled).toBe(true);

    resolvePlayed();
    await sendPromise;
    await flush();
    expect(deleteAllBtn().props.disabled).toBe(false);
    app.unmount();
  });
});

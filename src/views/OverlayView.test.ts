// The overlay's price check while the automatic league is still being looked up: the real
// OverlayView, its real event handlers, a held back league answer; Tauri and child views stubbed.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import source from "./OverlayView.vue?raw";
import rareGloves from "../item/fixtures/rare-gloves.txt?raw";
import rareBoots from "../item/fixtures/rare-boots.txt?raw";
import rareWaystone from "../item/fixtures/rare-waystone.txt?raw";
import backendSource from "../../src-tauri/src/lib.rs?raw";
import { language, t } from "../i18n";
import { findAll, mount, settle, textOf, type FakeNode } from "../test-mount";

const host = vi.hoisted(() => ({
  invoke: (_cmd: string, _args?: any): Promise<unknown> => Promise.resolve(undefined),
  listeners: new Map<string, (e: { payload: unknown }) => unknown>(),
  opened: [] as string[],
  /** Each price check panel mounted, and the leagues it was given. */
  panels: [] as { item: string; leagues: string[] }[],
  searches: [] as { item: string; league: string }[],
  /** The price check panel's results came (its "layout" event). */
  relayout: () => {},
  /** The overlay page's window listeners (tooltip-space…). */
  windowListeners: new Map<string, (e: unknown) => unknown>(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: (cmd: string, args?: unknown) => host.invoke(cmd, args) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (event: string, fn: (e: { payload: unknown }) => unknown) => {
    host.listeners.set(event, fn);
    return Promise.resolve(() => host.listeners.delete(event));
  },
}));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ label: "overlay", outerPosition: async () => ({ x: 0, y: 0 }), setPosition: async () => {}, setSize: async () => {} }),
  LogicalSize: class {},
  PhysicalPosition: class {},
}));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: async (url: string) => void host.opened.push(url) }));
vi.mock("../components/TradePanel.vue", async () => {
  const { defineComponent, h, watch } = await import("vue");
  return {
    default: defineComponent({
      props: ["item", "league"],
      emits: ["layout"],
      setup(props: any, { expose, emit }) {
        host.relayout = () => emit("layout");
        const panel = { item: props.item.name as string, leagues: [] as string[] };
        host.panels.push(panel);
        // As the real panel: searches prices in each league it is given; search() on the trade site.
        watch(() => props.league, (league: string) => panel.leagues.push(league), { immediate: true });
        expose({ search: () => host.searches.push({ item: props.item.name, league: props.league }) });
        return () => h("trade-panel");
      },
    }),
  };
});
const stub = async (name: string) => {
  const { defineComponent, h } = await import("vue");
  return { default: defineComponent({ setup: () => () => h(name) }) };
};
vi.mock("../components/ItemView.vue", () => stub("item-view"));
vi.mock("../components/MarketView.vue", () => stub("market-view"));
vi.mock("../components/ScreenReadView.vue", () => stub("screen-read"));
vi.mock("../components/MapCheckView.vue", () => stub("map-check"));

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const LIVE = [{ name: "LiveLeague", displayName: "Live League", hardcore: false, indexed: true, url: "live" }];
const settings = {
  language: "en",
  overlay: { scale: 1, opacity: 0.95, twoColumns: true, currencyBar: true, hiddenSections: [], strikeRemoved: true },
  prices: { enabled: false, league: "", units: ["exalted"] },
  itemCheck: { enabled: true },
  mapCheck: { active: 0, profiles: [{ name: "Default", brick: [], danger: [], wanted: [] }] },
  trade: { saleType: "securable" },
  screenRead: true,
};
/** Said by the backend (lib.rs) when a screen read stops because the game lost the focus. */
const FOCUS_LOST = "Screen read cancelled: the game was no longer in front, so nothing was captured. Press the key again in the game.";

describe("overlay price check while the league is looked up", () => {
  let leagueAnswers: ReturnType<typeof deferred<unknown>>[];
  let shows: number;
  let root: FakeNode;
  let unmount: () => void;

  const emit = async (event: string, payload: unknown) => {
    host.listeners.get(event)!({ payload });
    await settle();
  };
  const copy = (text: string, trade?: "panel" | "site") => emit("item-copy", { status: "copied", text, trade, window: "overlay" });
  /** Escape or a click in the game: the backend hides the overlay and says so. */
  const hidden = () => emit("overlay-hidden", "overlay");
  const pendingShown = () => textOf(root).includes("Finding the current league…");
  const magnifier = () => findAll(root, (n) => n.tag === "button" && String(n.props.class).includes("trade"))[0];
  /** A screen read by the key (not read again by itself). */
  const screenRead = (error: string | null, lines: unknown[] = []) => emit("screen-read", { lines, error, window: "overlay", auto: false });
  const screenReadShown = () => findAll(root, (n) => n.tag === "screen-read")[0];
  /** A tooltip in the overlay needs this height. */
  const tooltip = (height: number) => host.windowListeners.get("tooltip-space")!({ detail: { height } });
  /** The next height the game window allows is answered late, when resolved. */
  function holdMaxHeight() {
    const answer = deferred<number>();
    const invoke = host.invoke;
    host.invoke = (cmd, args) => {
      if (cmd !== "overlay_max_height") return invoke(cmd, args);
      host.invoke = invoke;
      return answer.promise;
    };
    return answer;
  }

  beforeEach(async () => {
    vi.resetModules();
    host.listeners.clear();
    host.opened = [];
    host.panels = [];
    host.searches = [];
    host.windowListeners.clear();
    leagueAnswers = [];
    shows = 0;
    host.invoke = (cmd) => {
      if (cmd === "get_settings") return Promise.resolve(structuredClone(settings));
      if (cmd === "supporter_status") return Promise.resolve(true);
      if (cmd === "overlay_max_height") return Promise.resolve(800);
      if (cmd === "show_overlay") shows++;
      if (cmd === "price_leagues") {
        const answer = deferred<unknown>();
        leagueAnswers.push(answer);
        return answer.promise;
      }
      return Promise.resolve(undefined);
    };
    vi.stubGlobal("window", {
      addEventListener: (type: string, fn: (e: unknown) => unknown) => host.windowListeners.set(type, fn),
      removeEventListener() {},
      innerWidth: 520,
      innerHeight: 400,
      setTimeout,
      clearTimeout,
    });
    vi.stubGlobal("document", { documentElement: { classList: { add() {} }, style: { setProperty() {} }, lang: "" } });
    const { default: OverlayView } = await import("./OverlayView.vue");
    ({ root, unmount } = mount(OverlayView, source));
    await settle();
    // Started up offline or slow: the automatic league is still being looked up.
    expect(leagueAnswers.length).toBe(1);
  });

  afterEach(() => {
    unmount();
    vi.unstubAllGlobals();
  });

  it("Alt + F shows the overlay at once (Escape works), then the price check in the league found", async () => {
    await copy(rareGloves, "panel");
    expect(shows).toBe(1);
    expect(pendingShown()).toBe(true);
    // Nothing searched yet, in no league.
    expect(host.panels).toEqual([]);

    leagueAnswers[0].resolve(LIVE);
    await settle();
    expect(pendingShown()).toBe(false);
    expect(host.panels).toEqual([{ item: "Vortex Grip", leagues: ["LiveLeague"] }]);
  });

  it("hidden while waiting (Escape): no price check later, and the overlay doesn't come back", async () => {
    await copy(rareGloves, "panel");
    expect(shows).toBe(1);
    await hidden();

    leagueAnswers[0].resolve(LIVE);
    await settle();
    expect(shows).toBe(1);
    expect(host.panels).toEqual([]);
    expect(pendingShown()).toBe(false);
  });

  it("late price results once hidden don't bring the overlay back", async () => {
    await copy(rareGloves, "panel");
    leagueAnswers[0].resolve(LIVE);
    await settle();
    expect(host.panels.length).toBe(1);
    const before = shows;
    host.relayout();
    await settle();
    expect(shows).toBe(before + 1);

    await hidden();
    host.relayout();
    await settle();
    expect(shows).toBe(before + 1);
  });

  it("another item while waiting: no price check for the first one", async () => {
    await copy(rareGloves, "panel");
    await copy(rareBoots);

    leagueAnswers[0].resolve(LIVE);
    await settle();
    expect(host.panels).toEqual([]);
    expect(textOf(root)).not.toContain("Finding the current league…");
  });

  it("magnifier while waiting: usable, clicked twice still one price check", async () => {
    await copy(rareGloves);
    expect(shows).toBe(1);
    magnifier().props.onClick();
    await settle();
    expect(pendingShown()).toBe(true);
    magnifier().props.onClick();
    await settle();

    leagueAnswers[0].resolve(LIVE);
    await settle();
    expect(host.panels).toEqual([{ item: "Vortex Grip", leagues: ["LiveLeague"] }]);
    expect(pendingShown()).toBe(false);
  });

  it("price tab while waiting, then another tab: the price check doesn't open later", async () => {
    await copy(rareWaystone);
    const tab = (label: string) => findAll(root, (n) => n.tag === "button" && textOf(n) === label)[0];
    tab("Price").props.onClick();
    await settle();
    expect(pendingShown()).toBe(true);
    tab("Crafting").props.onClick();
    await settle();
    expect(findAll(root, (n) => n.tag === "item-view").length).toBe(1);

    leagueAnswers[0].resolve(LIVE);
    await settle();
    expect(host.panels).toEqual([]);
    expect(findAll(root, (n) => n.tag === "item-view").length).toBe(1);
    expect(pendingShown()).toBe(false);
  });

  it("magnifier search: never for another item or in a league about to change", async () => {
    // The lookup failed: the price check opened in Standard.
    await copy(rareGloves, "panel");
    leagueAnswers[0].reject(new Error("offline"));
    await settle();
    expect(host.panels).toEqual([{ item: "Vortex Grip", leagues: ["Standard"] }]);

    // Searching on the trade site looks the league up again (by hand); another item comes meanwhile.
    magnifier().props.onClick();
    await settle();
    expect(leagueAnswers.length).toBe(2);
    await copy(rareBoots, "panel");
    leagueAnswers[1].resolve(LIVE);
    await settle();

    // No search for the gloves; the boots' price check in the league found.
    expect(host.searches).toEqual([]);
    const last = host.panels[host.panels.length - 1];
    expect(last.item).toBe("Gloom March");
    expect(last.leagues[last.leagues.length - 1]).toBe("LiveLeague");
  });

  it("magnifier search once the league is known, in that league", async () => {
    await copy(rareGloves, "panel");
    leagueAnswers[0].reject(new Error("offline"));
    await settle();

    magnifier().props.onClick();
    await settle();
    leagueAnswers[1].resolve(LIVE);
    await settle();
    expect(host.searches).toEqual([{ item: "Vortex Grip", league: "LiveLeague" }]);
  });

  it("Alt + T: opens the trade site for that item once the league is known, nothing once hidden", async () => {
    await copy(rareGloves, "site");
    expect(shows).toBe(1);
    await hidden();
    leagueAnswers[0].resolve(LIVE);
    await settle();
    expect(host.opened).toEqual([]);

    await copy(rareBoots, "site");
    await settle();
    expect(host.opened.length).toBe(1);
    expect(host.opened[0]).toContain("/LiveLeague");
  });

  it("Alt + T, then Alt + F on another item, hidden while waiting: nothing later", async () => {
    await copy(rareGloves, "site");
    await copy(rareBoots, "panel");
    await hidden();
    const before = shows;
    leagueAnswers[0].resolve(LIVE);
    await settle();
    expect(shows).toBe(before);
    expect(host.opened).toEqual([]);
    expect(host.panels).toEqual([]);
  });

  it("new price results fitted after the overlay was hidden: it doesn't come back, the next item shows it", async () => {
    await copy(rareGloves, "panel");
    leagueAnswers[0].resolve(LIVE);
    await settle();
    expect(host.panels.length).toBe(1);
    const maxHeight = holdMaxHeight();
    host.relayout();
    await settle();
    await hidden();
    const before = shows;
    maxHeight.resolve(800);
    await settle();
    expect(shows).toBe(before);

    await copy(rareBoots);
    expect(shows).toBe(before + 1);
  });

  it("a newer fitting overtakes one waiting for the height: only the newer one shows", async () => {
    await copy(rareGloves, "panel");
    leagueAnswers[0].resolve(LIVE);
    await settle();
    const before = shows;
    const maxHeight = holdMaxHeight();
    host.relayout();
    await settle();
    host.relayout();
    await settle();
    expect(shows).toBe(before + 1);
    maxHeight.resolve(800);
    await settle();
    expect(shows).toBe(before + 1);
  });

  it("a tall tooltip grows the shown overlay, never a hidden one", async () => {
    await copy(rareGloves);
    const before = shows;
    tooltip(700);
    await settle();
    expect(shows).toBe(before + 1);

    const maxHeight = holdMaxHeight();
    tooltip(700);
    await settle();
    await hidden();
    maxHeight.resolve(800);
    await settle();
    expect(shows).toBe(before + 1);
    tooltip(700);
    await settle();
    expect(shows).toBe(before + 1);
  });

  it("screen read cancelled (the game lost the focus) after the overlay was hidden: it stays closed", async () => {
    await copy(rareGloves);
    await hidden();
    const before = shows;
    await screenRead(FOCUS_LOST);
    expect(shows).toBe(before);
    expect(screenReadShown()).toBeUndefined();
  });

  it("screen read cancelled while the overlay is open: said in it, translated", async () => {
    await copy(rareGloves);
    const before = shows;
    await screenRead(FOCUS_LOST);
    expect(screenReadShown().props.error).toBe(FOCUS_LOST);
    expect(shows).toBe(before + 1);
    // The backend's text, and a French version of it (the screen read view translates it).
    expect(backendSource).toContain(`"${FOCUS_LOST}"`);
    language.value = "fr";
    expect(t(FOCUS_LOST)).not.toBe(FOCUS_LOST);
    language.value = "en";
  });

  it("screen read by the key with the overlay closed: it opens, to show an error or what was read", async () => {
    await screenRead("Windows OCR is not available.");
    expect(shows).toBe(1);
    expect(screenReadShown().props.error).toBe("Windows OCR is not available.");
    await hidden();
    await screenRead(null, [{ text: "Some line", x: 10, y: 10, width: 100, height: 20 }]);
    expect(shows).toBe(2);
    expect(screenReadShown().props.lines.length).toBe(1);
  });
});

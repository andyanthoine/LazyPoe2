// @vitest-environment view
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { defineComponent, h, nextTick, ref, type Component } from "vue";
import rareGloves from "../item/fixtures/rare-gloves.txt?raw";
import { click, createViewApp, enter, ViewNode } from "./view-nodes";

const calls = vi.hoisted(() => {
  vi.stubGlobal("window", { addEventListener() {}, removeEventListener() {}, setTimeout, clearTimeout });
  vi.stubGlobal("localStorage", { getItem: () => null, setItem() {} });
  return { invoke: vi.fn(), openUrl: vi.fn() };
});
vi.mock("@tauri-apps/api/core", () => ({ invoke: calls.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ emit: vi.fn(), listen: async () => () => {} }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: calls.openUrl }));
beforeAll(() => { vi.stubGlobal("document", { activeElement: null }); });
afterAll(() => { vi.unstubAllGlobals(); });

const flush = async () => {
  for (let i = 0; i < 6; i++) await new Promise((resolve) => setTimeout(resolve, 0));
  await nextTick();
};
const hides = () => calls.invoke.mock.calls.filter(([command]) => command === "hide_overlay").length;
const listing = (token = "ticket") => ({
  id: "a",
  listing: { price: { amount: 1, currency: "exalted" }, account: { name: "Seller#1" }, hideout_token: token, indexed: "" },
});
const offer = (token = "ticket") => ({
  id: "a",
  listing: {
    account: { name: "Seller#1" },
    hideout_token: token,
    offers: [{ exchange: { currency: "exalted", amount: 5 }, item: { currency: "divine", amount: 1, stock: 5 } }],
  },
});

let late = false;
let arrive = () => {};
let refuse = (_error: string) => {};
let currentToken = "ticket";

function mountView(component: Component, props: Record<string, unknown> = {}) {
  const root = new ViewNode("root");
  const app = createViewApp(component, props);
  const problems: string[] = [];
  app.config.errorHandler = (error) => problems.push(String(error));
  app.mount(root);
  return { root, problems, close: () => app.unmount() };
}

beforeEach(() => {
  vi.resetModules();
  late = false;
  currentToken = "ticket";
  calls.openUrl.mockReset();
  calls.invoke.mockReset();
  calls.invoke.mockImplementation(async (command: string) => {
    if (command === "travel_status") return { on: true, login: true };
    if (command === "price_leagues") return [{ name: "Standard", displayName: "Standard", hardcore: false, indexed: true }];
    if (command === "trade_search") return { id: "s", total: 1, result: ["a"] };
    if (command === "trade_fetch") return [listing(currentToken)];
    if (command === "trade_exchange") return { total: 1, result: { a: offer(currentToken) } };
    if (command === "trade_travel" && late) return new Promise<void>((resolve, reject) => ((arrive = resolve), (refuse = reject)));
  });
});

describe("travel to a hideout", () => {
  it("hides the overlay or shows the error unless TradePanel moved on to another search or unmounted", async () => {
    const { parseItem } = await import("../item/parser");
    const { default: TradePanel } = await import("./TradePanel.vue");
    const { root, problems, close } = mountView(TradePanel as Component, { item: parseItem(rareGloves)!, league: "Standard" });
    await flush();

    // Normal travel hides the overlay.
    await click(root.all("button", "hideout")[0]!);
    await flush();
    expect(hides()).toBe(1);
    expect(root.all("span", "travelled")[0]!.text).toBe("Travelling…");

    // A new search resets the button; a late travel answer from before must not hide the overlay.
    await click(root.all("button", "primary")[0]!);
    await flush();
    expect(root.all("button", "hideout")).toHaveLength(1);
    late = true;
    await click(root.all("button", "hideout")[0]!);
    await click(root.all("button", "primary")[0]!);
    await flush();
    arrive();
    await flush();
    expect(hides()).toBe(1);
    expect(root.all("button", "hideout")).toHaveLength(1);

    // A late travel error after switching search must not set priceError.
    await click(root.all("button", "hideout")[0]!);
    await click(root.all("button", "primary")[0]!);
    await flush();
    refuse("Travel refused");
    await flush();
    expect(root.all("p", "error")).toHaveLength(0);
    expect(root.all("button", "hideout")).toHaveLength(1);

    // A late travel answer after unmounting must not hide the overlay.
    await click(root.all("button", "hideout")[0]!);
    close();
    arrive();
    await flush();
    expect(hides()).toBe(1);
    expect(problems).toEqual([]);
  });

  it("hides the overlay or shows the error unless MarketView moved on to other sellers or unmounted", async () => {
    const { default: MarketView } = await import("./MarketView.vue");
    const { root, problems, close } = mountView(MarketView as Component, {
      item: { baseType: "Exalted Orb", itemClass: "Currency", rarity: "Currency", corrupted: false, unidentified: false, isAdvancedCopy: false, runes: [], enchants: [], mods: [] },
      name: "Exalted Orb",
      league: "Standard",
      sellers: true,
    });
    await flush();

    await click(root.all("button", "hideout")[0]!);
    await flush();
    expect(hides()).toBe(1);

    // Search again while travel is pending: late resolve must not hide overlay, late reject must not show error.
    const searchAgain = () => root.all("div", "actions")[0]!.all("button")[0]!;
    await click(searchAgain());
    await flush();
    late = true;
    await click(root.all("button", "hideout")[0]!);
    await click(searchAgain());
    await flush();
    arrive();
    await flush();
    expect(hides()).toBe(1);
    expect(root.all("button", "hideout")).toHaveLength(1);

    await click(root.all("button", "hideout")[0]!);
    await click(searchAgain());
    await flush();
    refuse("Travel refused");
    await flush();
    expect(root.all("p", "error")).toHaveLength(0);

    await click(root.all("button", "hideout")[0]!);
    close();
    arrive();
    await flush();
    expect(hides()).toBe(1);
    expect(problems).toEqual([]);
  });

  it("does not hide the overlay or show a stale error when AdvancedTrading moves on to another search", async () => {
    const { default: AdvancedTrading } = await import("./AdvancedTrading.vue");
    const { root, problems, close } = mountView(AdvancedTrading as Component, { item: null, league: "Standard", back: "Close" });
    await flush();
    await click(root.all("button", "primary")[0]!);
    await flush();

    late = true;
    await click(root.all("button", "hideout")[0]!);
    await click(root.all("button", "primary")[0]!);
    await flush();
    arrive();
    await flush();
    expect(hides()).toBe(0);
    expect(root.all("button", "hideout")).toHaveLength(1);

    await click(root.all("button", "hideout")[0]!);
    await click(root.all("button", "primary")[0]!);
    await flush();
    refuse("Travel refused");
    await flush();
    expect(root.all("p", "error")).toHaveLength(0);
    expect(problems).toEqual([]);
    close();
  });

  it("resets TravelButton when its ticket changes so it does not stay stuck on Travelling…", async () => {
    const { watchTravel } = await import("../travel");
    const { default: TravelButton } = await import("./TravelButton.vue");
    watchTravel();
    const ticket = ref<string | undefined>("ticket-1");
    const errors: string[] = [];
    const Wrapper = defineComponent({
      render: () => h(TravelButton, { ticket: ticket.value, onError: (text: string) => errors.push(text) }),
    });
    const { root, problems, close } = mountView(Wrapper);
    await flush();

    await click(root.all("button", "hideout")[0]!);
    await flush();
    expect(root.all("span", "travelled")[0]!.text).toBe("Travelling…");
    expect(hides()).toBe(1);

    // Changing ticket resets back to the house button and allows travelling with the new ticket.
    ticket.value = "ticket-2";
    await flush();
    expect(root.all("span", "travelled")).toHaveLength(0);
    expect(root.all("button", "hideout")).toHaveLength(1);

    // If ticket changes while a request is in flight, the late answer neither hides nor shows an error.
    late = true;
    await click(root.all("button", "hideout")[0]!);
    ticket.value = "ticket-3";
    await flush();
    refuse("Stale error");
    await flush();
    expect(errors).toEqual([]);
    expect(hides()).toBe(1);
    expect(root.all("button", "hideout")).toHaveLength(1);
    expect(problems).toEqual([]);
    close();
  });
});

describe("a listing's seller on the trade site", () => {
  it("uses the search filters that found the listing, not unsent later edits in TradePanel", async () => {
    const { parseItem } = await import("../item/parser");
    const { default: TradePanel } = await import("./TradePanel.vue");
    const { root, problems, close } = mountView(TradePanel as Component, { item: parseItem(rareGloves)!, league: "Standard" });
    await flush();

    const currencySelect = root.all("section", "payment")[0]!.all("select")[0]!;
    (currencySelect.props["onUpdate:modelValue"] as (v: string) => void)("exalted");
    await nextTick();
    await click(root.all("button", "primary")[0]!);
    await flush();

    // Edit the payment currency without searching again.
    (currencySelect.props["onUpdate:modelValue"] as (v: string) => void)("chaos");
    await nextTick();

    const rowButtons = root.all("td", "go")[0]!.all("button");
    await click(rowButtons[rowButtons.length - 1]!);
    const query = JSON.parse(decodeURIComponent((calls.openUrl.mock.calls[0]![0] as string).split("?q=")[1]!));
    expect(query.query.filters.trade_filters.filters).toMatchObject({ price: { option: "exalted" }, account: { input: "Seller#1" } });
    expect(problems).toEqual([]);
    close();
  });

  it("uses the search filters that found the listing in AdvancedTrading too", async () => {
    const { default: AdvancedTrading } = await import("./AdvancedTrading.vue");
    const { root, problems, close } = mountView(AdvancedTrading as Component, { item: null, league: "Standard", back: "Close" });
    await flush();

    const ilvl = root.all("div", "filter").find((d) => d.props["data-filter"] === "type_filters.ilvl")!;
    await enter(ilvl.all("input", "min")[0]!, "75");
    await click(root.all("button", "primary")[0]!);
    await flush();

    // Edit ilvl without searching again.
    await enter(ilvl.all("input", "min")[0]!, "82");
    const rowButtons = root.all("td", "go")[0]!.all("button");
    await click(rowButtons[rowButtons.length - 1]!);
    const query = JSON.parse(decodeURIComponent((calls.openUrl.mock.calls[0]![0] as string).split("?q=")[1]!));
    expect(query.query.filters.type_filters.filters.ilvl).toEqual({ min: 75 });
    expect(query.query.filters.trade_filters.filters.account).toEqual({ input: "Seller#1" });
    expect(problems).toEqual([]);
    close();
  });
});

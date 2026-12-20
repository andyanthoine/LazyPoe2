import { describe, expect, it, vi } from "vitest";
import { nextTick } from "vue";
import { mountState, settle } from "../test-mount";

const { invoke } = vi.hoisted(() => {
  // prices.ts listens to other windows' storage when loaded.
  vi.stubGlobal("window", { addEventListener() {}, setTimeout, clearTimeout });
  return { invoke: vi.fn() };
});
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ emit: vi.fn(), listen: async () => () => {} }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));

const { prices } = await import("../prices");
const { default: MarketView } = await import("./MarketView.vue");

/** One exchange listing: `amount` of `currency` for one item. */
const listing = (id: string, currency: string, amount = 1) => ({
  id,
  listing: { account: { name: id }, offers: [{ exchange: { currency, amount }, item: { amount: 1, stock: 5 } }] },
});

describe("exchange sellers", () => {
  it("keeps every offer until the conversion rates come, then shows the cheapest", async () => {
    const result = Object.fromEntries([...Array.from({ length: 10 }, (_, i) => listing(`d${i}`, "divine")), listing("ex", "exalted")].map((l) => [l.id, l]));
    invoke.mockImplementation(async (command) => (command === "trade_exchange" ? { total: 11, result } : false));
    prices.snapshot = null;
    const state = await mountState(MarketView, { item: { baseType: "Exalted Orb" }, name: "Exalted Orb", league: "New", sellers: true, options: { listings: 10 } });
    expect(state.offers).toHaveLength(10);
    prices.snapshot = { league: "New", fetchedAt: 0, values: {}, units: { exalted: 1, divine: 100 } };
    await nextTick();
    await settle();
    expect(state.offers[0].currency).toBe("exalted");
    expect(state.offers).toHaveLength(10);
    expect(invoke.mock.calls.filter(([command]) => command === "trade_exchange")).toHaveLength(1);
  });
});

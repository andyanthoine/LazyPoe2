import { describe, expect, it, vi } from "vitest";
import { createSellerLoader, createTradePriceLoader, isOwnSeller } from "./listing";

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const rawListing = (id: string, account: string, amount = 5) => ({
  id,
  listing: {
    price: { amount, currency: "exalted" },
    account: { name: account },
    indexed: "2026-01-01T00:00:00Z",
    hideout_token: `tok-${id}`,
  },
  item: { baseType: "Ring", ilvl: 80 },
});

const exchangeAnswer = (id: string, account: string, pay = 2, total = 1) => ({
  total,
  result: {
    [id]: {
      id,
      listing: {
        account: { name: account, lastCharacterName: account.replace(/#\d+$/, "") },
        indexed: "2026-01-01T00:00:00Z",
        hideout_token: `tok-${id}`,
        offers: [{ exchange: { amount: pay, currency: "exalted" }, item: { amount: 1, stock: 5 } }],
      },
    },
  },
});

describe("isOwnSeller", () => {
  it("matches full account tags or bare names case-insensitively", () => {
    expect(isOwnSeller("Exile#1234", "exile#1234")).toBe(true);
    expect(isOwnSeller("Exile#1234", "Exile#9999")).toBe(false);
    expect(isOwnSeller("Exile#1234", "  exile  ")).toBe(true);
    expect(isOwnSeller("Other#1234", "Exile")).toBe(false);
    expect(isOwnSeller("Exile#1234", "")).toBe(false);
    expect(isOwnSeller("Exile#1234", undefined)).toBe(false);
  });
});

describe("createTradePriceLoader", () => {
  it("does not skip item B when item A is still loading and ignores stale A responses/errors/finally", async () => {
    const searchA = deferred<{ id: string; total: number; result: string[] }>();
    const searchB = deferred<{ id: string; total: number; result: string[] }>();
    const fetchB = deferred<any[]>();
    const searchCalls: { league: string; query: object }[] = [];

    const loader = createTradePriceLoader({
      search: (league, query) => {
        searchCalls.push({ league, query });
        return searchCalls.length === 1 ? searchA.promise : searchB.promise;
      },
      fetch: (_searchId, ids) => {
        expect(ids).toEqual(["b1"]);
        return fetchB.promise;
      },
    });

    const runA = loader.searchPrices({ league: "Standard", query: { item: "A" }, wanted: 10, clear: true });
    expect(loader.loading.value).toBe(true);

    // Switch to item B while A is still in flight: B must NOT be skipped.
    const runB = loader.searchPrices({ league: "Standard", query: { item: "B" }, wanted: 10, clear: true });
    expect(searchCalls).toHaveLength(2);
    expect(loader.loading.value).toBe(true);

    // Stale A resolves late (or fails): must not overwrite B or clear loading.
    searchA.reject("wait:30");
    await runA;
    expect(loader.loading.value).toBe(true);
    expect(loader.error.value).toBe("");
    expect(loader.results.value).toBeNull();

    // Now B resolves and fetches its listing.
    searchB.resolve({ id: "sb", total: 1, result: ["b1"] });
    await Promise.resolve();
    fetchB.resolve([rawListing("b1", "SellerB#1111", 42)]);
    await runB;

    expect(loader.loading.value).toBe(false);
    expect(loader.error.value).toBe("");
    expect(loader.results.value?.id).toBe("sb");
    expect(loader.results.value?.listings.map((l) => l.id)).toEqual(["b1"]);
  });

  it("ignores stale fetch batches from item A after switching to item B or league change", async () => {
    const fetchA = deferred<any[]>();
    const searchB = deferred<{ id: string; total: number; result: string[] }>();
    const fetchB = deferred<any[]>();
    let searchCount = 0;

    const loader = createTradePriceLoader({
      search: () => {
        searchCount++;
        return searchCount === 1
          ? Promise.resolve({ id: "sa", total: 1, result: ["a1"] })
          : searchB.promise;
      },
      fetch: (searchId) => (searchId === "sa" ? fetchA.promise : fetchB.promise),
    });

    const runA = loader.searchPrices({ league: "League1", query: { item: "A" }, wanted: 10, clear: true });
    await Promise.resolve();
    await Promise.resolve();

    // League changes while A's fetchBatch is in flight.
    const runB = loader.searchPrices({ league: "League2", query: { item: "A" }, wanted: 10, clear: true });
    expect(loader.results.value).toBeNull();

    // A's fetchBatch finishes late: must NOT append A's listing or clear loading.
    fetchA.resolve([rawListing("a1", "OldSeller#1111", 1)]);
    await runA;
    expect(loader.loading.value).toBe(true);
    expect(loader.results.value).toBeNull();

    searchB.resolve({ id: "sb", total: 1, result: ["b1"] });
    await Promise.resolve();
    fetchB.resolve([rawListing("b1", "NewSeller#2222", 99)]);
    await runB;

    expect(loader.loading.value).toBe(false);
    expect(loader.results.value?.league).toBe("League2");
    expect(loader.results.value?.listings.map((l) => l.id)).toEqual(["b1"]);
  });

  it("filters own listings and fetches a follow-up batch when own listings took room", async () => {
    const fetchSpy = vi
      .fn()
      .mockResolvedValueOnce([rawListing("1", "Me#1234", 1), rawListing("2", "Other#2222", 2)])
      .mockResolvedValueOnce([rawListing("3", "Third#3333", 3)]);

    const loader = createTradePriceLoader({
      search: async () => ({ id: "s1", total: 12, result: Array.from({ length: 12 }, (_, i) => String(i + 1)) }),
      fetch: fetchSpy,
    });

    await loader.searchPrices({ league: "Standard", query: {}, wanted: 2, ownAccount: "Me#1234", clear: true });
    expect(fetchSpy).toHaveBeenCalledTimes(2);
    expect(loader.results.value?.listings.map((l) => l.id)).toEqual(["2", "3"]);
  });
});

describe("createSellerLoader", () => {
  it("supersedes slow item A when switching to item B and ignores A's late response/error/finally", async () => {
    const reqA = deferred<{ total?: number; result?: Record<string, unknown> }>();
    const reqB = deferred<{ total?: number; result?: Record<string, unknown> }>();
    const calls: string[] = [];

    const loader = createSellerLoader({
      exchange: (league) => {
        calls.push(league);
        return calls.length === 1 ? reqA.promise : reqB.promise;
      },
    });

    const runA = loader.loadSellers({ exchangeId: "divine", league: "Standard", wanted: 10 });
    expect(loader.loading.value).toBe(true);

    // Switch to B while A is still in flight.
    loader.reset();
    const runB = loader.loadSellers({ exchangeId: "chaos", league: "Hardcore", wanted: 10, ownAccount: "Me#1234" });
    expect(calls).toEqual(["Standard", "Hardcore"]);
    expect(loader.loading.value).toBe(true);

    // A resolves late with stale offers: must be discarded, loading must stay true for B.
    reqA.resolve(exchangeAnswer("old", "SellerA#1111", 100, 9));
    await runA;
    expect(loader.loading.value).toBe(true);
    expect(loader.offers.value).toBeNull();
    expect(loader.total.value).toBe(0);

    // B resolves with one own offer and one valid offer.
    reqB.resolve({
      total: 2,
      result: {
        ...exchangeAnswer("mine", "me#1234", 1).result,
        ...exchangeAnswer("good", "SellerB#2222", 5).result,
      },
    });
    await runB;

    expect(loader.loading.value).toBe(false);
    expect(loader.total.value).toBe(2);
    expect(loader.offers.value?.map((o) => o.seller)).toEqual(["SellerB"]);
  });

  it("clears loading and ignores stale response when switching to an item without exchangeId or hiding sellers", async () => {
    const reqA = deferred<{ total?: number; result?: Record<string, unknown> }>();
    const loader = createSellerLoader({ exchange: () => reqA.promise });

    const runA = loader.loadSellers({ exchangeId: "divine", league: "Standard", wanted: 10 });
    expect(loader.loading.value).toBe(true);

    // Switch to non-exchange item.
    await loader.loadSellers({ exchangeId: undefined, league: "Standard", wanted: 10 });
    expect(loader.loading.value).toBe(false);

    // A rejects late: must not set error.
    reqA.reject("wait:20");
    await runA;
    expect(loader.error.value).toBe("");
    expect(loader.offers.value).toBeNull();
  });
});

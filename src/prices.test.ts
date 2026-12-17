import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function currencyOverview(exalted = 1, divine = 100) {
  return {
    items: [
      { id: "exalted", name: "Exalted Orb", detailsId: "exalted-orb" },
      { id: "divine", name: "Divine Orb", detailsId: "divine-orb" },
    ],
    lines: [
      { id: "exalted", primaryValue: exalted },
      { id: "divine", primaryValue: divine },
    ],
  };
}

function categoryOverview(name: string, value = 10) {
  const id = name.toLowerCase().replace(/\s+/g, "-");
  return {
    items: [{ id, name, detailsId: id }],
    lines: [{ id, primaryValue: value }],
  };
}

describe("prices refresh", () => {
  let store: Map<string, string>;
  let storageListeners: ((e: { key: string | null }) => void)[];

  beforeEach(() => {
    vi.resetModules();
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-04-01T12:00:00Z"));
    invokeMock.mockReset();
    store = new Map();
    storageListeners = [];
    vi.stubGlobal("localStorage", {
      getItem: (k: string) => store.get(k) ?? null,
      setItem: (k: string, v: string) => {
        store.set(k, v);
      },
      removeItem: (k: string) => {
        store.delete(k);
      },
    });
    vi.stubGlobal("window", {
      addEventListener: (event: string, fn: (e: { key: string | null }) => void) => {
        if (event === "storage") storageListeners.push(fn);
      },
    });
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("does not drop a league change while another league is loading and prevents old league writes/display", async () => {
    const leagueADeferreds = new Map<string, ReturnType<typeof deferred<any>>>();
    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "price_leagues") {
        return Promise.resolve([
          { name: "LeagueA", displayName: "League A", hardcore: false, indexed: true, url: "leaguea" },
          { name: "LeagueB", displayName: "League B", hardcore: false, indexed: true, url: "leagueb" },
        ]);
      }
      if (cmd === "price_overview") {
        if (args.league === "LeagueA") {
          const d = deferred<any>();
          leagueADeferreds.set(args.category, d);
          return d.promise;
        }
        return Promise.resolve(
          args.category === "Currency" ? currencyOverview(1, 250) : categoryOverview(`${args.league}-${args.category}`, 25),
        );
      }
      return Promise.resolve(null);
    });

    const { prices, refreshPrices } = await import("./prices");

    // Start slow refresh for LeagueA.
    const runA = refreshPrices({ enabled: true, league: "LeagueA", units: ["exalted"] });
    await Promise.resolve();

    // Switch to LeagueB while LeagueA is still in flight.
    const runB = refreshPrices({ enabled: true, league: "LeagueB", units: ["exalted"] });
    await runB;

    expect(prices.snapshot?.league).toBe("LeagueB");
    expect(prices.snapshot?.values["Divine Orb"]).toBe(250);

    // Now LeagueA finishes late: must NOT overwrite LeagueB in memory or localStorage.
    for (const [cat, d] of leagueADeferreds) {
      d.resolve(cat === "Currency" ? currencyOverview(1, 999) : categoryOverview(`LeagueA-${cat}`, 5));
    }
    await runA;

    expect(prices.snapshot?.league).toBe("LeagueB");
    expect(prices.snapshot?.values["Divine Orb"]).toBe(250);
    expect(JSON.parse(store.get("lazypoe2-prices")!).league).toBe("LeagueB");

    // Cross-window storage event for an old league must not overwrite LeagueB display either.
    store.set(
      "lazypoe2-prices",
      JSON.stringify({ league: "LeagueA", fetchedAt: Date.now() + 5000, values: { "Divine Orb": 999 }, units: { exalted: 1 } }),
    );
    storageListeners.forEach((fn) => fn({ key: "lazypoe2-prices" }));
    expect(prices.snapshot?.league).toBe("LeagueB");
  });

  it("clears old league snapshot immediately when switching leagues", async () => {
    const leagueB = deferred<any>();
    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "price_leagues") {
        return Promise.resolve([{ name: "LeagueA", displayName: "A", hardcore: false, indexed: true }]);
      }
      if (cmd === "price_overview") {
        if (args.league === "LeagueA") {
          return Promise.resolve(args.category === "Currency" ? currencyOverview(1, 100) : categoryOverview(args.category));
        }
        return leagueB.promise;
      }
      return Promise.resolve(null);
    });

    const { prices, refreshPrices } = await import("./prices");
    await refreshPrices({ enabled: true, league: "LeagueA", units: ["exalted"] });
    expect(prices.snapshot?.league).toBe("LeagueA");

    // Switching to LeagueB clears LeagueA immediately so old prices aren't shown while B loads/fails.
    const runB = refreshPrices({ enabled: true, league: "LeagueB", units: ["exalted"] });
    expect(prices.snapshot).toBeNull();
    leagueB.reject(new Error("offline"));
    await runB;
    expect(prices.snapshot).toBeNull();
    expect(prices.error).toMatch(/no prices/);
  });

  it("reuses the in-flight promise for duplicate calls on the same league", async () => {
    const d = deferred<any>();
    let overviewCalls = 0;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "price_leagues") return Promise.resolve([]);
      if (cmd === "price_overview") {
        overviewCalls++;
        return d.promise;
      }
      return Promise.resolve(null);
    });

    const { refreshPrices } = await import("./prices");
    const p1 = refreshPrices({ enabled: true, league: "Standard", units: ["exalted"] });
    const p2 = refreshPrices({ enabled: true, league: "Standard", units: ["exalted"] });
    expect(p1).toBe(p2);
    d.resolve(currencyOverview());
    await p1;
    expect(overviewCalls).toBe(15);
  });

  it("does not poison cache when Currency fails and throttles retries without blocking force refresh", async () => {
    let failCurrency = true;
    let overviewCalls = 0;
    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "price_leagues") {
        return Promise.resolve([{ name: "Standard", displayName: "Standard", hardcore: false, indexed: true, url: "standard" }]);
      }
      if (cmd === "price_overview") {
        overviewCalls++;
        if (args.category === "Currency" && failCurrency) return Promise.reject("poe.ninja answered 503");
        return Promise.resolve(args.category === "Currency" ? currencyOverview(1, 120) : categoryOverview(args.category, 7));
      }
      return Promise.resolve(null);
    });

    const { prices, priceLabel, refreshPrices } = await import("./prices");
    await refreshPrices({ enabled: true, league: "Standard", units: ["exalted"] });

    // Currency failed -> must NOT cache broken snapshot with empty units as 15/15.
    expect(prices.snapshot).toBeNull();
    expect(store.get("lazypoe2-prices")).toBeUndefined();
    expect(prices.error).toBeTruthy();
    expect(overviewCalls).toBe(15);

    // Immediate non-forced refresh must be throttled (no retry storm).
    await refreshPrices({ enabled: true, league: "Standard", units: ["exalted"] });
    expect(overviewCalls).toBe(15);

    // Force refresh bypasses cooldown and succeeds once Currency is back.
    failCurrency = false;
    await refreshPrices({ enabled: true, league: "Standard", units: ["exalted"] }, true);
    expect(overviewCalls).toBe(30);
    expect(prices.snapshot?.categories).toBe(15);
    expect(priceLabel("Divine Orb", ["exalted"])).toBe("120 ex");
  });

  it("marks partial non-Currency failures below 15/15 and retries after cooldown instead of waiting an hour", async () => {
    let failRunes = true;
    let overviewCalls = 0;
    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "price_leagues") return Promise.resolve([]);
      if (cmd === "price_overview") {
        overviewCalls++;
        if (args.category === "Runes" && failRunes) return Promise.reject("timeout");
        return Promise.resolve(args.category === "Currency" ? currencyOverview(1, 100) : categoryOverview(args.category, 12));
      }
      return Promise.resolve(null);
    });

    const { prices, priceSourceLabel, refreshPrices } = await import("./prices");
    await refreshPrices({ enabled: true, league: "Standard", units: ["exalted"] });

    // Saved usable partial data, honestly marked 14/15 (not poisoned as 15/15) and NOT labelled cached.
    expect(prices.snapshot?.categories).toBe(14);
    expect(prices.cached).toBe(false);
    expect(priceSourceLabel(undefined, "Standard")).toBe("Price on poe.ninja (Standard)");
    expect(overviewCalls).toBe(15);

    // Within cooldown (1 min): no retry storm, and fresh partial prices still must NOT be marked cached.
    vi.advanceTimersByTime(60_000);
    await refreshPrices({ enabled: true, league: "Standard", units: ["exalted"] });
    expect(overviewCalls).toBe(15);
    expect(prices.cached).toBe(false);
    expect(priceSourceLabel(undefined, "Standard")).toBe("Price on poe.ninja (Standard)");

    // After 5 min cooldown (well before 1 hour MAX_AGE): retries the missing category alone and completes to 15/15.
    failRunes = false;
    vi.advanceTimersByTime(5 * 60_000);
    await refreshPrices({ enabled: true, league: "Standard", units: ["exalted"] });
    expect(overviewCalls).toBe(16);
    expect(prices.snapshot?.categories).toBe(15);
    expect(prices.snapshot?.missing).toEqual([]);
    expect(prices.snapshot?.values["Runes"]).toBe(12);
    expect(prices.cached).toBe(false);
  });

  it("on partial failure keeps the same league's earlier price of the failed category with its own age, takes the fresh rest and retries only that category after 5 min", async () => {
    let failRunes = false;
    let runesValue = 42;
    let overviewCalls = 0;
    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "price_leagues") {
        return Promise.resolve([{ name: "LiveLeague", displayName: "Live League", hardcore: false, indexed: true, url: "live" }]);
      }
      if (cmd === "price_overview") {
        overviewCalls++;
        if (args.category === "Runes" && failRunes) return Promise.reject("timeout");
        if (args.category === "Runes") return Promise.resolve(categoryOverview("Runes", runesValue));
        return Promise.resolve(args.category === "Currency" ? currencyOverview(1, 100) : categoryOverview(args.category, 12));
      }
      return Promise.resolve(null);
    });

    const { priceLabel, prices, priceSourceLabel, refreshPrices } = await import("./prices");

    // 1) Initial complete 15/15 fetch at t0.
    await refreshPrices({ enabled: true, league: "LiveLeague", units: ["exalted"] });
    const originalFetchedAt = prices.snapshot!.fetchedAt;
    expect(prices.snapshot?.categories).toBe(15);
    expect(priceLabel("Runes", ["exalted"])).toBe("42 ex");
    expect(prices.cached).toBe(false);
    expect(overviewCalls).toBe(15);

    // 2) Forced refresh 10 min later (well under 1h MAX_AGE) fails on Runes: the 14 fresh categories
    //    are taken, the earlier Runes price is kept and labelled with its own age (never as fresh).
    vi.advanceTimersByTime(10 * 60_000);
    const partialAt = Date.now();
    failRunes = true;
    await refreshPrices({ enabled: true, league: "LiveLeague", units: ["exalted"] }, true);
    expect(overviewCalls).toBe(30);
    expect(prices.snapshot?.categories).toBe(14);
    expect(prices.snapshot?.missing).toEqual(["Runes"]);
    expect(prices.snapshot?.fetchedAt).toBe(partialAt);
    expect(prices.snapshot?.staleAt).toEqual({ Runes: originalFetchedAt });
    expect(priceLabel("Runes", ["exalted"])).toBe("42 ex");
    expect(prices.cached).toBe(false);
    expect(prices.error).toBe("");
    expect(priceSourceLabel(undefined, "LiveLeague", "Runes")).toBe("Cached poe.ninja price (LiveLeague, 10 min ago)");
    expect(priceSourceLabel(undefined, "LiveLeague", "Essences")).toBe("Price on poe.ninja (LiveLeague)");
    const saved = JSON.parse(store.get("lazypoe2-prices")!);
    expect(saved.values["Runes"]).toBe(42);
    expect(saved.staleAt).toEqual({ Runes: originalFetchedAt });
    expect(saved.fetchedAt).toBe(partialAt);

    // 3) 1 min later (in cooldown): no refetch, the kept price keeps its age.
    vi.advanceTimersByTime(60_000);
    await refreshPrices({ enabled: true, league: "LiveLeague", units: ["exalted"] });
    expect(overviewCalls).toBe(30);
    expect(priceSourceLabel(undefined, "LiveLeague", "Runes")).toBe("Cached poe.ninja price (LiveLeague, 11 min ago)");

    // 4) 5 min after the partial fetch (only 15 min after originalFetchedAt < MAX_AGE!):
    //    retries Runes alone (1 request, not 15) without being blocked by MAX_AGE, then is complete.
    failRunes = false;
    runesValue = 55;
    vi.advanceTimersByTime(4 * 60_000);
    await refreshPrices({ enabled: true, league: "LiveLeague", units: ["exalted"] });
    expect(overviewCalls).toBe(31);
    expect(invokeMock.mock.calls[invokeMock.mock.calls.length - 1]).toEqual(["price_overview", { league: "LiveLeague", category: "Runes" }]);
    expect(prices.snapshot?.categories).toBe(15);
    expect(prices.snapshot?.missing).toEqual([]);
    expect(prices.snapshot?.staleAt).toEqual({});
    expect(prices.snapshot?.fetchedAt).toBe(partialAt);
    expect(priceLabel("Runes", ["exalted"])).toBe("55 ex");
    expect(priceSourceLabel(undefined, "LiveLeague", "Runes")).toBe("Price on poe.ninja (LiveLeague)");
    expect(prices.cached).toBe(false);
    expect(prices.error).toBe("");

    // 5) Complete again: the next full fetch is due an hour after the 14 fresh categories, not before.
    vi.advanceTimersByTime(30 * 60_000);
    await refreshPrices({ enabled: true, league: "LiveLeague", units: ["exalted"] });
    expect(overviewCalls).toBe(31);
    vi.advanceTimersByTime(30 * 60_000);
    await refreshPrices({ enabled: true, league: "LiveLeague", units: ["exalted"] });
    expect(overviewCalls).toBe(46);
  });

  it("does not freeze when one category fails for good: the others follow, its last price keeps its age, and only it is retried", async () => {
    let forgemarksDown = false;
    let essence = 10;
    const calls: string[] = [];
    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "price_leagues") {
        return Promise.resolve([{ name: "LiveLeague", displayName: "Live League", hardcore: false, indexed: true, url: "live" }]);
      }
      if (cmd === "price_overview") {
        calls.push(args.category);
        if (args.category === "Forgemarks" && forgemarksDown) return Promise.reject("poe.ninja answered 404");
        if (args.category === "Currency") return Promise.resolve(currencyOverview(1, 100));
        if (args.category === "Essences") return Promise.resolve(categoryOverview("Essence of Haste", essence));
        if (args.category === "Forgemarks") return Promise.resolve(categoryOverview("Forgemark", 7));
        return Promise.resolve(categoryOverview(args.category, 3));
      }
      return Promise.resolve(null);
    });
    const settings = { enabled: true, league: "LiveLeague", units: ["exalted" as const] };

    const { priceLabel, prices, priceSourceLabel, refreshPrices } = await import("./prices");
    await refreshPrices(settings);
    const t0 = Date.now();
    expect(calls.length).toBe(15);
    expect(prices.snapshot?.categories).toBe(15);

    // Forgemarks fails from now on; the essence's price moves. An item check every 5 minutes for 24 hours.
    forgemarksDown = true;
    essence = 99;
    let essenceAfterFirstHour: string | undefined;
    for (let i = 1; i <= 288; i++) {
      vi.advanceTimersByTime(5 * 60_000);
      await refreshPrices(settings);
      if (i === 12) essenceAfterFirstHour = priceLabel("Essence of Haste", ["exalted"]);
    }

    // Not frozen: the essence follows from the first hourly refresh on.
    expect(essenceAfterFirstHour).toBe("99 ex");
    expect(priceLabel("Essence of Haste", ["exalted"])).toBe("99 ex");
    expect(priceSourceLabel(undefined, "", "Essence of Haste")).toBe("Price on poe.ninja (LiveLeague)");
    expect(prices.snapshot?.fetchedAt).toBe(t0 + 24 * 60 * 60_000);
    // The failing category's last price stays, with the age it really has.
    expect(priceLabel("Forgemark", ["exalted"])).toBe("7 ex");
    expect(prices.snapshot?.staleAt).toEqual({ Forgemark: t0 });
    expect(priceSourceLabel(undefined, "", "Forgemark")).toBe("Cached poe.ninja price (LiveLeague, 24 h ago)");
    expect(prices.snapshot?.missing).toEqual(["Forgemarks"]);
    expect(prices.cached).toBe(false);
    // No request storm: all 15 once an hour (24 times), in between only Forgemarks every 5 minutes
    // (11 times an hour for 23 hours) instead of 15 categories every 5 minutes (over 4,000 requests).
    expect(calls.filter((c) => c !== "Forgemarks").length).toBe(14 + 24 * 14);
    expect(calls.filter((c) => c === "Forgemarks").length).toBe(1 + 24 + 23 * 11);
    expect(calls.length).toBe(628);
  });

  it("keeps the same league's earlier prices when another category fails on the next fetch (Runes, then Essences)", async () => {
    let failing = "Runes";
    let essence = 10;
    let overviewCalls = 0;
    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "price_leagues") return Promise.resolve([]);
      if (cmd === "price_overview") {
        overviewCalls++;
        if (args.category === failing) return Promise.reject("timeout");
        if (args.category === "Currency") return Promise.resolve(currencyOverview(1, 100));
        if (args.category === "Runes") return Promise.resolve(categoryOverview("Rune of Fire", 42));
        if (args.category === "Essences") return Promise.resolve(categoryOverview("Essence of Haste", essence));
        return Promise.resolve(categoryOverview(args.category, 3));
      }
      return Promise.resolve(null);
    });

    const { priceLabel, prices, priceSourceLabel, refreshPrices } = await import("./prices");
    // 1) Runes missing on the first fetch: nothing to keep for them yet.
    await refreshPrices({ enabled: true, league: "LeagueA", units: ["exalted"] });
    const t0 = Date.now();
    expect(prices.snapshot?.missing).toEqual(["Runes"]);
    expect(priceLabel("Rune of Fire", ["exalted"])).toBe("");
    expect(priceLabel("Essence of Haste", ["exalted"])).toBe("10 ex");

    // 2) Refreshed by hand 2 min later: Runes back, Essences fail. The essence price of t0 is kept, with its age.
    failing = "Essences";
    essence = 11;
    vi.advanceTimersByTime(2 * 60_000);
    await refreshPrices({ enabled: true, league: "LeagueA", units: ["exalted"] }, true);
    expect(overviewCalls).toBe(30);
    expect(prices.snapshot?.missing).toEqual(["Essences"]);
    expect(priceLabel("Rune of Fire", ["exalted"])).toBe("42 ex");
    expect(priceSourceLabel(undefined, "", "Rune of Fire")).toBe("Price on poe.ninja (LeagueA)");
    expect(priceLabel("Essence of Haste", ["exalted"])).toBe("10 ex");
    expect(prices.snapshot?.staleAt).toEqual({ "Essence of Haste": t0 });
    expect(priceSourceLabel(undefined, "", "Essence of Haste")).toBe("Cached poe.ninja price (LeagueA, 2 min ago)");
    // Kept across launches too, with the same age.
    expect(JSON.parse(store.get("lazypoe2-prices")!).staleAt).toEqual({ "Essence of Haste": t0 });

    // 3) 5 min later: only Essences asked again; it answers, so all is fresh and complete.
    failing = "";
    vi.advanceTimersByTime(5 * 60_000);
    await refreshPrices({ enabled: true, league: "LeagueA", units: ["exalted"] });
    expect(overviewCalls).toBe(31);
    expect(priceLabel("Essence of Haste", ["exalted"])).toBe("11 ex");
    expect(priceSourceLabel(undefined, "", "Essence of Haste")).toBe("Price on poe.ninja (LeagueA)");
    expect(prices.snapshot?.categories).toBe(15);

    // 4) Another league with Essences failing: LeagueA's essence price is never carried over.
    failing = "Essences";
    await refreshPrices({ enabled: true, league: "LeagueB", units: ["exalted"] });
    expect(prices.snapshot?.league).toBe("LeagueB");
    expect(priceLabel("Essence of Haste", ["exalted"])).toBe("");
    expect(prices.snapshot?.staleAt).toEqual({});
  });

  it("another window's newer partial fetch is shown here too, the prices it kept with their age", async () => {
    let forgemarksDown = false;
    let essence = 10;
    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "price_leagues") return Promise.resolve([{ name: "LiveLeague", displayName: "Live League", hardcore: false, indexed: true, url: "live" }]);
      if (cmd === "price_overview") {
        if (args.category === "Forgemarks" && forgemarksDown) return Promise.reject("poe.ninja answered 404");
        if (args.category === "Currency") return Promise.resolve(currencyOverview(1, 100));
        if (args.category === "Essences") return Promise.resolve(categoryOverview("Essence of Haste", essence));
        if (args.category === "Forgemarks") return Promise.resolve(categoryOverview("Forgemark", 7));
        return Promise.resolve(categoryOverview(args.category, 3));
      }
      return Promise.resolve(null);
    });
    const settings = { enabled: true, league: "LiveLeague", units: ["exalted" as const] };
    // Two windows (the options, the overlay): each its own module, one shared storage.
    const a = await import("./prices");
    await a.refreshPrices(settings);
    const t0 = Date.now();
    vi.resetModules();
    const b = await import("./prices");
    await b.refreshPrices(settings);
    expect(b.prices.snapshot?.fetchedAt).toBe(t0);
    expect(b.prices.snapshot?.categories).toBe(15);

    // An hour later, window A refreshes: 14 of 15 categories, Forgemarks down.
    forgemarksDown = true;
    essence = 99;
    vi.advanceTimersByTime(60 * 60_000);
    await a.refreshPrices(settings);
    expect(a.prices.snapshot?.missing).toEqual(["Forgemarks"]);
    storageListeners.forEach((fn) => fn({ key: "lazypoe2-prices" }));

    // Window B shows the same as A: the new essence price, the forgemark's with its real age.
    expect(b.priceLabel("Essence of Haste", ["exalted"])).toBe("99 ex");
    expect(b.priceSourceLabel(undefined, "", "Essence of Haste")).toBe("Price on poe.ninja (LiveLeague)");
    expect(b.priceLabel("Forgemark", ["exalted"])).toBe("7 ex");
    expect(b.prices.snapshot?.staleAt).toEqual({ Forgemark: t0 });
    expect(b.priceSourceLabel(undefined, "", "Forgemark")).toBe("Cached poe.ninja price (LiveLeague, 1 h ago)");
    expect(b.prices.cached).toBe(false);
  });

  it("a window with a complete snapshot takes another window's newer partial one before refreshing, its own prices filling the gaps", async () => {
    invokeMock.mockImplementation(() => Promise.reject("must not fetch"));
    const t0 = Date.now();
    const complete = {
      league: "LiveLeague", fetchedAt: t0, values: { "Exalted Orb": 1, "Divine Orb": 100, Forgemark: 7, "Essence of Haste": 10 },
      units: { exalted: 1, divine: 100 }, categories: 15, trends: {}, pages: {}, missing: [], staleAt: {},
    };
    store.set("lazypoe2-prices", JSON.stringify(complete));
    const { priceLabel, prices, priceSourceLabel, refreshPrices } = await import("./prices");
    // A partial fetch from a version without kept prices (no `missing`) never replaces complete ones.
    vi.advanceTimersByTime(10 * 60_000);
    store.set("lazypoe2-prices", JSON.stringify({ league: "LiveLeague", fetchedAt: Date.now(), values: { "Essence of Haste": 1 }, units: { exalted: 1 }, categories: 14, trends: {}, pages: {} }));
    await refreshPrices({ enabled: true, league: "LiveLeague", units: ["exalted"] });
    expect(priceLabel("Essence of Haste", ["exalted"])).toBe("10 ex");
    vi.advanceTimersByTime(20 * 60_000);
    // Another window saved a newer fetch without Forgemarks and without the forgemark's price (nothing kept).
    const partial = { ...complete, fetchedAt: Date.now(), values: { "Exalted Orb": 1, "Divine Orb": 100, "Essence of Haste": 12 }, categories: 14, missing: ["Forgemarks"] };
    store.set("lazypoe2-prices", JSON.stringify(partial));
    await refreshPrices({ enabled: true, league: "LiveLeague", units: ["exalted"] });
    expect(priceLabel("Essence of Haste", ["exalted"])).toBe("12 ex");
    expect(priceLabel("Forgemark", ["exalted"])).toBe("7 ex");
    expect(priceSourceLabel(undefined, "", "Forgemark")).toBe("Cached poe.ninja price (LiveLeague, 30 min ago)");
    expect(prices.snapshot?.missing).toEqual(["Forgemarks"]);
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it.each(["HTTP error", "empty response", "zero rates"])("Currency %s: retry only Currency until rates return", async (failure) => {
    let currencyDown = false;
    const calls: string[] = [];
    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "price_leagues") return Promise.resolve([{ name: "LiveLeague", displayName: "Live League", hardcore: false, indexed: true, url: "live" }]);
      if (cmd === "price_overview") {
        calls.push(`${args.league}:${args.category}`);
        if (args.category === "Currency") {
          if (!currencyDown) return Promise.resolve(currencyOverview(1, 120));
          if (failure === "HTTP error") return Promise.reject("poe.ninja answered 503");
          return Promise.resolve(failure === "empty response" ? { items: [], lines: [] } : currencyOverview(0, 0));
        }
        return Promise.resolve(categoryOverview(args.category, 5));
      }
      return Promise.resolve(null);
    });
    const settings = { enabled: true, league: "LiveLeague", units: ["exalted" as const] };
    const { priceLabel, prices, priceSourceLabel, refreshPrices } = await import("./prices");
    await refreshPrices(settings);
    const t0 = Date.now();
    expect(calls.length).toBe(15);

    // An hour later Currency goes down for two hours; an item check every 5 minutes.
    currencyDown = true;
    vi.advanceTimersByTime(60 * 60_000);
    for (let i = 0; i < 24; i++) {
      await refreshPrices(settings);
      vi.advanceTimersByTime(5 * 60_000);
    }
    // The hourly refresh (15), then Currency alone after each cooldown: no other category asked again.
    expect(calls.slice(15, 30).length).toBe(15);
    expect(calls.slice(30).every((c) => c === "LiveLeague:Currency")).toBe(true);
    expect(calls.length).toBe(15 + 15 + 23);
    // The last prices stay, shown as cached with their real age.
    expect(priceLabel("Divine Orb", ["exalted"])).toBe("120 ex");
    expect(prices.cached).toBe(true);
    expect(prices.snapshot?.fetchedAt).toBe(t0);
    expect(priceSourceLabel(undefined, "", "Divine Orb")).toBe("Cached poe.ninja price (LiveLeague, 3 h ago)");

    // Back: Currency first, then the 14 other categories, all fresh.
    currencyDown = false;
    await refreshPrices(settings);
    expect(calls.length).toBe(15 + 15 + 23 + 15);
    expect(prices.snapshot?.categories).toBe(15);
    expect(prices.snapshot?.fetchedAt).toBe(Date.now());
    expect(prices.cached).toBe(false);
    expect(prices.error).toBe("");

    // Down again in another league: per league, and a refresh by hand still asks for everything.
    currencyDown = true;
    const other = { ...settings, league: "OtherLeague" };
    await refreshPrices(other);
    vi.advanceTimersByTime(5 * 60_000);
    await refreshPrices(other);
    await refreshPrices(other, true);
    const otherCalls = calls.filter((c) => c.startsWith("OtherLeague:"));
    expect(otherCalls.length).toBe(15 + 1 + 15);
  });

  it("never carries prices from another league into a partial fetch after switching leagues", async () => {
    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "price_leagues") return Promise.resolve([]);
      if (cmd === "price_overview") {
        if (args.league === "LeagueB" && args.category === "Runes") return Promise.reject("timeout");
        if (args.category === "Runes") return Promise.resolve(categoryOverview("Runes", 42));
        return Promise.resolve(
          args.category === "Currency" ? currencyOverview(1, args.league === "LeagueA" ? 100 : 200) : categoryOverview(args.category, 10),
        );
      }
      return Promise.resolve(null);
    });

    const { priceLabel, prices, refreshPrices } = await import("./prices");
    await refreshPrices({ enabled: true, league: "LeagueA", units: ["exalted"] });
    expect(priceLabel("Runes", ["exalted"])).toBe("42 ex");

    await refreshPrices({ enabled: true, league: "LeagueB", units: ["exalted"] });
    expect(prices.snapshot?.league).toBe("LeagueB");
    expect(prices.snapshot?.categories).toBe(14);
    expect(priceLabel("Runes", ["exalted"])).toBe("");
    expect(priceLabel("Divine Orb", ["exalted"])).toBe("200 ex");
    expect(prices.cached).toBe(false);
  });

  it("auto -> explicit B: late automatic league resolution or failure never overwrites B", async () => {
    const leaguesDeferred = deferred<any[]>();
    let leaguesCalls = 0;
    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "price_leagues") {
        leaguesCalls++;
        if (leaguesCalls === 1) return leaguesDeferred.promise;
        return Promise.resolve([
          { name: "LeagueA", displayName: "League A", hardcore: false, indexed: true, url: "leaguea" },
          { name: "LeagueB", displayName: "League B", hardcore: false, indexed: true, url: "leagueb" },
        ]);
      }
      if (cmd === "price_overview") {
        return Promise.resolve(
          args.category === "Currency" ? currencyOverview(1, args.league === "LeagueB" ? 250 : 999) : categoryOverview(`${args.league}-${args.category}`, 10),
        );
      }
      return Promise.resolve(null);
    });

    const { prices, refreshPrices } = await import("./prices");

    // Start automatic league refresh (pending price_leagues).
    const autoRun = refreshPrices({ enabled: true, league: "", units: ["exalted"] });
    await Promise.resolve();

    // User switches to explicit LeagueB before auto resolves.
    await refreshPrices({ enabled: true, league: "LeagueB", units: ["exalted"] });
    expect(prices.snapshot?.league).toBe("LeagueB");
    expect(prices.snapshot?.values["Divine Orb"]).toBe(250);

    // Late auto resolution returns LeagueA: must NOT overwrite LeagueB.
    leaguesDeferred.resolve([{ name: "LeagueA", displayName: "League A", hardcore: false, indexed: true }]);
    await autoRun;
    expect(prices.snapshot?.league).toBe("LeagueB");
    expect(prices.snapshot?.values["Divine Orb"]).toBe(250);
  });

  it("auto -> explicit B: late automatic league failure never clears B or sets error", async () => {
    const leaguesDeferred = deferred<any[]>();
    let leaguesCalls = 0;
    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "price_leagues") {
        leaguesCalls++;
        return leaguesCalls === 1 ? leaguesDeferred.promise : Promise.resolve([]);
      }
      if (cmd === "price_overview") {
        return Promise.resolve(args.category === "Currency" ? currencyOverview(1, 250) : categoryOverview(`${args.league}-${args.category}`, 10));
      }
      return Promise.resolve(null);
    });

    const { prices, refreshPrices } = await import("./prices");

    const autoRun = refreshPrices({ enabled: true, league: "", units: ["exalted"] });
    await Promise.resolve();

    await refreshPrices({ enabled: true, league: "LeagueB", units: ["exalted"] });
    expect(prices.snapshot?.league).toBe("LeagueB");

    leaguesDeferred.reject(new Error("timeout"));
    await autoRun;
    expect(prices.snapshot?.league).toBe("LeagueB");
    expect(prices.error).toBe("");
  });

  it("A -> failed auto: clears old A snapshot instead of displaying unrelated cached prices", async () => {
    let failLeagues = true;
    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "price_leagues") {
        return failLeagues ? Promise.reject(new Error("network down")) : Promise.resolve([{ name: "LeagueA", displayName: "A", hardcore: false, indexed: true }]);
      }
      if (cmd === "price_overview") {
        return Promise.resolve(args.category === "Currency" ? currencyOverview(1, 100) : categoryOverview(args.category, 10));
      }
      return Promise.resolve(null);
    });

    const { prices, refreshPrices } = await import("./prices");

    await refreshPrices({ enabled: true, league: "LeagueA", units: ["exalted"] });
    expect(prices.snapshot?.league).toBe("LeagueA");

    // Switch to automatic while league resolution fails: old LeagueA prices must be cleared.
    await refreshPrices({ enabled: true, league: "", units: ["exalted"] });
    expect(prices.snapshot).toBeNull();
    expect(prices.error).toMatch(/network down/);

    // Once league resolution recovers after cooldown and resolves to LeagueA, valid cached snapshot is adopted without refetching.
    failLeagues = false;
    vi.advanceTimersByTime(5 * 60_000);
    const callsBefore = invokeMock.mock.calls.filter(([cmd]) => cmd === "price_overview").length;
    await refreshPrices({ enabled: true, league: "", units: ["exalted"] });
    expect(prices.snapshot?.league).toBe("LeagueA");
    expect(prices.cached).toBe(false);
    expect(prices.error).toBe("");
    expect(invokeMock.mock.calls.filter(([cmd]) => cmd === "price_overview").length).toBe(callsBefore);
  });

  it("disabled -> moving to B: clears old A snapshot and ignores storage events while disabled", async () => {
    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "price_leagues") return Promise.resolve([]);
      if (cmd === "price_overview") {
        return Promise.resolve(args.category === "Currency" ? currencyOverview(1, 100) : categoryOverview(args.category, 10));
      }
      return Promise.resolve(null);
    });

    const { prices, refreshPrices } = await import("./prices");

    await refreshPrices({ enabled: true, league: "LeagueA", units: ["exalted"] });
    expect(prices.snapshot?.league).toBe("LeagueA");

    // Prices disabled and league moved to LeagueB: MarketView must not still display LeagueA.
    await refreshPrices({ enabled: false, league: "LeagueB", units: ["exalted"] });
    expect(prices.snapshot).toBeNull();

    // Storage event for LeagueA must not repopulate snapshot while disabled.
    storageListeners.forEach((fn) => fn({ key: "lazypoe2-prices" }));
    expect(prices.snapshot).toBeNull();
  });

  it("keeps cached snapshot usable and marked cached on offline auto startup without claiming it as current league", async () => {
    const fetchedAt = Date.now() - 2 * 60 * 60 * 1000;
    store.set(
      "lazypoe2-prices",
      JSON.stringify({
        league: "PreviousLeague",
        fetchedAt,
        values: { "Exalted Orb": 1, "Divine Orb": 4 },
        units: { exalted: 1 },
        categories: 15,
        trends: {},
        pages: {},
      }),
    );
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "price_leagues") return Promise.reject(new Error("poe.ninja 503"));
      return Promise.resolve(null);
    });

    const { createLeagueResolver, priceLabel, prices, refreshPrices } = await import("./prices");
    await refreshPrices({ enabled: true, league: "", units: ["exalted"] });

    // Last valid snapshot remains usable and visibly flagged as cached with its real league & age.
    expect(prices.snapshot?.league).toBe("PreviousLeague");
    expect(prices.snapshot?.fetchedAt).toBe(fetchedAt);
    expect(priceLabel("Divine Orb", ["exalted"])).toBe("4 ex");
    expect((prices as { cached?: boolean }).cached).toBe(true);
    expect(prices.error).toMatch(/503/);
    expect(prices.leagues).toEqual([]);

    // Never outputs the cached league as the current live league.
    const resolver = createLeagueResolver();
    await resolver.refresh("");
    expect(resolver.league.value).toBe("Standard");

    // Storage event for another league must not overwrite the offline snapshot while targetLeague is unknown.
    store.set(
      "lazypoe2-prices",
      JSON.stringify({ league: "OtherLeague", fetchedAt: Date.now(), values: { "Divine Orb": 99 }, units: { exalted: 1 } }),
    );
    storageListeners.forEach((fn) => fn({ key: "lazypoe2-prices" }));
    expect(prices.snapshot?.league).toBe("PreviousLeague");

    // Switching to explicit LeagueB must clear PreviousLeague immediately (no foreign snapshot).
    const runB = refreshPrices({ enabled: true, league: "LeagueB", units: ["exalted"] });
    expect(prices.snapshot).toBeNull();
    await runB;
    expect(prices.snapshot).toBeNull();
  });

  it("coalesces concurrent price_leagues calls, cools down repeated failures, and allows manual force recovery", async () => {
    const firstAttempt = deferred<any[]>();
    let leagueCalls = 0;
    let offline = true;
    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "price_leagues") {
        leagueCalls++;
        if (leagueCalls === 1) return firstAttempt.promise;
        if (offline) return Promise.reject(new Error("offline"));
        return Promise.resolve([{ name: "LiveLeague", displayName: "Live League", hardcore: false, indexed: true, url: "live" }]);
      }
      if (cmd === "price_overview") {
        return Promise.resolve(args.category === "Currency" ? currencyOverview(1, 150) : categoryOverview(args.category, 5));
      }
      return Promise.resolve(null);
    });

    const { createLeagueResolver, loadLeagues, prices, refreshPrices } = await import("./prices");
    const resolver = createLeagueResolver();

    // Concurrent lookups from multiple callers coalesce into one price_leagues call.
    const p1 = refreshPrices({ enabled: true, league: "", units: ["exalted"] });
    const p2 = loadLeagues().catch(() => []);
    const p3 = resolver.refresh("");
    expect(leagueCalls).toBe(1);

    firstAttempt.reject(new Error("offline"));
    await Promise.all([p1, p2, p3]);
    expect(leagueCalls).toBe(1);

    // Repeated non-forced refreshes within cooldown must not storm price_leagues.
    for (let i = 0; i < 5; i++) {
      await refreshPrices({ enabled: true, league: "", units: ["exalted"] });
    }
    expect(leagueCalls).toBe(1);

    // Manual forced refresh bypasses cooldown and recovers once API is back.
    offline = false;
    await refreshPrices({ enabled: true, league: "", units: ["exalted"] }, true);
    expect(leagueCalls).toBe(2);
    expect(prices.snapshot?.league).toBe("LiveLeague");
    expect(prices.cached).toBe(false);
    expect(prices.error).toBe("");
  });

  it("handles overlapping switches, offline recovery to a new league, and storage events cleanly", async () => {
    const oldFetchedAt = Date.now() - 90 * 60 * 1000;
    store.set(
      "lazypoe2-prices",
      JSON.stringify({
        league: "OldLeague",
        fetchedAt: oldFetchedAt,
        values: { "Exalted Orb": 1, "Divine Orb": 5 },
        units: { exalted: 1 },
        categories: 15,
        trends: {},
        pages: {},
      }),
    );

    let leaguesOffline = true;
    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "price_leagues") {
        if (leaguesOffline) return Promise.reject(new Error("offline"));
        return Promise.resolve([{ name: "NewLeague", displayName: "New League", hardcore: false, indexed: true, url: "new" }]);
      }
      if (cmd === "price_overview") {
        return Promise.resolve(
          args.category === "Currency" ? currencyOverview(1, args.league === "NewLeague" ? 200 : 100) : categoryOverview(args.category, 8),
        );
      }
      return Promise.resolve(null);
    });

    const { prices, refreshPrices } = await import("./prices");

    // 1) Offline auto startup keeps OldLeague as cached.
    await refreshPrices({ enabled: true, league: "", units: ["exalted"] });
    expect(prices.snapshot?.league).toBe("OldLeague");
    expect(prices.cached).toBe(true);

    // 2) Recovery resolves NewLeague: replaces OldLeague completely and clears cached/error.
    leaguesOffline = false;
    await refreshPrices({ enabled: true, league: "", units: ["exalted"] }, true);
    expect(prices.snapshot?.league).toBe("NewLeague");
    expect(prices.snapshot?.values["Divine Orb"]).toBe(200);
    expect(prices.cached).toBe(false);
    expect(prices.error).toBe("");

    // 3) Storage event with a fresher snapshot for the active league updates snapshot; older or other-league ignored.
    const newerAt = Date.now() + 10_000;
    store.set(
      "lazypoe2-prices",
      JSON.stringify({ league: "NewLeague", fetchedAt: newerAt, values: { "Divine Orb": 222 }, units: { exalted: 1 } }),
    );
    storageListeners.forEach((fn) => fn({ key: "lazypoe2-prices" }));
    expect(prices.snapshot?.values["Divine Orb"]).toBe(222);

    store.set(
      "lazypoe2-prices",
      JSON.stringify({ league: "NewLeague", fetchedAt: oldFetchedAt, values: { "Divine Orb": 1 }, units: { exalted: 1 } }),
    );
    storageListeners.forEach((fn) => fn({ key: "lazypoe2-prices" }));
    expect(prices.snapshot?.values["Divine Orb"]).toBe(222);

    // 4) Disabling while cached/loaded clears snapshot and never re-shows on storage event.
    await refreshPrices({ enabled: false, league: "", units: ["exalted"] });
    expect(prices.snapshot).toBeNull();
    expect(prices.cached).toBe(false);
    store.set(
      "lazypoe2-prices",
      JSON.stringify({ league: "NewLeague", fetchedAt: newerAt + 1000, values: { "Divine Orb": 333 }, units: { exalted: 1 } }),
    );
    storageListeners.forEach((fn) => fn({ key: "lazypoe2-prices" }));
    expect(prices.snapshot).toBeNull();
  });

  it("formats cached price labels consistently in EN and FR with league and age", async () => {
    const now = Date.now();
    store.set(
      "lazypoe2-prices",
      JSON.stringify({
        league: "Fate of the Vaal",
        fetchedAt: now - 3 * 60 * 60 * 1000,
        values: { "Divine Orb": 4 },
        units: { exalted: 1 },
      }),
    );
    invokeMock.mockImplementation((cmd: string) =>
      cmd === "price_leagues" ? Promise.reject(new Error("offline")) : Promise.resolve(null),
    );

    const { priceSourceLabel, refreshPrices, snapshotAge } = await import("./prices");
    const { language, t } = await import("./i18n");

    await refreshPrices({ enabled: true, league: "", units: ["exalted"] });

    language.value = "en";
    expect(snapshotAge(now - 20_000, t, now)).toBe("<1 min ago");
    expect(snapshotAge(now - 15 * 60_000, t, now)).toBe("15 min ago");
    expect(snapshotAge(now - 3 * 60 * 60_000, t, now)).toBe("3 h ago");
    expect(snapshotAge(now - 3 * 24 * 60 * 60_000, t, now)).toBe("3 d ago");
    expect(priceSourceLabel(t, "Standard", undefined, now)).toBe("Cached poe.ninja price (Fate of the Vaal, 3 h ago)");

    language.value = "fr";
    expect(snapshotAge(now - 20_000, t, now)).toBe("il y a <1 min");
    expect(snapshotAge(now - 15 * 60_000, t, now)).toBe("il y a 15 min");
    expect(snapshotAge(now - 3 * 60 * 60_000, t, now)).toBe("il y a 3 h");
    expect(snapshotAge(now - 3 * 24 * 60 * 60_000, t, now)).toBe("il y a 3 j");
    expect(priceSourceLabel(t, "Standard", undefined, now)).toBe("Prix poe.ninja en cache (Fate of the Vaal, il y a 3 h)");
    language.value = "en";
  });
});

describe("createLeagueResolver", () => {
  it("ignores late automatic league resolution and late failure after switching to explicit B", async () => {
    const { createLeagueResolver } = await import("./prices");

    // 1) Late success for A must not overwrite explicit B.
    const slowAuto = deferred<string>();
    const resolver = createLeagueResolver(() => slowAuto.promise);

    const autoRun = resolver.refresh("");
    await resolver.refresh("LeagueB");
    expect(resolver.league.value).toBe("LeagueB");

    slowAuto.resolve("LeagueA");
    await autoRun;
    expect(resolver.league.value).toBe("LeagueB");

    // 2) Late failure for auto must not reset explicit B to Standard.
    const failingAuto = deferred<string>();
    const resolver2 = createLeagueResolver(() => failingAuto.promise);

    const failRun = resolver2.refresh("");
    await resolver2.refresh("LeagueB");
    expect(resolver2.league.value).toBe("LeagueB");

    failingAuto.reject(new Error("offline"));
    await failRun;
    expect(resolver2.league.value).toBe("LeagueB");
  });

  it("falls back to Standard when switching from A to a failing automatic league", async () => {
    const { createLeagueResolver } = await import("./prices");
    const resolver = createLeagueResolver(() => Promise.reject(new Error("offline")));

    await resolver.refresh("LeagueA");
    expect(resolver.league.value).toBe("LeagueA");

    await resolver.refresh("");
    expect(resolver.league.value).toBe("Standard");
  });

  it("recovers from offline start before cooldown on forced user action while throttling normal refreshes and deduplicating concurrent requests", async () => {
    vi.resetModules();
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-04-01T12:00:00Z"));
    invokeMock.mockReset();

    let offline = true;
    let leagueCalls = 0;
    const secondCall = deferred<any[]>();
    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "price_leagues") {
        leagueCalls++;
        if (offline) return Promise.reject(new Error("offline"));
        if (leagueCalls === 2) return secondCall.promise;
        return Promise.resolve([{ name: "LiveLeague", displayName: "Live League", hardcore: false, indexed: true, url: "live" }]);
      }
      if (cmd === "price_overview") {
        return Promise.resolve(args.category === "Currency" ? currencyOverview(1, 150) : categoryOverview(args.category, 5));
      }
      return Promise.resolve(null);
    });

    try {
      const { createLeagueResolver, refreshPrices } = await import("./prices");
      const resolver = createLeagueResolver();

      // Offline startup: falls back to Standard with a single coalesced price_leagues request.
      await Promise.all([
        resolver.refresh(""),
        refreshPrices({ enabled: true, league: "", units: ["exalted"] }),
      ]);
      expect(resolver.league.value).toBe("Standard");
      expect(leagueCalls).toBe(1);

      // 1 min later (still within 5-min cooldown), network is back:
      // normal event refreshes (e.g., showing another item) must stay throttled.
      offline = false;
      vi.advanceTimersByTime(60_000);
      await resolver.refresh("");
      await refreshPrices({ enabled: true, league: "", units: ["exalted"] });
      expect(resolver.league.value).toBe("Standard");
      expect(leagueCalls).toBe(1);

      // Direct user actions (force=true) bypass cooldown and coalesce concurrent requests into one lookup.
      const r1 = resolver.refresh("", true);
      const r2 = resolver.refresh("", true);
      const p1 = refreshPrices({ enabled: true, league: "", units: ["exalted"] });
      expect(leagueCalls).toBe(2);

      secondCall.resolve([{ name: "LiveLeague", displayName: "Live League", hardcore: false, indexed: true, url: "live" }]);
      await Promise.all([r1, r2, p1]);
      expect(resolver.league.value).toBe("LiveLeague");
      expect(leagueCalls).toBe(2);

      // Further refreshes reuse cached leagues with zero extra price_leagues calls.
      await resolver.refresh("");
      await resolver.refresh("", true);
      expect(resolver.league.value).toBe("LiveLeague");
      expect(leagueCalls).toBe(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it("updates automatic trade league once prices recover after cooldown, while manual league still wins over late responses", async () => {
    vi.resetModules();
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-04-01T12:00:00Z"));
    invokeMock.mockReset();

    let offline = true;
    let leagueCalls = 0;
    const lateAuto = deferred<any[]>();
    let holdNextLeague = false;
    invokeMock.mockImplementation((cmd: string, args: any) => {
      if (cmd === "price_leagues") {
        leagueCalls++;
        if (offline) return Promise.reject(new Error("offline"));
        if (holdNextLeague) return lateAuto.promise;
        return Promise.resolve([{ name: "LiveLeague", displayName: "Live League", hardcore: false, indexed: true, url: "live" }]);
      }
      if (cmd === "price_overview") {
        return Promise.resolve(args.category === "Currency" ? currencyOverview(1, 180) : categoryOverview(args.category, 8));
      }
      return Promise.resolve(null);
    });

    try {
      const { createLeagueResolver, prices, refreshPrices } = await import("./prices");
      const resolver = createLeagueResolver();

      // Offline startup.
      await resolver.refresh("");
      expect(resolver.league.value).toBe("Standard");
      expect(leagueCalls).toBe(1);

      // After 6 min (past cooldown), network is back and price refresh succeeds:
      // automatic trade league immediately matches resolved price league.
      offline = false;
      vi.advanceTimersByTime(6 * 60_000);
      await refreshPrices({ enabled: true, league: "", units: ["exalted"] });
      expect(prices.snapshot?.league).toBe("LiveLeague");
      expect(resolver.league.value).toBe("LiveLeague");
      expect(leagueCalls).toBe(2);

      // Manual explicit league always overrides automatic live leagues.
      await resolver.refresh("ManualLeague");
      expect(resolver.league.value).toBe("ManualLeague");

      // Switching back to automatic reuses already-loaded live leagues with no extra request.
      await resolver.refresh("");
      expect(resolver.league.value).toBe("LiveLeague");
      expect(leagueCalls).toBe(2);
    } finally {
      vi.useRealTimers();
    }

    // Separate run: slow forced auto lookup interrupted by manual league selection -> manual wins even after live leagues load.
    vi.resetModules();
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-04-01T12:00:00Z"));
    offline = false;
    holdNextLeague = true;
    try {
      const { createLeagueResolver } = await import("./prices");
      const resolver = createLeagueResolver();
      const pendingAuto = resolver.refresh("", true);
      await resolver.refresh("ManualLeague");
      expect(resolver.league.value).toBe("ManualLeague");

      lateAuto.resolve([{ name: "LiveLeague", displayName: "Live League", hardcore: false, indexed: true, url: "live" }]);
      await pendingAuto;
      expect(resolver.league.value).toBe("ManualLeague");
    } finally {
      vi.useRealTimers();
    }
  });
});

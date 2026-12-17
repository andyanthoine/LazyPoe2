// Currency prices from poe.ninja (public PoE2 economy API), fetched by the backend.
// Refreshed at most once an hour per league; the last prices are kept between launches.
import { computed, reactive, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { debugLog } from "./debug";
import type { Settings } from "./settings";

export interface PriceLeague {
  name: string;
  displayName: string;
  hardcore: boolean;
  indexed: boolean;
  /** The league in poe.ninja's page addresses ("conquerorsofwraeclast"). */
  url?: string;
}

export type PriceUnit = "exalted" | "chaos" | "divine";
export const PRICE_UNITS: { id: PriceUnit; name: string; short: string }[] = [
  { id: "exalted", name: "Exalted Orb", short: "ex" },
  { id: "chaos", name: "Chaos Orb", short: "c" },
  { id: "divine", name: "Divine Orb", short: "div" },
];

/** Overviews read: every category of poe.ninja's PoE2 economy (must match prices.rs). */
const CATEGORIES = ["Currency", "Fragments", "Abyss", "UncutGems", "LineageSupportGems", "Essences", "SoulCores", "Idols", "Runes", "Ritual", "Expedition", "Delirium", "Breach", "Verisium", "Forgemarks"];
/** Each category's part of poe.ninja's page addresses (Forgemarks: not known, no page). */
const CATEGORY_PAGES: Record<string, string> = {
  Currency: "currency", Fragments: "fragments", Abyss: "abyssal-bones", UncutGems: "uncut-gems",
  LineageSupportGems: "lineage-support-gems", Essences: "essences", SoulCores: "soul-cores", Idols: "idols",
  Runes: "runes", Ritual: "omens", Expedition: "expedition", Delirium: "liquid-emotions",
  Breach: "breach-catalyst", Verisium: "verisium",
};
const MAX_AGE = 60 * 60 * 1000;
/** Cooldown after a failed or partial refresh so repeated item checks don't storm poe.ninja. */
const RETRY_COOLDOWN = 5 * 60 * 1000;
const STORAGE_KEY = "lazypoe2-prices";

interface Overview {
  items?: { id: string; name: string; detailsId?: string }[];
  lines?: {
    id: string;
    primaryValue: number;
    volumePrimaryValue?: number;
    sparkline?: { totalChange?: number; data?: (number | null)[] };
  }[];
}
interface Snapshot {
  league: string;
  fetchedAt: number;
  /** Value of each item, by English name, in the league's primary currency. */
  values: Record<string, number>;
  /** Value of each price unit in that same currency. */
  units: Partial<Record<PriceUnit, number>>;
  /** How many categories it was fetched from: fewer than now, it is fetched again. */
  categories?: number;
  /** By name: the last 7 days (change in % each day, from the first known one) and the trade volume an hour. */
  trends?: Record<string, Trend>;
  /** The league in poe.ninja's page addresses. */
  leagueUrl?: string;
  /** By name: the item's page on poe.ninja, after the league ("currency/divine-orb"). */
  pages?: Record<string, string>;
  /** Categories that failed: asked again alone after the cooldown, all categories again after an hour. */
  missing?: string[];
  /** By name: when a price kept from an earlier fetch of this league was fetched (its category failed since). */
  staleAt?: Record<string, number>;
}

export interface Trend {
  /** Change over the 7 days, in %. */
  change: number;
  /** Change each day, in % (null: no data that day). */
  days: (number | null)[];
  /** Traded an hour, in the league's primary currency. */
  volume?: number;
}

const hasUnits = (s: Snapshot | null | undefined): s is Snapshot => !!s && Object.keys(s.units ?? {}).length > 0;
const isCompleteSnapshot = (s: Snapshot | null | undefined, league: string): s is Snapshot =>
  hasUnits(s) && s.league === league && s.categories === CATEGORIES.length && !!s.trends && !!s.pages;

function loadSnapshot(): Snapshot | null {
  try {
    const parsed = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "null") as Snapshot | null;
    return hasUnits(parsed) ? parsed : null;
  } catch {
    return null;
  }
}

function saveSnapshot(snapshot: Snapshot) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(snapshot));
  } catch {
    // Ignore storage errors (private mode, tests without storage).
  }
}

export const prices = reactive<{ snapshot: Snapshot | null; leagues: PriceLeague[]; error: string; cached: boolean }>({
  snapshot: loadSnapshot(),
  leagues: [],
  error: "",
  cached: false,
});

let activeSeq = 0;
let enabled = true;
let targetKey: string | null = null;
let targetLeague: string | null = null;
let inflight: { seq: number; leagueKey: string; force: boolean; promise: Promise<void> } | null = null;
let leaguesInflight: Promise<PriceLeague[]> | null = null;
let leaguesRetryAfter = 0;
let lastLeaguesError = "";
const retryAfter = new Map<string, number>();
/** Leagues whose last fetch had no conversion rates (Currency failed): Currency is asked alone first. */
const unitsMissing = new Set<string>();

/**
 * Adds to `next` (a fetch of `base`'s league, with categories missing) the prices of `base` it
 * lacks, each with the time it was fetched, so an old price is never shown as fresh; a price `next`
 * kept from a fetch older than `base`'s gives way to `base`'s. Complete, `next` keeps none older than
 * itself (gone from poe.ninja).
 */
function keepEarlier(next: Snapshot, base: Snapshot) {
  const staleAt = (next.staleAt ??= {});
  const trends = (next.trends ??= {});
  const pages = (next.pages ??= {});
  for (const [name, value] of Object.entries(base.values)) {
    const at = base.staleAt?.[name] ?? base.fetchedAt;
    const keptAt = staleAt[name];
    if (name in next.values && (keptAt === undefined || keptAt >= at)) continue;
    if (!next.missing?.length && at < next.fetchedAt) continue;
    next.values[name] = value;
    if (base.trends?.[name]) trends[name] = base.trends[name];
    if (base.pages?.[name]) pages[name] = base.pages[name];
    if (at < next.fetchedAt) staleAt[name] = at;
    else delete staleAt[name];
  }
}

/**
 * Prices another window saved for `league`, newer than ours (a later fetch, or the same one with
 * more categories): with ours in the categories it is missing. Never another league's, never an
 * older one, never a partial fetch saved without its missing categories over complete prices.
 */
function storedNewer(league: string): Snapshot | null {
  const stored = loadSnapshot();
  if (!stored || stored.league !== league) return null;
  const ours = prices.snapshot?.league === league ? prices.snapshot : null;
  if (!ours) return stored;
  const newer = stored.fetchedAt > ours.fetchedAt || (stored.fetchedAt === ours.fetchedAt && (stored.categories ?? 0) > (ours.categories ?? 0));
  if (!newer) return null;
  if (!stored.missing && stored.categories !== undefined && stored.categories < CATEGORIES.length && isCompleteSnapshot(ours, league)) return null;
  if (stored.missing?.length) keepEarlier(stored, ours);
  return stored;
}

/** Trade leagues, without the leftovers of the game's Early Access. */
// Prices fetched in another window (the options' refresh button): shown here too, if for the same league.
if (typeof window !== "undefined") {
  window.addEventListener("storage", (e) => {
    if (e.key !== STORAGE_KEY || !enabled || !targetLeague) return;
    const stored = storedNewer(targetLeague);
    if (!stored) return;
    prices.snapshot = stored;
    if (Date.now() - stored.fetchedAt < MAX_AGE) {
      if (isCompleteSnapshot(stored, targetLeague)) retryAfter.delete(targetLeague);
      prices.cached = false;
      prices.error = "";
    }
  });
}

/** Prices another window saved more recently than ours for the same league. */
function adoptNewer(league: string) {
  const stored = storedNewer(league);
  if (!stored) return;
  prices.snapshot = stored;
  if (isCompleteSnapshot(stored, league) && Date.now() - stored.fetchedAt < MAX_AGE) {
    retryAfter.delete(league);
  }
}

export async function loadLeagues(force = false): Promise<PriceLeague[]> {
  if (prices.leagues.length) return prices.leagues;
  if (leaguesInflight) return leaguesInflight;
  const now = Date.now();
  if (!force && now < leaguesRetryAfter) {
    throw new Error(lastLeaguesError || "leagues lookup cooling down");
  }
  const run = invoke<PriceLeague[]>("price_leagues")
    .then((all) => {
      prices.leagues = all.filter((l) => !/early access/i.test(l.name));
      leaguesRetryAfter = 0;
      lastLeaguesError = "";
      return prices.leagues;
    })
    .catch((e) => {
      lastLeaguesError = e instanceof Error ? e.message : String(e);
      leaguesRetryAfter = Date.now() + RETRY_COOLDOWN;
      throw e;
    })
    .finally(() => {
      if (leaguesInflight === run) leaguesInflight = null;
    });
  leaguesInflight = run;
  return run;
}

/** The current softcore trade league: the first one poe.ninja actively follows. */
export function currentLeague(leagues: PriceLeague[]): string {
  return (leagues.find((l) => !l.hardcore && l.indexed) ?? leagues.find((l) => !l.hardcore) ?? { name: "Standard" }).name;
}

/** The league the settings point to; empty = the current softcore trade league. */
export async function resolveLeague(league: string, force = false): Promise<string> {
  return league || currentLeague(await loadLeagues(force));
}

/**
 * Tracks the active trade league for a view, ignoring stale automatic resolutions (and stale
 * failures) when settings switch to another league while lookup is still in flight.
 * In automatic mode, also follows live leagues once resolved by a price refresh.
 */
export function createLeagueResolver(
  resolve: (league: string, force?: boolean) => Promise<string> = resolveLeague,
  liveLeagues: () => PriceLeague[] = resolve === resolveLeague ? () => prices.leagues : () => [],
) {
  const resolved = ref("Standard");
  const explicit = ref<string | null>(null);
  let seq = 0;

  const league = computed(() => {
    if (explicit.value) return explicit.value;
    if (explicit.value === "") {
      const live = liveLeagues();
      if (live.length) return currentLeague(live);
    }
    return resolved.value;
  });

  async function refresh(configured: string | undefined, force = false): Promise<string> {
    const mySeq = ++seq;
    const requested = configured ?? "";
    explicit.value = requested;
    if (requested) {
      resolved.value = requested;
      return requested;
    }
    const next = await resolve("", force).catch(() => "Standard");
    if (mySeq === seq) resolved.value = next;
    return league.value;
  }

  return { league, refresh };
}

/** Fetches the prices if they are missing, older than an hour or for another league (or now: force). */
export function refreshPrices(settings: Settings["prices"] | undefined, force = false): Promise<void> {
  if (!settings?.enabled) {
    enabled = false;
    activeSeq++;
    inflight = null;
    targetKey = settings?.league ?? null;
    targetLeague = settings?.league || null;
    prices.snapshot = null;
    prices.cached = false;
    prices.error = "";
    return Promise.resolve();
  }
  enabled = true;
  const leagueKey = settings.league ?? "";
  if (inflight && inflight.leagueKey === leagueKey && (!force || inflight.force)) {
    return inflight.promise;
  }
  const seq = ++activeSeq;
  const switched = targetKey !== null && targetKey !== leagueKey;
  targetKey = leagueKey;
  if (leagueKey) {
    targetLeague = leagueKey;
    if (prices.snapshot && prices.snapshot.league !== leagueKey) {
      prices.snapshot = null;
      prices.cached = false;
    }
  } else if (switched) {
    targetLeague = null;
    prices.snapshot = null;
    prices.cached = false;
  }
  let resolvedLeague: string | null = leagueKey || null;
  const promise = (async () => {
    try {
      const league = await resolveLeague(leagueKey, force);
      if (seq !== activeSeq) return;
      resolvedLeague = league;
      targetLeague = league;
      if (prices.snapshot && prices.snapshot.league !== league) {
        prices.snapshot = null;
        prices.cached = false;
      }
      adoptNewer(league);
      const s = prices.snapshot;
      const now = Date.now();
      const retryUntil = retryAfter.get(league);
      if (!force && retryUntil === undefined && isCompleteSnapshot(s, league) && now - s.fetchedAt < MAX_AGE) {
        prices.cached = false;
        prices.error = "";
        return;
      }
      if (!force && retryUntil !== undefined && now < retryUntil) {
        prices.cached = !!s && (now - s.fetchedAt >= MAX_AGE || !!prices.error || isCompleteSnapshot(s, league));
        return;
      }
      if (!force && retryUntil === undefined && s && s.league === league && hasUnits(s) && now - s.fetchedAt < RETRY_COOLDOWN) {
        prices.cached = false;
        return;
      }

      // This league's prices so far: what a partial fetch keeps (never another league's).
      const base = s && s.league === league && hasUnits(s) ? s : null;
      // Fetched less than an hour ago but some categories failed: only those are asked again.
      const onlyMissing = !force && !!base?.missing?.length && now - base.fetchedAt < MAX_AGE;
      const wanted = onlyMissing ? base!.missing!.filter((c) => CATEGORIES.includes(c)) : CATEGORIES;
      const fetchOverviews = (categories: string[]) =>
        Promise.all(
          categories.map((category) =>
            invoke<Overview>("price_overview", { league, category })
              .then((o) => ({ ...o, ok: true, category, page: CATEGORY_PAGES[category] }))
              .catch((e) => {
                debugLog(`prices: ${category} of ${league} failed: ${e}`);
                return { ok: false, category, page: CATEGORY_PAGES[category] } as Overview & { ok: boolean; category: string; page?: string };
              }),
          ),
        );
      // An HTTP success can still have no usable rates. Wait for a positive rate before fetching the rest.
      const ratesFirst = !force && !onlyMissing && unitsMissing.has(league);
      let overviews = await fetchOverviews(ratesFirst ? ["Currency"] : wanted);
      if (seq !== activeSeq) return;
      if (ratesFirst && overviews[0].lines?.some((line) => line.primaryValue > 0 && PRICE_UNITS.some((unit) => unit.id === line.id))) {
        overviews = [...overviews, ...(await fetchOverviews(CATEGORIES.filter((c) => c !== "Currency")))];
        if (seq !== activeSeq) return;
      }

      const pages: Record<string, string> = {};
      const values: Record<string, number> = {};
      const trends: Record<string, Trend> = {};
      const byId: Record<string, number> = {};
      const missing = overviews.filter((o) => !o.ok).map((o) => o.category);
      for (const o of overviews) {
        const names = new Map((o.items ?? []).map((i) => [i.id, i.name]));
        for (const i of o.items ?? []) if (o.page && i.detailsId) pages[i.name] ??= `${o.page}/${i.detailsId}`;
        for (const line of o.lines ?? []) {
          byId[line.id] ??= line.primaryValue;
          const name = names.get(line.id);
          if (name) values[name] = line.primaryValue;
          if (name && line.sparkline)
            trends[name] = { change: line.sparkline.totalChange ?? 0, days: line.sparkline.data ?? [], volume: line.volumePrimaryValue };
        }
      }
      // A retry of the missing categories keeps the units (Currency) of the fetch it completes.
      const units: Snapshot["units"] = onlyMissing ? base!.units : {};
      if (!onlyMissing) for (const u of PRICE_UNITS) if (byId[u.id] > 0) units[u.id] = byId[u.id];
      if (!onlyMissing && (!Object.keys(values).length || !Object.keys(units).length)) {
        if (!Object.keys(units).length) unitsMissing.add(league);
        throw new Error("no prices for this league");
      }
      // Do not block saving fetched prices on a slow unrelated leagues lookup.
      const knownLeagues = prices.leagues.length
        ? prices.leagues
        : leaguesInflight
          ? []
          : await loadLeagues(force).catch(() => [] as PriceLeague[]);
      const leagueUrl = knownLeagues.find((l) => l.name === league)?.url ?? base?.leagueUrl;
      if (seq !== activeSeq) return;

      // A retry completes the fetch it was missing from: the fresh prices keep that fetch's time (a few
      // minutes older than they are, never younger).
      const fetchedAt = onlyMissing ? base!.fetchedAt : Date.now();
      const staleAt: Record<string, number> = {};
      const categories = CATEGORIES.length - missing.length;
      const snapshot: Snapshot = { league, fetchedAt, values, units, categories, trends, leagueUrl, pages, missing, staleAt };
      // Categories still missing: this league's earlier prices not fetched now are kept, each with the
      // time it was fetched, so an old price is never shown as fresh. A complete fetch keeps none.
      if (base && (missing.length || onlyMissing)) keepEarlier(snapshot, base);
      prices.snapshot = snapshot;
      prices.cached = false;
      prices.error = "";
      if (missing.length) {
        retryAfter.set(league, Date.now() + RETRY_COOLDOWN);
      } else {
        retryAfter.delete(league);
      }
      unitsMissing.delete(league);
      saveSnapshot(snapshot);
      debugLog(`prices: ${Object.keys(values).length} prices of ${league} (${categories}/${CATEGORIES.length} categories${onlyMissing ? `, ${wanted.join(", ")} retried` : ""}; ${Object.keys(staleAt).length} kept from earlier; 1 div = ${units.divine ? (units.divine / (units.exalted ?? 1)).toFixed(1) : "?"} ex)`);
    } catch (e) {
      if (seq !== activeSeq) return;
      if (resolvedLeague) {
        retryAfter.set(resolvedLeague, Date.now() + RETRY_COOLDOWN);
      } else {
        targetLeague = null;
      }
      prices.cached = !!prices.snapshot;
      prices.error = String(e);
      debugLog(`prices: failed: ${e}`);
    } finally {
      if (inflight?.seq === seq) inflight = null;
    }
  })();
  inflight = { seq, leagueKey, force, promise };
  return promise;
}

/** The item's page on poe.ninja, in the prices' league (undefined: no known page). */
export function ninjaUrl(name: string): string | undefined {
  const s = prices.snapshot;
  const page = s?.pages?.[name];
  return s?.leagueUrl && page ? `https://poe.ninja/poe2/economy/${s.leagueUrl}/${page}` : undefined;
}

/** "0.17 ex · 0.03 div": the price of an item (English name) in the chosen units, or "" (count: a stack). */
export function priceLabel(name: string, units: string[], count = 1): string {
  const s = prices.snapshot;
  const value = s?.values[name];
  if (!s || value === undefined) return "";
  return PRICE_UNITS.filter((u) => units.includes(u.id) && s.units[u.id])
    .map((u) => `${formatPrice((value * count) / s.units[u.id]!)} ${u.short}`)
    .join(" · ");
}

export function formatPrice(v: number): string {
  if (v >= 100) return String(Math.round(v));
  if (v >= 10) return v.toFixed(1).replace(/\.0$/, "");
  if (v >= 1) return v.toFixed(2).replace(/\.?0+$/, "");
  return v.toPrecision(2).replace(/\.?0+$/, "");
}

/** "722 ex": an amount of the league's primary currency, in the first of the chosen units. */
export function valueLabel(value: number, units: string[]): string {
  const s = prices.snapshot;
  const u = PRICE_UNITS.find((x) => units.includes(x.id) && s?.units[x.id]);
  return s && u ? `${formatPrice(value / s.units[u.id]!)} ${u.short}` : "";
}

type Translate = (english: string, vars?: Record<string, string | number>) => string;
const defaultTranslate: Translate = (english, vars) =>
  vars ? english.replace(/\{(\w+)\}/g, (_, k) => String(vars[k] ?? `{${k}}`)) : english;

/** Human-readable age of a cached price snapshot, translated through `translate`. */
export function snapshotAge(fetchedAt: number, translate: Translate = defaultTranslate, now = Date.now()): string {
  const mins = Math.max(0, Math.floor((now - fetchedAt) / 60_000));
  if (!Number.isFinite(mins) || mins < 1) return translate("<1 min ago");
  if (mins < 60) return translate("{n} min ago", { n: mins });
  if (mins < 48 * 60) return translate("{n} h ago", { n: Math.round(mins / 60) });
  return translate("{n} d ago", { n: Math.round(mins / 1440) });
}

/**
 * Source label for displayed poe.ninja prices; explicitly marks cached fallbacks with league and age.
 * name: one item's price, marked with its own age when kept from an earlier fetch.
 */
export function priceSourceLabel(translate: Translate = defaultTranslate, fallbackLeague = "", name?: string, now = Date.now()): string {
  const s = prices.snapshot;
  const keptAt = name !== undefined ? s?.staleAt?.[name] : undefined;
  if (s && (prices.cached || keptAt !== undefined)) {
    return translate("Cached poe.ninja price ({league}, {age})", {
      league: s.league,
      age: snapshotAge(prices.cached ? Math.min(keptAt ?? s.fetchedAt, s.fetchedAt) : keptAt!, translate, now),
    });
  }
  return translate("Price on poe.ninja ({league})", { league: s?.league ?? fallbackLeague });
}

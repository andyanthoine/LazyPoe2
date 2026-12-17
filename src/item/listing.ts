// Shared by the price check and the market view: how a trade listing's price reads,
// own-seller filtering, and stale-safe request loaders.
import { ref } from "vue";
import { CURRENCIES as CRAFT_CURRENCIES } from "./currency";
import { listingItem, type ListingItem } from "./listing-item";
import { exchangeOffers, exchangeQuery, type Offer } from "./market";
import { modData } from "../mod-data";
import { t } from "../i18n";

const CURRENCIES: Record<string, string> = {
  divine: "Divine", exalted: "Exalted", chaos: "Chaos", annul: "Annul", regal: "Regal", alch: "Alch", aug: "Aug",
  transmute: "Transmute", vaal: "Vaal", mirror: "Mirror", chance: "Chance", "greater-exalted": "Greater Exalted",
  "perfect-exalted": "Perfect Exalted", "greater-chaos": "Greater Chaos", "perfect-chaos": "Perfect Chaos",
};
export const currencyName = (id: string) => CURRENCIES[id] ?? id;
/** Full game names, for the icons of currencies the crafting list doesn't have. */
const FULL_NAMES: Record<string, string> = {
  "greater-exalted": "Greater Exalted Orb", "perfect-exalted": "Perfect Exalted Orb",
  "greater-chaos": "Greater Chaos Orb", "perfect-chaos": "Perfect Chaos Orb", mirror: "Mirror of Kalandra",
};
/** The same icons as the currencies to craft with (official CDN). */
export const currencyIcon = (id: string): string | undefined =>
  CRAFT_CURRENCIES.find((c) => c.id === id)?.icon ?? modData.icons?.[FULL_NAMES[id] ?? ""];
/** "3 min", "5 h", "2 d": how long ago the item was listed. */
export function age(iso: string) {
  const mins = Math.max(0, Math.round((Date.now() - Date.parse(iso)) / 60000));
  if (!Number.isFinite(mins)) return "";
  if (mins < 60) return `${mins} min`;
  if (mins < 48 * 60) return `${Math.round(mins / 60)} h`;
  return `${Math.round(mins / 1440)} d`;
}

/** A trade-site error as the user reads it (its rate limit: how long to wait). */
export function errorText(e: unknown) {
  const text = String(e);
  const wait = /^wait:(\d+)/.exec(text);
  return wait ? t("The trade site limits searches: try again in {secs} s.", { secs: wait[1] }) : t("Prices unavailable: {error}", { error: text });
}

/** True when `account` ("Name#1234") matches the user's configured account ("Name#1234" or "Name"). */
export function isOwnSeller(account: string, ownAccount?: string): boolean {
  const own = ownAccount?.trim().toLowerCase() ?? "";
  if (!own) return false;
  const a = account.toLowerCase();
  return own.includes("#") ? a === own : a.replace(/#\d+$/, "") === own;
}

export interface TradeListing {
  id: string;
  amount: number;
  currency: string;
  seller: string;
  /** Full account name ("Name#1234"), for the trade site's seller filter. */
  account: string;
  /** Instant Buyout (the trade site's "Travel to Hideout"). */
  instant: boolean;
  hideoutToken?: string;
  indexed: string;
  ilvl?: number;
  corrupted?: boolean;
  /** The listed item, from the same fetch answer. */
  item?: ListingItem;
}

export interface TradeResults {
  id: string;
  total: number;
  ids: string[];
  fetched: number;
  listings: TradeListing[];
  query: string;
  league: string;
}

/** Stale-safe price search loader for TradePanel (supersedes in-flight searches/fetches on item or league switch). */
export function createTradePriceLoader(deps: {
  search: (league: string, query: object) => Promise<{ id: string; total: number; result?: string[] }>;
  fetch: (searchId: string, ids: string[]) => Promise<any[]>;
  onLayout?: () => void;
}) {
  const results = ref<TradeResults | null>(null);
  const loading = ref(false);
  const error = ref("");
  let seq = 0;

  function invalidate() {
    seq++;
    loading.value = false;
  }

  function reset() {
    seq++;
    results.value = null;
    error.value = "";
    loading.value = false;
  }

  async function fetchBatch(runSeq: number, target: TradeResults, ownAccount?: string) {
    if (runSeq !== seq || results.value !== target) return;
    const next = target.ids.slice(target.fetched, target.fetched + 10);
    target.fetched += next.length;
    if (!next.length) return;
    try {
      const raw = await deps.fetch(target.id, next);
      if (runSeq !== seq || results.value !== target) return;
      target.listings.push(
        ...raw
          .filter((x) => x && !isOwnSeller(x.listing?.account?.name ?? "", ownAccount))
          .map((x) => ({
            id: x.id,
            amount: x.listing?.price?.amount ?? 0,
            currency: x.listing?.price?.currency ?? "",
            seller: (x.listing?.account?.name ?? "").replace(/#\d+$/, ""),
            account: x.listing?.account?.name ?? "",
            // Instant Buyout listings have no whisper: the trade site offers Travel to Hideout instead.
            instant: !x.listing?.whisper,
            // Only with the user's login: the ticket the trade site's Travel to Hideout button sends.
            hideoutToken: x.listing?.hideout_token,
            indexed: x.listing?.indexed ?? "",
            ilvl: x.item?.ilvl,
            corrupted: x.item?.corrupted,
            item: listingItem(x.item),
          })),
      );
      deps.onLayout?.();
    } catch (e) {
      if (runSeq !== seq) return;
      error.value = errorText(e);
    }
  }

  async function searchPrices(params: { league: string; query: object; wanted: number; ownAccount?: string; clear?: boolean }) {
    const runSeq = ++seq;
    loading.value = true;
    error.value = "";
    if (params.clear) results.value = null;
    try {
      const r = await deps.search(params.league, params.query);
      if (runSeq !== seq) return;
      const next: TradeResults = {
        id: r.id,
        total: r.total,
        ids: r.result ?? [],
        fetched: 0,
        listings: [],
        query: JSON.stringify(params.query),
        league: params.league,
      };
      results.value = next;
      const active = results.value;
      // Your own listings are left out: one more request when they took room (3 at most).
      for (let i = 0; i < 3 && active.listings.length < params.wanted && active.fetched < active.ids.length && !error.value && runSeq === seq; i++) {
        await fetchBatch(runSeq, active, params.ownAccount);
      }
      if (runSeq !== seq || results.value !== active) return;
      active.listings.splice(params.wanted);
    } catch (e) {
      if (runSeq !== seq) return;
      error.value = errorText(e);
    } finally {
      if (runSeq === seq) {
        loading.value = false;
        deps.onLayout?.();
      }
    }
  }

  return { results, loading, error, searchPrices, reset, invalidate };
}

/** Stale-safe exchange seller loader for MarketView (supersedes in-flight loads on item or league switch). */
export function createSellerLoader(deps: {
  exchange: (league: string, query: object) => Promise<{ total?: number; result?: Record<string, unknown> }>;
  onLayout?: () => void;
}) {
  const offers = ref<Offer[] | null>(null);
  const total = ref(0);
  const loading = ref(false);
  const error = ref("");
  let seq = 0;

  function invalidate() {
    seq++;
    loading.value = false;
  }

  function reset() {
    seq++;
    offers.value = null;
    total.value = 0;
    error.value = "";
    loading.value = false;
  }

  async function loadSellers(params: { exchangeId?: string; league: string; saleType?: string; wanted: number; ownAccount?: string }) {
    const runSeq = ++seq;
    if (!params.exchangeId) {
      offers.value = null;
      total.value = 0;
      error.value = "";
      loading.value = false;
      deps.onLayout?.();
      return;
    }
    loading.value = true;
    error.value = "";
    try {
      const answer = await deps.exchange(params.league, exchangeQuery(params.exchangeId, params.saleType));
      if (runSeq !== seq) return;
      total.value = answer.total ?? 0;
      offers.value = exchangeOffers(answer)
        .filter((o) => !isOwnSeller(o.account, params.ownAccount))
        .slice(0, params.wanted);
    } catch (e) {
      if (runSeq !== seq) return;
      error.value = errorText(e);
    } finally {
      if (runSeq === seq) {
        loading.value = false;
        deps.onLayout?.();
      }
    }
  }

  return { offers, total, loading, error, loadSellers, reset, invalidate };
}

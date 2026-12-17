<script setup lang="ts">
// Item check: on/off, how rules apply (global, global with exceptions by item type, or by item
// type only), and every equipment modifier with its tier thresholds for the active build profile
// (the same rules as clicking a tier in the overlay).
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getSettings, updateSettings, type FrameSpot, type ListingLook, type ScoreLevel, type Settings } from "../settings";
import { modData, readItem } from "../mod-data";
import { frenchModText } from "../item/french";
import { activeProfile, withProfile } from "../item/map-check";
import { DEFAULT_SKIP, NO_RULES, UNIQUE_TYPE, itemVerdict, scoreSkipped, scoreTypes, listingLook, verdictColor, rangeLabel, ruleClasses, ruleFamilies, withRule, type ItemRules, type RuleMode, type RuleRanges } from "../item/item-rules";
import TierMarks from "./TierMarks.vue";
import { WEAPON_SLOTS, inactiveSlot, slotTitle } from "../item/gear-slots";
import { language, t } from "../i18n";

const settings = ref<Settings | null>(null);
const search = ref("");
const onlyRuled = ref(false);
/** The item type whose rules are shown ("" = the global ones). */
const scope = ref("");

const check = computed(() => settings.value!.mapCheck);
const profile = computed(() => activeProfile(check.value));
const rules = computed<ItemRules>(() => profile.value.items ?? NO_RULES);
const classes = computed(() => ruleClasses(modData));
const families = computed(() => ruleFamilies(modData));
const shown = (text: string) => (language.value === "fr" ? frenchModText(text, modData.fr) : text);

const MODES: { id: RuleMode; label: string; help: string }[] = [
  { id: "global", label: "Global", help: "One rule per modifier, for every item." },
  { id: "exceptions", label: "Global, with exceptions by item type", help: "One rule per modifier, and other tiers for some item types (life on helmets…)." },
  { id: "perType", label: "By item type", help: "Separate rules for each item type: helmets, gloves, bows…" },
];

// The scope follows the mode: none in global mode, an item type in "by item type" mode.
watch(
  () => (settings.value ? rules.value.mode : undefined),
  (mode) => {
    if (!mode) return;
    if (mode === "global") scope.value = "";
    else if (mode === "perType" && !scope.value) scope.value = classes.value[0] ?? "";
  },
  { immediate: true },
);

const rows = computed(() => {
  const words = search.value.toLowerCase().split(/\s+/).filter(Boolean);
  return families.value
    .filter((f) => !scope.value || f.classes.includes(scope.value))
    .map((f) => {
      const own = rules.value.rules.find((r) => r.type === f.type && r.itemClass === scope.value);
      // In exceptions mode, a type without its own rule follows the global one.
      const inherited = !own && scope.value && rules.value.mode === "exceptions" ? rules.value.rules.find((r) => r.type === f.type && r.itemClass === "") : undefined;
      return { ...f, label: shown(f.text), own, inherited };
    })
    .filter((f) => (!onlyRuled.value || f.own) && words.every((w) => f.label.toLowerCase().includes(w)));
});
const ruled = computed(() => rules.value.rules.filter((r) => r.itemClass === scope.value).length);

/**
 * Every change of this panel: shown at once (the next one builds on it), and saved in this window's
 * settings queue over the settings as saved then (another window may have changed them), so a change
 * still queued is never overwritten by an older copy. Each change sets values (applying it twice
 * changes nothing): the ones not saved yet are applied again over settings heard meanwhile. A change
 * that can't be saved is taken back (the settings as last saved shown again, with the changes still
 * waiting) and its error shown; the returned promise still fails.
 */
const unsaved = new Set<(s: Settings) => Settings>();
const withUnsaved = (saved: Settings) => [...unsaved].reduce((s, change) => change(s), saved);
/** The settings as last saved or heard. */
let confirmed: Settings | null = null;
const saveError = ref("");
async function save(change: (s: Settings) => Settings) {
  if (!settings.value) return;
  unsaved.add(change);
  settings.value = change(settings.value);
  try {
    confirmed = await updateSettings(change);
    saveError.value = "";
  } catch (e) {
    saveError.value = e instanceof Error ? e.message : String(e);
    throw e;
  } finally {
    unsaved.delete(change);
    if (confirmed) settings.value = withUnsaved(confirmed);
  }
}
/** For the template: a failed save is shown in the panel (saveError), not thrown at Vue (a crash report). */
const quiet = (saving: Promise<unknown>) => void saving.catch(() => {});
/** The active profile's item rules, changed by `edit` (from the rules as saved). */
const saveRules = (edit: (rules: ItemRules) => ItemRules) =>
  save((s) => {
    const p = activeProfile(s.mapCheck);
    return { ...s, mapCheck: withProfile(s.mapCheck, { ...p, items: edit(p.items ?? NO_RULES) }) };
  });
const saveEnabled = (enabled: boolean) => saveScore({ enabled });
const setMode = (mode: RuleMode) => saveRules((r) => ({ ...r, mode }));
/** Gear score options: saved over the item check as it is now. */
const saveScore = (change: Partial<Settings["itemCheck"]>) => save((s) => ({ ...s, itemCheck: { ...s.itemCheck, ...change } }));
/** The gear score is made for endgame items: while levelling, nearly everything looks bad. */
const ENDGAME_WARNING = "⚠ An endgame feature: the scores are made for high-level items. While levelling, almost everything you find will show as \"Bad gear\", which doesn't mean it is: a low-level item has low tiers by nature and can be the best you can get. Turn the gear score off while levelling if it gets in your way.";
/** Item types left out of the gear score or the price check's colours (uniques by default). */
const skipTypes = computed(() => [UNIQUE_TYPE, ...scoreTypes(modData)]);
const skipList = (key: "scoreSkip" | "tradeSkip") => settings.value?.itemCheck?.[key] ?? DEFAULT_SKIP;
/** Left out (or counted again) as the box shows it now, over the list as saved. */
function toggleSkip(key: "scoreSkip" | "tradeSkip", type: string) {
  const skip = !skipList(key).includes(type);
  return save((s) => {
    const list = s.itemCheck?.[key] ?? DEFAULT_SKIP;
    return { ...s, itemCheck: { ...s.itemCheck, [key]: skip ? (list.includes(type) ? list : [...list, type]) : list.filter((x) => x !== type) } };
  });
}
// With 100 points for T1 (90 for T2…), six modifiers around T4-T5 make about 360: a typical rare.
const DEFAULT_LEVELS: ScoreLevel[] = [
  { min: null, max: 300, label: "Bad gear", color: "#ff8a8a", listing: "dim" },
  { min: 300, max: 420, label: "Good gear", color: "#f0a65a", listing: "normal" },
  { min: 420, max: null, label: "Awesome gear", color: "#8fd6a8", listing: "highlight" },
];
const resetLevels = () => saveScore({ levels: DEFAULT_LEVELS });
/** "Clear all": asked to confirm first, in the page (no system dialog). */
const confirmClear = ref<"all" | "points" | null>(null);
async function clearAll() {
  confirmClear.value = null;
  await saveRules((r) => ({ ...r, rules: [] }));
}
/** Typed points removed (back to 100 for T1, 90 for T2…), tier marks kept; verdicts back to 300 / 420. */
async function resetPoints() {
  confirmClear.value = null;
  await saveRules((r) => ({
    ...r,
    rules: r.rules.map(({ score: _s, scores: _t, ...rest }) => rest).filter((rule) => rule.good || rule.fair || rule.low),
  }));
  await resetLevels();
}
const levelsOf = (saved: ScoreLevel[] | undefined) => {
  if (!saved?.length) return DEFAULT_LEVELS;
  // Saved before the "to" boxes (lower bounds only): each level ends where the next one starts.
  if (saved.every((l) => l.max === undefined)) return saved.map((l, i) => ({ ...l, max: saved[i + 1]?.min ?? null }));
  return saved;
};
const levels = computed(() => levelsOf(settings.value?.itemCheck?.levels));
const levelColor = (l: ScoreLevel, i: number) => verdictColor({ rank: i, of: levels.value.length, color: l.color });
/** One level changed, over the levels as saved. */
const setLevel = (i: number, change: Partial<ScoreLevel>) =>
  save((s) => ({ ...s, itemCheck: { ...s.itemCheck, levels: levelsOf(s.itemCheck?.levels).map((l, j) => (j === i ? { ...l, ...change } : l)) } }));
/** The saved gear ("This is my gear"), by slot, with each item's name to show. */
const myGear = computed(() =>
  Object.entries(settings.value?.myGear ?? {})
    .map(([slot, text]) => {
      const item = readItem(text);
      // Its gear score and verdict, as the overlay shows them (none for uniques).
      const scored = item && settings.value?.itemCheck?.showScore && !scoreSkipped(item, settings.value.itemCheck.scoreSkip) ? itemVerdict(item, modData, rules.value, levels.value) : undefined;
      const inactive = inactiveSlot(slot, settings.value?.itemCheck?.weaponSets, settings.value?.itemCheck?.activeSet);
      return { slot, name: item?.name || item?.baseType || t("Unknown item"), base: item?.name ? item.baseType : "", rarity: item?.rarity ?? "", scored, inactive };
    })
    .sort((a, b) => slotOrder(a.slot) - slotOrder(b.slot) || a.slot.localeCompare(b.slot)),
);
/** Weapon sets first (set 1, then set 2), then the rest by name. */
const slotOrder = (slot: string) => {
  const i = WEAPON_SLOTS.indexOf(slot);
  return i < 0 ? 9 : i;
};
/** Weapon set slots saved: the choice between one set in use and both sets shows then. */
const hasWeapons = computed(() => myGear.value.some((g) => WEAPON_SLOTS.includes(g.slot)));
const weaponSets = computed(() => settings.value?.itemCheck?.weaponSets ?? "swap");
const activeSet = computed(() => settings.value?.itemCheck?.activeSet ?? 1);
/** The saved gear's total gear score (uniques, items without known tiers and the set not in use left out). */
const gearTotal = computed(() => {
  const scored = myGear.value.filter((g) => g.scored && !g.inactive);
  return { total: Math.round(scored.reduce((sum, g) => sum + (g.scored?.total ?? 0), 0) * 10) / 10, count: scored.length, left: myGear.value.filter((g) => !g.scored && !g.inactive).length };
});
/** "Ring 1" translated; an item type as it is. */
const slotName = (slot: string) => {
  const title = slotTitle(slot);
  return title.params || /^Ring \d$/.test(slot) ? t(title.key, title.params) : slot;
};
const removeGear = (slot: string | null) =>
  save((saved) => {
    const gear = { ...(saved.myGear ?? {}) };
    if (slot) delete gear[slot];
    return { ...saved, myGear: slot ? gear : {} };
  });
const SPOTS: { id: FrameSpot; label: string }[] = [
  { id: "none", label: "Off" },
  { id: "title", label: "Title bar" },
  { id: "border", label: "Border" },
];
/** A spot the other colour already uses is greyed out ("none" never is). */
const takenBy = (which: "gradeFrame" | "scoreFrame", spot: FrameSpot) =>
  spot !== "none" && settings.value?.itemCheck?.[which === "gradeFrame" ? "scoreFrame" : "gradeFrame"] === spot;
/** A number box: empty = off (null). */
const numberOrNull = (v: string) => {
  const n = Number(v.trim().replace(",", "."));
  return v.trim() && Number.isFinite(n) ? n : null;
};
const setRule = (type: string, ranges: RuleRanges) => {
  const itemClass = scope.value;
  return saveRules((r) => withRule(r, type, itemClass, ranges));
};
/** "★ T1 · ⛔ T8–T9" */
const rulesLabel = (rule: RuleRanges) =>
  [
    ...(["good", "fair", "low"] as const).flatMap((g) => (rule[g] ? [`${{ good: "★", fair: "⚠", low: "⛔" }[g]} ${rangeLabel(rule[g]!)}`] : [])),
    ...(rule.score != null ? [t("{n} pts", { n: rule.score })] : []),
  ].join(" · ");
const pick = (index: number) => save((s) => ({ ...s, mapCheck: { ...s.mapCheck, active: index } }));
/** "Gloves, Helmets, Quivers…": where a modifier rolls, to tell same-text families apart. */
const classesShort = (list: string[]) => (list.length > 3 ? `${list.slice(0, 3).join(", ")}… (${list.length})` : list.join(", "));

let unlisten: UnlistenFn | undefined;
onMounted(async () => {
  settings.value = confirmed = await getSettings();
  unlisten = await listen<Settings>("settings-changed", ({ payload }) => (settings.value = withUnsaved((confirmed = payload))));
});
onUnmounted(() => unlisten?.());
</script>

<template>
  <section v-if="settings" class="item-check">
    <h2>{{ t("Item check") }}</h2>
    <p v-if="saveError" class="error">{{ t("Not saved: {error}", { error: saveError }) }}</p>
    <label class="check">
      <input type="checkbox" :checked="settings.itemCheck?.enabled !== false" @change="quiet(saveEnabled(settings.itemCheck?.enabled === false))" />
      <span>
        <span class="name">{{ t("Colour each modifier by its tier") }}</span>
        <span class="help">{{
          t("Mark the tiers of a modifier ★ green (wanted), ⚠ orange (fair) or ⛔ red (too low): the overlay colours them, with a summary at the top of the item. Each mark has a tier range (\"from\" and \"to\"; one box for one tier, none for every tier), and any can stay off. Click a modifier in the overlay, or set it here.")
        }}</span>
      </span>
    </label>

    <label class="check">
      <input type="checkbox" :checked="settings.itemCheck?.compare !== false" @change="quiet(saveScore({ compare: settings.itemCheck?.compare === false }))" />
      <span>
        <span class="name">{{ t("Compare with my gear") }}</span>
        <span class="help">{{
          t("Buttons on equipment: \"This is my gear\" saves the item shown as the one you wear (one per slot, three rings for the Ritualist), \"Compare\" puts it side by side with the item shown. Saving is done by hand only: reading what your character wears from the game would break GGG's rules. A shortcut can open the comparison (Options → Shortcuts, not set by default).")
        }}</span>
      </span>
    </label>
    <div v-if="settings.itemCheck?.compare !== false" class="my-gear">
      <span class="label">{{ t("My saved gear:") }}</span>
      <p v-if="!myGear.length" class="help">{{ t("None yet: copy your own item in game, then click \"This is my gear\" on it.") }}</p>
      <ul v-else>
        <li v-for="g in myGear" :key="g.slot" :class="{ inactive: g.inactive }" :title="g.inactive ? t('Weapon set not in use: left out of the total') : ''">
          <span class="slot">{{ slotName(g.slot) }}</span>
          <span class="item" :class="g.rarity.toLowerCase()">{{ g.name }}<span v-if="g.base" class="base"> · {{ g.base }}</span></span>
          <span v-if="g.scored" class="gear-pts" :style="{ color: g.scored.verdict?.color }" :title="g.scored.verdict ? t(g.scored.verdict.label) : ''">{{ g.scored.total }}</span>
          <button type="button" :title="t('Forget this item (save another one from the overlay)')" @click="quiet(removeGear(g.slot))">✕</button>
        </li>
      </ul>
      <div v-if="hasWeapons" class="weapon-sets">
        <span class="label">{{ t("Weapon sets:") }}</span>
        <label>
          <input type="radio" name="weapon-sets" :checked="weaponSets === 'swap'" @change="quiet(saveScore({ weaponSets: 'swap' }))" />
          {{ t("Only the set in use counts") }}
        </label>
        <button v-if="weaponSets === 'swap'" type="button" class="swap" :title="t('Swap weapon sets, as in game: the other set counts in the total and is compared with')" @click="quiet(saveScore({ activeSet: activeSet === 1 ? 2 : 1 }))">
          ⇄ {{ t("Set {n} in use: swap", { n: activeSet }) }}
        </button>
        <label>
          <input type="radio" name="weapon-sets" :checked="weaponSets === 'both'" @change="quiet(saveScore({ weaponSets: 'both' }))" />
          {{ t("Both sets count") }}
        </label>
      </div>
      <p v-if="gearTotal.count" class="gear-total">
        <b>{{ t("Total gear score: {n}", { n: gearTotal.total }) }}</b>
        <span class="help">
          {{ gearTotal.count === 1 ? t("1 item") : t("{n} items, average {avg}", { n: gearTotal.count, avg: Math.round(gearTotal.total / gearTotal.count) }) }}<template v-if="gearTotal.left"> · {{ t("{n} not scored (types left out)", { n: gearTotal.left }) }}</template>
        </span>
      </p>
      <button v-if="myGear.length > 1" type="button" class="clear" @click="quiet(removeGear(null))">{{ t("Remove all") }}</button>
    </div>
    <template v-if="settings.itemCheck?.enabled !== false">
      <div class="score-options">
        <label class="check">
          <input type="checkbox" :checked="!!settings.itemCheck?.showScore" @change="quiet(saveScore({ showScore: !settings.itemCheck?.showScore }))" />
          <span>
            <span class="name">{{ t("Gear score") }}</span>
            <span class="help">{{
              t("Every modifier's tiers are worth points: 100 for T1, 90 for T2, 80 for T3… The item's score is the sum of its modifiers' points, shown at the top of the item with a verdict, and on the price check's listings. Change a modifier's points in its \"pts\" box (the best tier's points, each lower tier 10% less; \"per tier\" to type them one by one, 0 to ignore it).")
            }}</span>
            <span class="endgame">{{ t(ENDGAME_WARNING) }}</span>
          </span>
        </label>
        <div v-if="!!settings.itemCheck?.showScore" class="levels">
          <span class="label"
            >{{ t("Verdicts (score from … to …; an empty box has no limit):") }}
            <button type="button" class="small-btn" :title="t('Bad up to 300, Good from 300 to 420, Awesome from 420')" @click="quiet(resetLevels())">{{ t("Default values") }}</button></span
          >
          <span v-for="(l, i) in levels" :key="i" class="level">
            <input type="color" class="colour" :value="levelColor(l, i)" :title="t('Colour of this verdict')" @change="quiet(setLevel(i, { color: ($event.target as HTMLInputElement).value }))" />
            <input type="text" class="name-box" :style="{ color: levelColor(l, i) }" :value="t(l.label)" @change="quiet(setLevel(i, { label: ($event.target as HTMLInputElement).value }))" />
            <input type="text" inputmode="decimal" class="min" :value="l.min ?? ''" :placeholder="t('no min')" @change="quiet(setLevel(i, { min: numberOrNull(($event.target as HTMLInputElement).value) }))" />
            <span class="to">{{ t("to") }}</span>
            <input type="text" inputmode="decimal" class="min" :value="l.max ?? ''" :placeholder="t('no max')" @change="quiet(setLevel(i, { max: numberOrNull(($event.target as HTMLInputElement).value) }))" />
            <select
              v-if="settings.itemCheck?.tradeVerdicts !== false"
              class="look"
              :value="listingLook({ rank: i, of: levels.length, listing: l.listing })"
              :title="t('How the price check shows listings with this verdict')"
              @change="quiet(setLevel(i, { listing: ($event.target as HTMLSelectElement).value as ListingLook }))"
            >
              <option value="highlight">{{ t("Listings highlighted") }}</option>
              <option value="normal">{{ t("Listings normal") }}</option>
              <option value="dim">{{ t("Listings dimmed") }}</option>
            </select>
          </span>
        </div>
        <label v-if="!!settings.itemCheck?.showScore" class="check sub">
          <input type="checkbox" :checked="settings.itemCheck?.tradeVerdicts !== false" @change="quiet(saveScore({ tradeVerdicts: settings.itemCheck?.tradeVerdicts === false }))" />
          <span>{{ t("Colour the price check's listings by these verdicts (each verdict's listings highlighted, normal or dimmed, as chosen above)") }}</span>
        </label>
        <details v-if="!!settings.itemCheck?.showScore" class="skip">
          <summary>
            {{ t("Item types left out") }}
            <span class="help">{{ t("{a} from the gear score, {b} from the price check", { a: skipList('scoreSkip').length, b: skipList('tradeSkip').length }) }}</span>
          </summary>
          <p class="help">{{ t("A type left out of the gear score gets no score or verdict (flasks and charms would always look bad, for example); left out of the price check, its listings are neither scored nor coloured. Left out of both by default: uniques (hard to scale), charms, flasks and coins.") }}</p>
          <table>
            <thead>
              <tr><th></th><th>{{ t("Gear score") }}</th><th>{{ t("Price check") }}</th></tr>
            </thead>
            <tbody>
              <tr v-for="type in skipTypes" :key="type" :class="{ unique: type === UNIQUE_TYPE }">
                <td>{{ type === UNIQUE_TYPE ? t("Uniques (every type)") : type === "Coins" ? t("Coins (Prospero's Coin)") : type }}</td>
                <td><input type="checkbox" :checked="!skipList('scoreSkip').includes(type)" :title="t('Counted in the gear score')" @change="quiet(toggleSkip('scoreSkip', type))" /></td>
                <td><input type="checkbox" :checked="!skipList('tradeSkip').includes(type)" :title="t('Scored and coloured in the price check')" @change="quiet(toggleSkip('tradeSkip', type))" /></td>
              </tr>
            </tbody>
          </table>
        </details>
      </div>

      <div class="frames">
        <span class="label">{{ t("Overlay colours:") }}</span>
        <div v-for="f in ([{ key: 'gradeFrame', label: 'Most frequent tier mark (★ ⚠ ⛔)' }, { key: 'scoreFrame', label: 'Gear score verdict' }] as const)" :key="f.key" class="frame-row">
          <span class="frame-name">{{ t(f.label) }}</span>
          <label
            v-for="spot in SPOTS"
            :key="spot.id"
            class="spot"
            :class="{ taken: takenBy(f.key, spot.id) }"
            :title="takenBy(f.key, spot.id) ? t('Already used by the other colour') : ''"
          >
            <input
              type="radio"
              :name="f.key"
              :disabled="takenBy(f.key, spot.id)"
              :checked="(settings.itemCheck?.[f.key] ?? 'none') === spot.id"
              @change="quiet(saveScore({ [f.key]: spot.id }))"
            />
            {{ t(spot.label) }}
          </label>
        </div>
      </div>

      <div class="row">
        <span class="label">{{ t("Profile") }}</span>
        <select :value="Math.min(check.active, check.profiles.length - 1)" @change="quiet(pick(Number(($event.target as HTMLSelectElement).value)))">
          <option v-for="(p, i) in check.profiles" :key="i" :value="i">{{ p.name }}</option>
        </select>
        <span class="help inline">{{ t("Create, copy or rename profiles in Build profiles.") }}</span>
      </div>

      <div class="modes">
        <label v-for="m in MODES" :key="m.id" class="check">
          <input type="radio" name="rule-mode" :checked="rules.mode === m.id" @change="quiet(setMode(m.id))" />
          <span>
            <span class="name">{{ t(m.label) }}</span>
            <span class="help">{{ t(m.help) }}</span>
          </span>
        </label>
      </div>

      <div class="row">
        <template v-if="rules.mode !== 'global'">
          <span class="label">{{ t("Rules for") }}</span>
          <select v-model="scope">
            <option v-if="rules.mode === 'exceptions'" value="">{{ t("Every item (global rules)") }}</option>
            <option v-for="c in classes" :key="c" :value="c">{{ c }}</option>
          </select>
        </template>
        <input v-model="search" class="search" type="search" :placeholder="t('Search a modifier…')" />
        <label class="check small"><input v-model="onlyRuled" type="checkbox" /> {{ t("Only with a rule") }}</label>
        <span class="count">{{ t("{n} rules", { n: ruled }) }}</span>
      </div>
      <p v-if="rules.mode === 'exceptions' && scope" class="help">
        {{ t("Rules for {type} replace the global ones on that item type. Without one, the global rule applies (shown greyed).", { type: scope }) }}
      </p>

      <div class="clear-all">
        <template v-if="!confirmClear">
          <button type="button" class="small-btn" :title="t('Points back to 100 for T1, 90 for T2… and verdicts back to 300 / 420. Tier marks (★ ⚠ ⛔) are kept.')" @click="confirmClear = 'points'">
            {{ t("Default points") }}
          </button>
          <button type="button" class="small-btn danger" :disabled="!rules.rules.length" @click="confirmClear = 'all'">{{ t("Clear all") }}</button>
        </template>
        <div v-else-if="confirmClear === 'points'" class="confirm">
          <p>⚠ {{ t("This removes the points you typed on every modifier of the profile \"{name}\" (back to 100 for T1, 90 for T2…) and sets the verdicts back to 300 / 420. Your tier marks (★ ⚠ ⛔) are kept. It can't be undone.", { name: profile.name }) }}</p>
          <button type="button" class="small-btn danger" @click="quiet(resetPoints())">{{ t("Yes, back to the default points") }}</button>
          <button type="button" class="small-btn" @click="confirmClear = null">{{ t("Cancel") }}</button>
        </div>
        <div v-else class="confirm">
          <p>⚠ {{ t("This removes every rule of the profile \"{name}\": all the tier marks (★ ⚠ ⛔) and the points you typed, on every item type. It can't be undone.", { name: profile.name }) }}</p>
          <button type="button" class="small-btn danger" @click="quiet(clearAll())">{{ t("Yes, remove everything") }}</button>
          <button type="button" class="small-btn" @click="confirmClear = null">{{ t("Cancel") }}</button>
        </div>
      </div>
      <div class="list">
        <div v-for="r in rows" :key="r.type" class="mod" :class="{ ruled: r.own }">
          <TierMarks :ranges="r.own" :tiers="r.tiers" @change="(ranges) => quiet(setRule(r.type, ranges))" />
          <span class="text" :title="`${t('{n} tiers at most', { n: r.tiers })}\n${r.classes.join(', ')}`"
            >{{ r.label }} <span class="kind">{{ t(r.kind === "prefix" ? "prefix" : "suffix") }}<template v-if="!scope"> · {{ classesShort(r.classes) }}</template></span></span
          >
          <span v-if="r.inherited" class="inherited" :title="t('The global rule applies here, until you set one for this item type.')">{{ t("global: {rule}", { rule: rulesLabel(r.inherited) }) }}</span>
        </div>
        <p v-if="!rows.length" class="help">{{ t("No modifier matches.") }}</p>
      </div>
    </template>
  </section>
</template>

<style scoped>
.item-check { margin-top: 1.2rem; }
.error { color: #ff7a6b; font-size: 0.9em; margin: 0 0 0.4rem; }
h2 { font-size: 1.1rem; color: #d8b36a; margin: 0 0 0.4rem; }
.check { display: flex; align-items: flex-start; gap: 0.5rem; cursor: pointer; color: #c9c2ad; }
.check input { margin-top: 0.25rem; }
.check.small { align-items: center; }
.check.small input { margin-top: 0; }
.name { display: block; color: #e8e2d0; }
.help { display: block; color: #8a8170; font-size: 0.85em; margin: 0.2rem 0 0.4rem; }
.help.inline { display: inline; margin: 0; }
.modes { display: flex; flex-direction: column; gap: 0.3rem; margin: 0.5rem 0; }
.row { display: flex; align-items: center; gap: 0.5rem; margin: 0.5rem 0 0.2rem; flex-wrap: wrap; }
.label { color: #e8e2d0; }
select, input.search {
  background: #1e1a15; color: #e8e2d0; border: 1px solid #3a342a; border-radius: 4px; padding: 0.2rem 0.4rem; font: inherit;
}
input.search { width: 14rem; }
.count { color: #a59e8a; font-size: 0.9em; }
.list { max-height: max(18rem, 70vh); overflow-y: auto; margin-top: 0.3rem; }
.mod { display: flex; flex-wrap: wrap; align-items: center; gap: 0.5rem; padding: 0.1rem 0.3rem; border-radius: 3px; color: #b8b0e8; }
.mod.ruled { background: rgba(60, 140, 90, 0.08); }
.mod .text { flex: 1; }
.kind { color: #6b604c; font-size: 0.8em; }
.mod input { width: 2.8em; margin-left: 0.15rem; background: #14110e; color: #e8e2d0; border: 1px solid #3a342a; border-radius: 3px; font: inherit; }
.inherited { color: #6b604c; font-size: 0.85em; }
.my-gear { margin: 0.2rem 0 0.6rem 1.6rem; color: #c9c2ad; }
.my-gear ul { list-style: none; margin: 0.2rem 0; padding: 0; }
.my-gear li { display: flex; align-items: center; gap: 0.6rem; padding: 0.1rem 0; }
.my-gear .slot { color: #8a8170; flex: 0 0 auto; width: 7.5em; }
.my-gear li { flex-wrap: wrap; }
.my-gear .item { flex: 1; color: #e8e2d0; }
.my-gear .item.rare { color: #e8d77a; }
.my-gear .item.unique { color: #c9a26a; }
.my-gear .item.magic { color: #8888ff; }
.my-gear .base { color: #8a8170; }
.my-gear button {
  background: #1e1a15; color: #c9c2ad; border: 1px solid #3a342a; border-radius: 3px; cursor: pointer; font: inherit; padding: 0 0.4rem;
}
.my-gear button:hover { color: #ff8a8a; border-color: #7a2a30; }
.score-options { margin: 0.5rem 0; padding: 0.4rem 0.6rem; border: 1px solid #2a3a44; border-radius: 4px; }
.levels { display: flex; flex-direction: column; align-items: flex-start; gap: 0.25rem; margin: 0.4rem 0 0 1.6rem; color: #c9c2ad; }
.level { display: inline-flex; flex-wrap: wrap; align-items: center; gap: 0.3rem; max-width: 100%; }
.threshold { display: inline-flex; align-items: center; gap: 0.35rem; cursor: pointer; }
.levels input:disabled { opacity: 0.4; }
.levels input {
  background: #14110e; color: #e8e2d0; border: 1px solid #3a342a; border-radius: 3px; font: inherit; padding: 0 0.3rem;
}
.levels input.min { width: 4.5em; text-align: center; }
.levels .to { color: #8a8170; align-self: center; }
.levels input.min::placeholder { color: #5a5246; font-size: 0.85em; }
.levels input.name-box { width: 11em; }
.levels select.look { background: #1e1a15; color: #c9c2ad; border: 1px solid #3a342a; border-radius: 3px; font: inherit; font-size: 0.85em; }
.levels input.colour { width: 1.8em; height: 1.4em; padding: 0; border: 1px solid #3a342a; background: none; cursor: pointer; }
.frames { margin: 0.4rem 0 0.6rem; color: #c9c2ad; }
.frame-row { display: flex; flex-wrap: wrap; align-items: center; gap: 0.7rem; margin: 0.2rem 0 0 1.6rem; }
.frame-name { min-width: 15em; color: #a59d8a; }
.spot { display: inline-flex; align-items: center; gap: 0.25rem; cursor: pointer; }
.spot.taken { opacity: 0.4; cursor: not-allowed; }
.small-btn {
  background: #1e1a15; color: #c9c2ad; border: 1px solid #4a4234; border-radius: 4px; cursor: pointer; font: inherit; font-size: 0.85em; padding: 0.1em 0.6em; margin-left: 0.4em;
}
.small-btn:disabled { opacity: 0.4; cursor: default; }
.small-btn.danger { color: #ff8a8a; border-color: #7a2a30; }
.small-btn.danger:hover:not(:disabled) { background: rgba(170, 20, 30, 0.25); }
.clear-all { margin: 0.3rem 0; }
.clear-all .small-btn { margin-left: 0; margin-right: 0.4em; }
.confirm { border: 1px solid #7a2a30; background: rgba(170, 20, 30, 0.12); border-radius: 4px; padding: 0.4rem 0.6rem; }
.confirm p { margin: 0 0 0.4rem; color: #ffb3b3; }
.check.sub { margin: 0.4rem 0 0 1.6rem; font-size: 0.9em; }
.mod button { padding: 0 0.5rem; }
.my-gear .gear-pts { margin-left: auto; font-weight: 600; font-variant-numeric: tabular-nums; }
.my-gear .gear-total { margin: 0.3em 0; color: #e6dcc0; }
.my-gear .gear-total .help { margin-left: 0.5em; }
.skip { margin: 0.4rem 0 0 1.6rem; }
.skip summary { cursor: pointer; color: #c9c2ad; }
.skip summary .help { margin-left: 0.5em; }
.skip table { border-collapse: collapse; margin-top: 0.3rem; }
.skip th { font-weight: normal; color: #8a8170; font-size: 0.85em; padding: 0 0.8em; }
.skip td { padding: 0.05rem 0.8em 0.05rem 0; color: #c9c2ad; }
.skip td:not(:first-child) { text-align: center; }
.skip tr.unique td:first-child { color: #c9a26a; }
.score-options .endgame { display: block; margin-top: 0.3em; color: #f0a65a; font-size: 0.9em; }
.my-gear li.inactive { opacity: 0.45; }
.my-gear .weapon-sets { display: flex; flex-wrap: wrap; gap: 0.3rem 0.8rem; align-items: center; margin: 0.3rem 0; }
.my-gear .weapon-sets label { display: inline-flex; gap: 0.3em; align-items: center; cursor: pointer; }
</style>

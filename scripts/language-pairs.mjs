// How a language's texts are paired with the English ones (see build-language-data.mjs).

/** Same as statKey in src/item/french.ts. */
export const statKey = (text) => text.toLowerCase()
  .replace(/[+-]?\(?\d+(?:[.,]\d+)?(?:\s*[-–—]\s*[+-]?\d+(?:[.,]\d+)?)?\)?(?:\([^)]*\))?/g, "#")
  .replace(/[+-]#/g, "#").replace(/\s+/g, " ").trim().replace(/ё/g, "е");

/** "[Tag|shown text]" → "shown text". */
export const plain = (text) => text.replace(/\[(?:[^\]|]*\|)?([^\]]*)\]/g, "$1");

/** Developers' leftovers, never seen in the game. */
const LEFTOVER = /^\[(?:DNT|UNUSED)/;

/** English name → local name, from the same export in two languages, by id. */
export function itemNames(english, local) {
  const names = new Map();
  for (const [id, item] of Object.entries(english)) {
    const name = local[id]?.name;
    if (item.release_state === "released" && item.name && name && !LEFTOVER.test(item.name) && !names.has(item.name)) names.set(item.name, name);
  }
  return names;
}

/** Every local name of the items with this English name. */
export const allNames = (english, local, name) =>
  Object.entries(english).filter(([, item]) => item.name === name && item.release_state === "released").map(([id]) => local[id]?.name).filter(Boolean);

/**
 * Pairs two lists of the same names whose places can differ: those `known` say themselves; the others
 * only when as many are left on both sides between two known neighbours.
 */
export function alignNames(english, local, known) {
  const pairs = new Map();
  const at = new Map(local.map((name, i) => [name, i]));
  const taken = new Set();
  for (const en of english) {
    const name = known(en);
    if (name !== undefined && at.has(name)) { pairs.set(en, name); taken.add(name); }
  }
  for (let i = 0; i < english.length; i++) {
    if (pairs.has(english[i])) continue;
    let end = i;
    while (end < english.length && !pairs.has(english[end])) end++;
    const from = i ? at.get(pairs.get(english[i - 1])) : -1;
    const to = end < english.length ? at.get(pairs.get(english[end])) : local.length;
    const gap = local.slice(from + 1, to);
    if (to > from && gap.length === end - i && gap.every((name) => !taken.has(name)))
      gap.forEach((name, n) => { pairs.set(english[i + n], name); taken.add(name); });
    i = end;
  }
  return pairs;
}

const NUMBER = /[+-]?\(?\d+(?:[.,]\d+)?(?:\s*[-–—]\s*[+-]?\d+(?:[.,]\d+)?)?\)?/g;
const numbers = (text) => (text.match(NUMBER) ?? []).map((n) => n.replace(/[+()]/g, ""));
/**
 * The local text with "#" for each value, to be filled with the English text's own, in order.
 * Undefined when the values aren't the same ones, in the same order or in the `order` given: the text would be wrong.
 */
export function template(local, english, order) {
  const text = local.replace(NUMBER, "#").replace(/[+-]#/g, "#");
  const count = (t) => (t.match(/#/g) ?? []).length;
  if (count(text) !== count(english.replace(NUMBER, "#"))) return undefined;
  if (order) return text;
  const [a, b] = [numbers(local), numbers(english)];
  return a.length && b.length && a.length === b.length && a.join() !== b.join() ? undefined : text;
}

/** Collects local text ↔ English text pairs; a local text with several English ones keeps them all. */
export function pairKeys() {
  const byLocal = new Map(), texts = new Map(), exact = new Set(), orders = new Map();
  return {
    english: () => texts.keys(),
    /** `fromGame`: the game's own text, preferred to show an English one. False when it can't be used. */
    add(local, english, fromGame = false, order = valueOrder(local, english)) {
      const [from, to] = [statKey(local), statKey(english)];
      // Not translated in the game itself, or nothing but numbers.
      if (!from || !to || from === to || !/\p{L}/u.test(from)) return false;
      const found = byLocal.get(from) ?? byLocal.set(from, []).get(from);
      if (!found.includes(to)) found.push(to);
      if (order) orders.set(from, order);
      const shown = template(local.trim(), english, order);
      if (shown && (!texts.has(to) || (fromGame && !exact.has(to)))) {
        texts.set(to, shown);
        if (fromGame) exact.add(to);
      } else if (!texts.has(to)) texts.set(to, undefined);
      return true;
    },
    result() {
      const sorted = [...byLocal].sort(([a], [b]) => (a < b ? -1 : 1));
      return {
        toEnglish: Object.fromEntries(sorted.map(([from, to]) => [from, to[0]])),
        others: Object.fromEntries(sorted.filter(([, to]) => to.length > 1).map(([from, to]) => [from, to.slice(1)])),
        // The values' places, for the texts whose order isn't the English one's (see valueOrder).
        order: Object.fromEntries([...orders].sort(([a], [b]) => (a < b ? -1 : 1))),
        toLocal: Object.fromEntries([...texts].filter(([, text]) => text).sort(([a], [b]) => (a < b ? -1 : 1))),
      };
    },
  };
}

const inside = (value, { min = -Infinity, max = Infinity } = {}) => value >= min && value <= max;
/** Values telling the forms apart: singular, a few, many (1, 2, 5, 21…), and negative ones. */
const SAMPLES = [1, 2, 5, 11, 21, 22, 25, 50, 100, -1, -2, -5, -21, -50, 0];
const PLACE = /\{(\d+)(?::[^}]*)?\}/g;
const shownAs = (variant, values) => {
  if (variant.format.some((f, i) => f !== "ignore" && values[i] === undefined)) return undefined;
  return plain(variant.string);
};
/** The values of a text in order: the places of a stat's values ("{0}") and the fixed numbers. */
const slots = (text) => (text.match(new RegExp(`${PLACE.source}|${NUMBER.source}`, "g")) ?? []).map((v) => v.replace(/:[^}]*/, "").replace(/[+()]/g, ""));
/**
 * Where each value of the English text is in the local one ("{1}% … {0}" for "{0} … {1}%": [1, 0]).
 * Undefined when they are in the same order, or can't be compared.
 */
export function valueOrder(local, english) {
  const [mine, theirs] = [slots(local), slots(english)];
  if (mine.length !== theirs.length || mine.join() === theirs.join()) return undefined;
  const order = theirs.map((v) => mine.indexOf(v));
  return order.includes(-1) || new Set(order).size < order.length ? undefined : order;
}
/**
 * [local text, English text, valueOrder] of every form of each stat ("1 снаряд", "2 снаряда", "5 снарядов"…): for each
 * value, the form each language shows.
 */
export function pluralPairs(english, local, folder) {
  const byIds = new Map(english.map((s) => [s.ids.join(), s.English]));
  const pairs = [];
  for (const stat of local) {
    const [mine, theirs] = [stat[folder], byIds.get(stat.ids.join())];
    if (!mine || !theirs) continue;
    const seen = new Set();
    const size = stat.ids.length;
    // One value for every stat, then each one alone moving.
    const sets = SAMPLES.flatMap((v) => [Array(size).fill(v), ...(size > 1 ? Array.from({ length: size }, (_, i) => Array.from({ length: size }, (_, n) => (n === i ? v : 0))) : [])]);
    for (const values of sets) {
      const pick = (variants) => variants.find((variant) => variant.condition.every((c, i) => c.negated ? !inside(values[i], c) : inside(values[i], c)));
      const [a, b] = [pick(mine), pick(theirs)];
      if (!a || !b || seen.has(`${mine.indexOf(a)},${theirs.indexOf(b)}`)) continue;
      seen.add(`${mine.indexOf(a)},${theirs.indexOf(b)}`);
      const texts = [a, b].map((variant) => shownAs(variant, values)?.split("\n"));
      if (!texts[0] || !texts[1]) continue;
      const add = (mineText, theirText) => pairs.push([mineText.replace(PLACE, "#"), theirText.replace(PLACE, "#"), valueOrder(mineText, theirText)]);
      if (texts[0].length === texts[1].length) texts[0].forEach((line, i) => add(line, texts[1][i]));
      else add(texts[0].join(" "), texts[1].join(" "));
    }
  }
  return pairs;
}

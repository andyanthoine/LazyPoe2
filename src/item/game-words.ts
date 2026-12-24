// The words the game writes on a copied item, in each language of its client: one entry per language,
// read by the parser and by the few rules that look at a line's own text. Everything else (names, stat
// texts) is data: see french.ts and src/data. To add a language: one entry here, one in
// scripts/build-language-data.mjs, one in i18n.ts.

import type { Element } from "./weapon";
import type { Defences } from "./parser";

export type GameLanguage = "en" | "fr" | "es" | "ru";

/** How a modifier's header is read when its layout varies: loosely, by its words in any order. */
export interface HeaderWords {
  prefix: RegExp;
  suffix: RegExp;
  implicit: RegExp;
  unique: RegExp;
  fractured: RegExp;
  desecrated: RegExp;
  crafted: RegExp;
  /** Added to a unique by a Vaal currency; unset where the word isn't known. */
  vaal?: RegExp;
  tier: RegExp;
}

export interface GameWords {
  itemClass: RegExp;
  rarity: RegExp;
  itemLevel: RegExp;
  quality: RegExp;
  corrupted: string[];
  sanctified: string;
  mirrored: string;
  unidentified: string;
  /** "(Tier 2)" of an unidentified item. */
  unidentifiedTier: RegExp;
  rarities: Record<string, string>;
  /** Classes of loose gems. */
  gems: Record<string, "skill" | "support">;
  /** Undefined in English, whose exact header is MOD_HEADER (parser.ts). */
  header?: HeaderWords;
  /** "Requires: Level 61, 42 Dex", its older form being a section with a line of its own. */
  requires: RegExp;
  requirements: RegExp;
  level: RegExp;
  stack: RegExp;
  sockets: RegExp;
  /** "Quality (Attack Modifiers): +20%". */
  catalyst: RegExp;
  /** Catalyst categories by their word, where it isn't the English one. */
  catalysts?: [RegExp, string][];
  /** "Grants Skill: Level 17 X": what follows the colon, then the level and the name (`levelFirst`) or the reverse. */
  skill: RegExp;
  skillLevel: RegExp;
  levelFirst: boolean;
  /** The level's number between what precedes and follows it. */
  skillNumber: RegExp;
  allocates: string;
  hidden: RegExp;
  desecratedLine: RegExp;
  /** A hidden prefix's line, when its header doesn't say the side. */
  prefixLine: RegExp;
  /** "+1 Prefix Modifier allowed": the number, then the side. */
  limit: RegExp;
  /** "Can have 1 additional Crafted Modifier": the number. */
  crafted: RegExp;
  instilled?: RegExp;
  ravenTouched?: RegExp;
  cap: { is: RegExp; more: RegExp; words: RegExp };
  resistances: Record<Element, RegExp>;
  unscalable: RegExp;
  /** A line with two values, a hit's lowest and highest ("Adds 1 to 5"). */
  adds: RegExp;
  defences: Record<keyof Defences, RegExp>;
  weapon: { physical: RegExp; elemental: RegExp; chaos: RegExp; attacksPerSecond: RegExp; elements: Record<Element, RegExp> };
  /** The line put above the name of an item the character can't use. */
  cannotUse?: string;
}

export const GAME_WORDS: Record<GameLanguage, GameWords> = {
  en: {
    itemClass: /^Item Class: (.+)$/,
    rarity: /^Rarity: (.+)$/,
    itemLevel: /^Item Level: (\d+)/,
    quality: /^Quality: \+(\d+)%/,
    corrupted: ["Corrupted", "Twice Corrupted"],
    sanctified: "Sanctified",
    mirrored: "Mirrored",
    unidentified: "Unidentified",
    unidentifiedTier: /\(Tier ?:? ?(\d+)\)$/,
    rarities: {},
    gems: { "Skill Gems": "skill", "Support Gems": "support" },
    requires: /^(?:Requires|Requirements)\s*:?\s*Level\s*:?\s*(\d+)/i,
    requirements: /^Requirements/i,
    level: /^Level\s*:\s*(\d+)/i,
    stack: /^Stack Size\s*:\s*([\d\s.,\u00a0]+)\//,
    sockets: /^Sockets\s*:\s*(.*?)\s*$/,
    catalyst: /^Quality\s*\(([^)]+)\)\s*:\s*\+(\d+)%/,
    skill: /^Grants Skill\s*:\s*(.+)$/i,
    skillLevel: /^Level\s+(\d+)\s+(.+)$/i,
    levelFirst: true,
    skillNumber: /(Level\s+)\d+()/i,
    allocates: "Allocates",
    hidden: /Unrevealed|^Desecrated (?:Prefix|Suffix)$/i,
    desecratedLine: /Unrevealed|Desecrated/i,
    prefixLine: /prefix/i,
    limit: /^([+-]?\d+)(?:\([^)]*\))? (prefix|suffix) modifiers? allowed\b/i,
    // A rune a simulated step socketed starts with its target ("All Equipment: ").
    crafted: /^(?:All Equipment: )?Can have (\d+)(?:\([^)]*\))? additional Crafted Modifiers?$/i,
    instilled: /^Can have (\d+)(?:\([^)]*\))? additional Instilled Modifiers?$/,
    ravenTouched: /(?:^|: )Raven-Touched$/,
    cap: { is: /^Maximum Quality is (\d+) ?%/i, more: /^\+?(\d+)(?:\([^)]*\))? ?% to Maximum Quality/i, words: /maximum quality/i },
    resistances: { fire: /^to Fire Resistance$/i, cold: /^to Cold Resistance$/i, lightning: /^to Lightning Resistance$/i },
    unscalable: /\s*[—–-]\s*Unscalable Value$/i,
    adds: /\badds\b/i,
    defences: { armour: /^Armour ?: (\d+)/, evasion: /^(?:Evasion Rating|Evasion) ?: (\d+)/, energyShield: /^Energy Shield ?: (\d+)/ },
    weapon: {
      physical: /^Physical Damage ?: (.+)$/i,
      elemental: /^(?:Elemental|Fire|Cold|Lightning) Damage ?: (.+)$/i,
      chaos: /^Chaos Damage ?: (.+)$/i,
      attacksPerSecond: /^Attacks per Second ?: (\d+(?:[.,]\d+)?)/i,
      elements: { fire: /^Fire Damage ?:/i, cold: /^Cold Damage ?:/i, lightning: /^Lightning Damage ?:/i },
    },
    cannotUse: "You cannot use this item. Its stats will be ignored",
  },
  es: {
    itemClass: /^Clase de objeto: (.+)$/,
    rarity: /^Rareza: (.+)$/,
    itemLevel: /^Nivel de objeto: (\d+)/,
    quality: /^Calidad: \+(\d+)%/,
    corrupted: ["Corrupto"],
    sanctified: "Santificado",
    mirrored: "Reflejado",
    unidentified: "Sin identificar",
    unidentifiedTier: /\(Grado ?:? ?(\d+)\)$/,
    rarities: { Normal: "Normal", Mágico: "Magic", Raro: "Rare", Único: "Unique" },
    gems: {},
    header: {
      prefix: /prefijo/i, suffix: /sufijo/i, implicit: /implícito/i, unique: /único/i,
      fractured: /fracturado/i, desecrated: /profanado/i, crafted: /fabricación/i, tier: /Grado ?: ?(\d+)/,
    },
    requires: /^Requiere\s*:?\s*Nivel\s*:?\s*(\d+)/i,
    requirements: /^(?!)/,
    level: /^Nivel\s*:\s*(\d+)/i,
    stack: /^Tamaño de la pila\s*:\s*([\d\s.,\u00a0]+)\//,
    sockets: /^Engarces\s*:\s*(.*?)\s*$/,
    catalyst: /^Calidad\s*\(([^)]+)\)\s*:\s*\+(\d+)%/,
    skill: /^Otorga la habilidad\s*:\s*(.+)$/i,
    skillLevel: /^(.+?) de nivel (\d+)(\s*\([^)]*\))?$/i,
    levelFirst: false,
    skillNumber: /(Nivel\s+)\d+()/i,
    allocates: "Asigna",
    hidden: /sin revelar/i,
    desecratedLine: /Profan|sin revelar/i,
    prefixLine: /prefijo/i,
    limit: /^([+-]?\d+)(?:\([^)]*\))? modificador(?:es)? de (prefijo|sufijo) permitidos?(?![\p{L}])/iu,
    crafted: /^Puede tener (\d+)(?:\([^)]*\))? modificador(?:es)? de fabricación adicional(?:es)?$/i,
    cap: { is: /^La calidad máxima es(?: de)? (\d+) ?%/i, more: /^\+?(\d+)(?:\([^)]*\))? ?% a la calidad máxima/i, words: /calidad máx/i },
    resistances: { fire: /^a la resistencia al fuego$/i, cold: /^a la resistencia al hielo$/i, lightning: /^a la resistencia al rayo$/i },
    // Its words aren't known: the English ones.
    unscalable: /\s*[—–-]\s*Unscalable Value$/i,
    adds: /^Agrega de /i,
    defences: { armour: /^Armadura ?: (\d+)/, evasion: /^Índice de evasión ?: (\d+)/, energyShield: /^Escudo de energía ?: (\d+)/ },
    weapon: {
      physical: /^Daño físico ?: (.+)$/i,
      elemental: /^Daño (?:elemental|de fuego|de frío|de rayo) ?: (.+)$/i,
      chaos: /^Daño de caos ?: (.+)$/i,
      attacksPerSecond: /^Ataques por segundo ?: (\d+(?:[.,]\d+)?)/i,
      elements: { fire: /^Daño de fuego ?:/i, cold: /^Daño de frío ?:/i, lightning: /^Daño de rayo ?:/i },
    },
  },
  fr: {
    itemClass: /^Classe d['’]objet ?: (.+)$/,
    rarity: /^Raret[ée] ?: (.+)$/,
    itemLevel: /^Niveau de l['’]objet ?: (\d+)/,
    quality: /^Qualit[ée] ?: \+(\d+)%/,
    corrupted: ["Corrompu"],
    sanctified: "Sanctifié",
    mirrored: "Reflété",
    unidentified: "Non identifié",
    unidentifiedTier: /\((?:Palier|Rang) ?:? ?(\d+)\)$/,
    rarities: { Normal: "Normal", Magique: "Magic", Rare: "Rare", Unique: "Unique" },
    gems: {},
    header: {
      prefix: /pr[ée]fixe/i, suffix: /suffixe/i, implicit: /implicite/i, unique: /unique/i,
      fractured: /fissur[ée]/i, desecrated: /profan[ée]/i, crafted: /artisanat/i, tier: /(?:Palier|Rang) ?: ?(\d+)/,
    },
    requires: /^(?:N[ée]cessite|Requiert|Pr[ée]requis)\s*:?\s*Niveau\s*:?\s*(\d+)/i,
    requirements: /^(?:Pr[ée]requis|N[ée]cessite)/i,
    level: /^Niveau\s*:\s*(\d+)/i,
    stack: /^(?:Taille de la pile|Taille de pile|Taille de l['’]ensemble)\s*:\s*([\d\s.,\u00a0]+)\//,
    sockets: /^Ch[âa]sses\s*:\s*(.*?)\s*$/,
    catalyst: /^Qualit[ée]\s*\(([^)]+)\)\s*:\s*\+(\d+)%/,
    skill: /^(?:Conf[èe]re la comp[ée]tence|Octroie l['’]Aptitude)\s*:\s*(.+)$/i,
    skillLevel: /^Niveau\s+(\d+)\s+(.+)$/i,
    levelFirst: true,
    skillNumber: /(Niveau\s+)\d+()/i,
    allocates: "Attribue",
    hidden: /non révél/i,
    desecratedLine: /Profan|non révél/i,
    prefixLine: /pr[ée]fixe?/i,
    limit: /^([+-]?\d+)(?:\([^)]*\))? modificateurs? (préfixe|suffixe) autorisés?(?![\p{L}])/iu,
    crafted: /^Peut avoir (\d+)(?:\([^)]*\))? Modificateurs? d['’]artisanat supplémentaires?$/i,
    cap: { is: /^La Qualit[ée] maximale est(?: de)? (\d+) ?%/i, more: /^\+?(\d+)(?:\([^)]*\))? ?% à la Qualit[ée] maximale/i, words: /qualit[ée] max/i },
    resistances: { fire: /^à la R[ée]sistance au feu$/i, cold: /^à la R[ée]sistance au froid$/i, lightning: /^à la R[ée]sistance à la foudre$/i },
    unscalable: /\s*[—–-]\s*Valeur non modulable$/i,
    adds: /ajoute/i,
    defences: { armour: /^Armure ?: (\d+)/, evasion: /^(?:Score d['’][ée]vasion|[ÉE]vasion) ?: (\d+)/, energyShield: /^Bouclier d['’][ée]nergie ?: (\d+)/ },
    weapon: {
      physical: /^D[ée]g[âa]ts physiques ?: (.+)$/i,
      elemental: /^D[ée]g[âa]ts (?:[ée]l[ée]mentaires|de feu|de froid|de foudre) ?: (.+)$/i,
      chaos: /^D[ée]g[âa]ts de chaos ?: (.+)$/i,
      attacksPerSecond: /^Attaques par seconde ?: (\d+(?:[.,]\d+)?)/i,
      elements: { fire: /^D[ée]g[âa]ts de feu ?:/i, cold: /^D[ée]g[âa]ts de froid ?:/i, lightning: /^D[ée]g[âa]ts de foudre ?:/i },
    },
  },
  // Labels seen on real copies of a Russian client; the others are the client's own texts, as Exiled
  // Exchange 2 extracts them (docs/russian-game-data.md says which).
  ru: {
    itemClass: /^Класс предмета: (.+)$/,
    rarity: /^Редкость: (.+)$/,
    itemLevel: /^Уровень предмета: (\d+)/,
    quality: /^Качество: \+(\d+)%/,
    corrupted: ["Осквернено", "Дважды осквернено"],
    sanctified: "Освящено",
    mirrored: "Отражено",
    unidentified: "Неопознано",
    unidentifiedTier: /\(Ранг ?:? ?(\d+)\)$/,
    rarities: { Обычный: "Normal", Волшебный: "Magic", Редкий: "Rare", Уникальный: "Unique", Камень: "Gem", Валюта: "Currency", "Гадальная карта": "Divination Card", Задание: "Quest" },
    gems: { "Камни умений": "skill", "Камни поддержки": "support" },
    header: {
      prefix: /префикс/i, suffix: /суффикс/i, implicit: /собственное свойство/i, unique: /уникальное свойство/i,
      fractured: /расколотое/i, desecrated: /очерн[её]нное/i, crafted: /ремесленное/i, vaal: /свойство ваал/i, tier: /(?:Уровень|Ранг) ?: ?(\d+)/,
    },
    requires: /^(?:Требуется|Требования)\s*:?\s*Уровень\s*:?\s*(\d+)/i,
    requirements: /^Требования/i,
    level: /^Уровень\s*:\s*(\d+)/i,
    stack: /^Размер стопки\s*:\s*([\d\s.,\u00a0]+)\//,
    sockets: /^Гн[её]зда\s*:\s*(.*?)\s*$/,
    catalyst: /^Качество\s*\(([^)]+)\)\s*:\s*\+(\d+)%/,
    // The words the game puts in its catalysts' own descriptions.
    catalysts: [
      [/здоровья/i, "life"], [/маны/i, "mana"], [/брони|уклонения|щита|защит/i, "defences"], [/физическ/i, "physical"], [/огня/i, "fire"], [/холода/i, "cold"],
      [/молнии/i, "lightning"], [/хаоса/i, "chaos"], [/атак/i, "attack"], [/чар/i, "caster"], [/скорост/i, "speed"], [/характеристик/i, "attribute"], [/приспешник/i, "minion"],
    ],
    skill: /^Дарует умение\s*:\s*(.+)$/i,
    skillLevel: /^(.+?) (\d+) уровня(\s*\([^)]*\))?$/i,
    levelFirst: false,
    skillNumber: /( )\d+( уровня)/i,
    allocates: "Активирует",
    hidden: /нераскрыт|^Очерн[её]нный (?:префикс|суффикс)$/i,
    desecratedLine: /нераскрыт|очерн[её]нн/i,
    prefixLine: /префикс/i,
    limit: /^([+-]?\d+)(?:\([^)]*\))? допустим\p{L}+ свойств\p{L}*-(префикс|суффикс)\p{L}*$/iu,
    crafted: /^Может иметь дополнительн\p{L}+ ремесленн\p{L}+ свойств\p{L}*: (\d+)(?:\([^)]*\))?$/iu,
    instilled: /^Может иметь (\d+)(?:\([^)]*\))? дополнительн\p{L}+ свойств\S* зачарования$/iu,
    ravenTouched: /(?:^|: )Касание ворона$/i,
    cap: { is: /^Максимальное качество равно (\d+) ?%/i, more: /^\+?(\d+)(?:\([^)]*\))? ?% к максимальному качеству/i, words: /максимальн\p{L}+ качеств/iu },
    resistances: { fire: /^к сопротивлению огню$/i, cold: /^к сопротивлению холоду$/i, lightning: /^к сопротивлению молнии$/i },
    unscalable: /\s*[—–-]\s*Неизменяемое значение$/i,
    adds: /^Добавляет от /i,
    defences: { armour: /^Броня ?: (\d+)/, evasion: /^Уклонение ?: (\d+)/, energyShield: /^Энергетический щит ?: (\d+)/ },
    weapon: {
      physical: /^Физический урон ?: (.+)$/i,
      elemental: /^Урон от (?:стихий|огня|холода|молнии) ?: (.+)$/i,
      chaos: /^Урон (?:от хаоса|хаосом) ?: (.+)$/i,
      attacksPerSecond: /^Атак в секунду ?: (\d+(?:[.,]\d+)?)/i,
      elements: { fire: /^Урон от огня ?:/i, cold: /^Урон от холода ?:/i, lightning: /^Урон от молнии ?:/i },
    },
    cannotUse: "Вы не можете использовать этот предмет, его параметры не будут учтены",
  },
};

export const GAME_LANGUAGES = Object.keys(GAME_WORDS) as GameLanguage[];
export const ALL_WORDS = Object.values(GAME_WORDS);

/** The first match among the languages' own patterns: a line says by itself which one it is in. */
export function firstMatch(patterns: readonly RegExp[], text: string): RegExpExecArray | null {
  for (const re of patterns) {
    const m = re.exec(text);
    if (m) return m;
  }
  return null;
}
/** One pattern of every language. */
export const everyWord = (pick: (words: GameWords) => RegExp | undefined): RegExp[] => ALL_WORDS.map(pick).filter((re): re is RegExp => !!re);

const UNSCALABLE = everyWord((w) => w.unscalable);
/** The line without what the game adds after it: "(implicit)", "(rune)"…, " — Unscalable Value". */
export const bareLine = (line: string): string =>
  UNSCALABLE.reduce((text, re) => text.replace(re, ""), line).replace(/\s*\((?:implicit|implicite|rune|enchant|crafted|fractured|desecrated|augmented)\)$/i, "");
/** Whether a line is a prefix's, from the word the game uses for the side ("prefix", "préfixe", "префикс"). */
export const isPrefixWord = (word: string) => /^(?:pr|пр)/i.test(word);

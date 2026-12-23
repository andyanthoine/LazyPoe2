import { describe, expect, it } from "vitest";
import modData from "../data/mod-data.json";
import { parseItem } from "./parser";
import { currentModTiers, desecratedMods, possibleMods, type ModData } from "./possible-mods";
import { modFamilies } from "./craft-catalogue";
import rareBoots from "./fixtures/rare-boots.txt?raw";
import rareGloves from "./fixtures/rare-gloves.txt?raw";

const data = modData as unknown as ModData;

describe("possibleMods", () => {
  it("computes the same tiers as the game for existing mods", () => {
    // Tiers shown in game: Rotund T3, Aqua T4 (boots); of the Kiln T5 (gloves).
    const boots = possibleMods({ ...parseItem(rareBoots)!, mods: [] }, data)!;
    const tierOf = (families: typeof boots.prefixes, name: string) =>
      families.flatMap((f) => f.tiers).find((t) => t.name === name)?.tier;
    expect(tierOf(boots.prefixes, "Rotund")).toBe(3);
    expect(tierOf(boots.prefixes, "Aqua")).toBe(4);

    const gloves = possibleMods({ ...parseItem(rareGloves)!, mods: [] }, data)!;
    expect(tierOf(gloves.suffixes, "of the Kiln")).toBe(5);
  });

  it("excludes families already on the item", () => {
    const boots = parseItem(rareBoots)!;
    const result = possibleMods(boots, data)!;
    expect(result.baseName).toBe("Charmed Shoes");
    const types = [...result.prefixes, ...result.suffixes].map((f) => f.type);
    expect(types).not.toContain("IncreasedLife");
    expect(types).not.toContain("ChaosResistance");
    expect(types).toContain("FireResistance");
  });

  it("only offers tiers allowed by the item level", () => {
    const boots = { ...parseItem(rareBoots)!, itemLevel: 10 };
    const result = possibleMods(boots, data)!;
    for (const family of [...result.prefixes, ...result.suffixes]) {
      for (const tier of family.tiers) expect(tier.level).toBeLessThanOrEqual(10);
    }
  });

  it("finds the base of a magic item from its full name", () => {
    const magic = { ...parseItem(rareBoots)!, rarity: "Magic", name: undefined, baseType: "Rotund Charmed Shoes of Exile" };
    expect(possibleMods(magic, data)?.baseName).toBe("Charmed Shoes");
  });

  it("handles waystones (area mods, tier given by the waystone tier)", () => {
    const text = [
      "Item Class: Waystones",
      "Rarity: Rare",
      "Unholy Panorama",
      "Waystone (Tier 7)",
      "--------",
      '{ Prefix Modifier "Puncturing" (Tier: 1) }',
      "Monsters have 15(10-15)% chance to inflict Bleeding on Hit",
    ].join("\n");
    const result = possibleMods(parseItem(text)!, data)!;
    expect(result.baseName).toBe("Waystone (Tier 7)");
    const all = [...result.prefixes, ...result.suffixes];
    expect(all.length).toBeGreaterThan(5);
    // Only waystone mods, and bleeding is excluded because it is already there.
    expect(all.every((f) => f.tiers.every((t) => !/to maximum Life$/.test(t.text)))).toBe(true);
    expect(all.some((f) => /Bleeding/.test(f.tiers[0].text))).toBe(false);
  });

  it("disambiguates colliding kind+name mods by normalized stat lines", () => {
    const beltWithLife = parseItem([
      "Item Class: Belts",
      "Rarity: Rare",
      "Bramble Buckle",
      "Rawhide Belt",
      "--------",
      "Item Level: 80",
      "--------",
      '{ Prefix Modifier "Fecund" (Tier: 1) }',
      "+165(160-179) to maximum Life",
    ].join("\n"))!;
    const lifeResult = possibleMods(beltWithLife, data)!;
    const lifeTypes = lifeResult.prefixes.map((f) => f.type);
    expect(lifeTypes).not.toContain("IncreasedLife");
    expect(lifeTypes).toContain("AllFlaskChargeGeneration");
    expect(currentModTiers(beltWithLife, data)[0]?.[0]?.text).toContain("maximum Life");
    expect(modFamilies(beltWithLife, data)).toEqual(["IncreasedLife"]);

    const beltWithFlask = parseItem([
      "Item Class: Belts",
      "Rarity: Rare",
      "Bramble Buckle",
      "Rawhide Belt",
      "--------",
      "Item Level: 80",
      "--------",
      '{ Prefix Modifier "Fecund" (Tier: 3) }',
      "Flasks gain 0.45(0.43-0.48) charges per Second",
    ].join("\n"))!;
    const flaskResult = possibleMods(beltWithFlask, data)!;
    const flaskTypes = flaskResult.prefixes.map((f) => f.type);
    expect(flaskTypes).not.toContain("AllFlaskChargeGeneration");
    expect(flaskTypes).toContain("IncreasedLife");
    expect(currentModTiers(beltWithFlask, data)[0]?.[0]?.text).toContain("charges per Second");
    expect(modFamilies(beltWithFlask, data)).toEqual(["AllFlaskChargeGeneration"]);
  });

  it("blocks clashing regular mod groups for Desecrated and Bloodforged mods without false positives", () => {
    const ringWithUlaman = parseItem([
      "Item Class: Rings",
      "Rarity: Rare",
      "Dread Band",
      "Iron Ring",
      "--------",
      "Item Level: 80",
      "--------",
      '{ Desecrated Suffix Modifier "of Ulaman" (Tier: 1) }',
      "+12(9-15) to Strength and Dexterity",
    ].join("\n"))!;
    const ringPossible = possibleMods(ringWithUlaman, data)!;
    const ringSuffixTypes = ringPossible.suffixes.map((f) => f.type);
    expect(ringSuffixTypes).not.toContain("Strength");
    expect(ringSuffixTypes).not.toContain("Dexterity");
    expect(ringSuffixTypes).toContain("Intelligence");
    expect(modFamilies(ringWithUlaman, data)).toEqual(["StrengthAndDexterity"]);
    const ringDesecratedTypes = desecratedMods(ringWithUlaman, data)!.suffixes.map((f) => f.type);
    expect(ringDesecratedTypes).not.toContain("StrengthAndDexterity");
    expect(ringDesecratedTypes).toContain("IncreasedSkillSpeed");

    const amuletWithBlood = parseItem([
      "Item Class: Amulets",
      "Rarity: Rare",
      "Crimson Choker",
      "Crimson Amulet",
      "--------",
      "Item Level: 80",
      "--------",
      '{ Fractured Suffix Modifier "of Blood" (Tier: 1) }',
      "+2(2-3) to Level of all Warcry Skill Gems",
    ].join("\n"))!;
    const amuletPossible = possibleMods(amuletWithBlood, data)!;
    const amuletTypes = [...amuletPossible.prefixes, ...amuletPossible.suffixes].map((f) => f.type);
    expect(amuletTypes).not.toContain("GlobalIncreaseSpellSkillGemLevel");
    expect(amuletTypes).not.toContain("GlobalIncreaseMeleeSkillGemLevel");
    expect(amuletTypes).toContain("FireResistance");
    expect(modFamilies(amuletWithBlood, data)).toEqual(["GlobalIncreaseWarcrySkillGemLevel"]);
  });
});

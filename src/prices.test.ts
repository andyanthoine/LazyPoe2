import { describe, expect, it } from "vitest";
import { convertedPriceLabel } from "./prices";

// Values in the league's primary currency (exalted here): 1 div = 100 ex,
// 1 chaos = 2 ex, 1 Orb of Chance = 0.5 ex.
const snapshot = {
  values: { "Exalted Orb": 1, "Chaos Orb": 2, "Divine Orb": 100, "Orb of Chance": 0.5 },
  units: { exalted: 1, chaos: 2, divine: 100 },
};

describe("convertedPriceLabel", () => {
  it("converts a Chance-priced listing into the chosen units", () => {
    expect(convertedPriceLabel(10, "chance", ["chaos", "exalted", "divine"], snapshot)).toBe("≈ 5 ex · 2.5 c · 0.05 div");
  });

  it("shows nothing when the listing already uses a chosen unit", () => {
    expect(convertedPriceLabel(3, "divine", ["exalted", "divine"], snapshot)).toBe("");
  });

  it("converts a chosen-unit listing when that unit is not chosen", () => {
    expect(convertedPriceLabel(1, "divine", ["exalted"], snapshot)).toBe("≈ 100 ex");
  });

  it("shows nothing without units, a snapshot, or a known value", () => {
    expect(convertedPriceLabel(10, "chance", [], snapshot)).toBe("");
    expect(convertedPriceLabel(10, "chance", ["exalted"], null)).toBe("");
    expect(convertedPriceLabel(10, "unknown-currency", ["exalted"], snapshot)).toBe("");
  });
});

import { describe, expect, it } from "vitest";
import { LibError, formatQty } from "../../src/lib";
import { gold, libSources, silver } from "./fixtures";

describe("AT-FR-34-a", () => {
  it("formats quantities with the descriptor's base unit and display_dp", () => {
    expect(formatQty({ value: "1200000", unit_code: "kg" }, silver)).toBe("120.0000kg");
    expect(formatQty({ value: "1000000", unit_code: "g" }, gold)).toBe("100.0000g");
  });

  it("takes the suffix from the descriptor, not the code", () => {
    const tola = { ...gold, base_unit: "tola", rate_basis: { value: "10000", unit_code: "tola" } };
    expect(formatQty({ value: "1000000", unit_code: "tola" }, tola)).toBe("100.0000tola");
  });

  it("shows extra digits beyond display_dp instead of rounding", () => {
    const dp2 = { ...silver, display_dp: 2 };
    expect(formatQty({ value: "1200000", unit_code: "kg" }, dp2)).toBe("120.00kg");
    expect(formatQty({ value: "1200150", unit_code: "kg" }, dp2)).toBe("120.015kg");
    expect(formatQty({ value: "-1234567890", unit_code: "kg" }, dp2)).toBe("−1,23,456.789kg");
  });

  it("raises UNIT_MISMATCH when the qty unit is not the base unit", () => {
    try {
      formatQty({ value: "1000000", unit_code: "g" }, silver);
      expect.unreachable();
    } catch (e) {
      expect(e).toBeInstanceOf(LibError);
      expect((e as LibError).code).toBe("UNIT_MISMATCH");
    }
  });

  it("has no unit or metal literal in src/lib", () => {
    const sources = libSources();
    expect(sources.length).toBeGreaterThan(0);
    const banned = new Set(["kg", "g", "10g", "gram", "kilogram"]);
    for (const { file, text } of sources) {
      const literals = [...text.matchAll(/"((?:[^"\\\n]|\\.)*)"|'((?:[^'\\\n]|\\.)*)'|`((?:[^`\\]|\\.)*)`/g)].map(
        (m) => m[1] ?? m[2] ?? m[3],
      );
      for (const lit of literals) {
        expect(banned.has(lit.toLowerCase()), `${file}: "${lit}"`).toBe(false);
      }
      expect(/silver|gold/i.test(text), file).toBe(false);
    }
  });
});

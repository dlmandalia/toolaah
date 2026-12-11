import { describe, expect, it } from "vitest";
import { LibError, formatMoney, rateLabel, roundExactRupee, valueAtRate } from "../../src/lib";
import { gold, silver } from "./fixtures";

function codeOf(fn: () => unknown): string {
  try {
    fn();
  } catch (e) {
    expect(e).toBeInstanceOf(LibError);
    return (e as LibError).code;
  }
  throw new Error("expected a LibError");
}

describe("AT-FR-77-a", () => {
  it("prices 100 g at 70000/10 g as 7,00,000", () => {
    const exact = valueAtRate({ value: "1000000", unit_code: "g" }, "7000000", gold);
    expect(exact).toEqual({ numer: 70000000n, denom: 1n });
    expect(formatMoney(roundExactRupee(exact))).toBe("₹7,00,000");
  });

  it("prices a kg quantity per kg", () => {
    const exact = valueAtRate({ value: "1200000", unit_code: "kg" }, "9400000", silver);
    expect(exact).toEqual({ numer: 1128000000n, denom: 1n });
    expect(formatMoney(roundExactRupee(exact))).toBe("₹1,12,80,000");
  });

  it("keeps sub-paise exact in lowest terms and rounds once", () => {
    const exact = valueAtRate({ value: "1", unit_code: "g" }, "7000000", gold);
    expect(exact).toEqual({ numer: 70n, denom: 1n });
    const third = valueAtRate({ value: "1", unit_code: "g" }, "1", { ...gold, rate_basis: { value: "3", unit_code: "g" } });
    expect(third).toEqual({ numer: 1n, denom: 3n });
    expect(roundExactRupee({ numer: 150n, denom: 1n })).toBe("200");
    expect(roundExactRupee({ numer: -150n, denom: 1n })).toBe("-200");
    expect(roundExactRupee({ numer: 149n, denom: 1n })).toBe("100");
  });

  it("labels the rate basis", () => {
    expect(rateLabel(silver)).toBe("₹/kg");
    expect(rateLabel(gold)).toBe("₹/10g");
  });

  it("rejects a zero or negative basis", () => {
    const zero = { ...gold, rate_basis: { value: "0", unit_code: "g" } };
    const neg = { ...gold, rate_basis: { value: "-100000", unit_code: "g" } };
    for (const d of [zero, neg]) {
      expect(["INVALID_DESCRIPTOR", "INVALID_BASIS"]).toContain(
        codeOf(() => valueAtRate({ value: "1000000", unit_code: "g" }, "7000000", d)),
      );
      expect(["INVALID_DESCRIPTOR", "INVALID_BASIS"]).toContain(codeOf(() => rateLabel(d)));
    }
  });
});

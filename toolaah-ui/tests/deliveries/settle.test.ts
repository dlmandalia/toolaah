import { describe, expect, it } from "vitest";
import { modeDefault, settleProjection, validSettlement, type SettleBasis } from "../../src/screens/deliveries";
import { dec, type Dec } from "../../src/screens/desk";

/** The prototype's calc(), verbatim but for reading the two inputs: difference 1kg, opening 0.600kg. */
function prototypeCalc(priced: string, rate: string): string {
  const q = Number(priced);
  const r = Number(rate);
  return q < 0 || q > 1 || (q > 0 && r <= 0)
    ? "Enter priced weight between 0 and 1kg and a positive rate when pricing."
    : `Price ${q.toFixed(3)}kg = ₹${(q * r).toLocaleString("en-IN")}. Carry ${(1 - q).toFixed(3)}kg. Projected closing: customer owes us ${(1.6 - q).toFixed(3)}kg.`;
}

const d = (s: string): Dec => dec(s) as Dec;

const PROTOTYPE_BASIS: SettleBasis = { difference: d("1.000"), opening: d("0.600"), debtor: "customer", unit: "kg" };

describe("settle weight projection (SCR-14)", () => {
  it("equals the prototype's calc() on its figures", () => {
    const cases: [string, string][] = [
      ["0.4", "94600"],
      ["0", "94600"],
      ["1", "94600"],
      ["1.2", "94600"],
      ["-0.1", "94600"],
      ["0.4", "0"],
      ["0", "0"],
      ["", "94600"],
      ["0.4", ""],
      ["0.125", "94600.5"],
      ["0.999", "1"],
    ];
    for (const [q, r] of cases) expect(settleProjection(q, r, PROTOTYPE_BASIS), `${q} @ ${r}`).toBe(prototypeCalc(q, r));
  });

  it("uses the read figures: difference, opening balance, debtor and unit", () => {
    const basis: SettleBasis = { difference: d("0.500"), opening: d("0"), debtor: "supplier", unit: "kg" };
    expect(settleProjection("0.2", "100000", basis)).toBe(
      "Price 0.200kg = ₹20,000. Carry 0.300kg. Projected closing: supplier owes us 0.300kg.",
    );
    expect(settleProjection("0.6", "100000", basis)).toBe(
      "Enter priced weight between 0 and 0.5kg and a positive rate when pricing.",
    );
    expect(validSettlement(d("0.5"), d("1"), basis)).toBe(true);
    expect(validSettlement(d("0.2"), d("0"), basis)).toBe(false);
  });

  it("is exact where floats are not: weights and rupees never pick up binary noise", () => {
    // Floats: 31.2 - 30 = 1.1999999999999993 and 0.1 * 3 = 0.30000000000000004.
    const basis: SettleBasis = { difference: d("1.200"), opening: d("0.100"), debtor: "customer", unit: "kg" };
    expect(settleProjection("0.3", "0.1", basis)).toBe(
      "Price 0.300kg = ₹0.03. Carry 0.900kg. Projected closing: customer owes us 1.000kg.",
    );
    expect(settleProjection("1.3", "1", basis)).toBe(
      "Enter priced weight between 0 and 1.2kg and a positive rate when pricing.",
    );
    expect(settleProjection("0.123", "12345678.9", basis)).toBe(
      "Price 0.123kg = ₹15,18,518.505. Carry 1.077kg. Projected closing: customer owes us 1.177kg.",
    );
    expect(settleProjection("abc", "1", basis)).toBe(
      "Enter priced weight between 0 and 1.2kg and a positive rate when pricing.",
    );
  });

  it("setMode(): all prices the difference, carry prices nothing, part starts at 0.4 and stays editable", () => {
    expect(modeDefault("all", PROTOTYPE_BASIS)).toEqual({ priced: "1", editable: false });
    expect(modeDefault("carry", PROTOTYPE_BASIS)).toEqual({ priced: "0", editable: false });
    expect(modeDefault("part", PROTOTYPE_BASIS)).toEqual({ priced: "0.4", editable: true });
  });
});

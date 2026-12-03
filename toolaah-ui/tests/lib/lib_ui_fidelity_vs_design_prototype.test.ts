import { describe, expect, it } from "vitest";
import { formatMoney, formatRate, rateLabel } from "../../src/lib";
import { gold, silver } from "./fixtures";

describe("lib_ui_fidelity_vs_design_prototype", () => {
  it("produces the prototype money and rate strings", () => {
    expect(formatMoney("14250000")).toBe("₹1,42,500");
    expect(formatRate("14250000", gold)).toBe("₹1,42,500/10g");
    expect(formatRate("9400000", silver)).toBe("₹94,000/kg");
    expect(formatMoney("-50000")).toBe("−₹500");
  });

  it("produces the prototype metal labels", () => {
    expect(`${silver.name} · ${rateLabel(silver)}`).toBe("Silver · ₹/kg");
    expect(`${gold.name} · ${rateLabel(gold)}`).toBe("Gold · ₹/10g");
  });
});

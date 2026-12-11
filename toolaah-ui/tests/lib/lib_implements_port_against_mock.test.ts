import { describe, expect, it } from "vitest";
import {
  PRICING_NAMES,
  formatMoney,
  formatQty,
  formatRate,
  pricingName,
  roundExactRupee,
  roundRupee,
  valueAtRate,
  type Money,
  type PricingType,
  type Qty,
} from "../../src/lib";
import { gold, readRepoFile } from "./fixtures";

/** A Trade-like literal in the exact OpenAPI wire shape, built with no server. */
type TradeWire = {
  id: number;
  ref: string;
  version: number;
  side: "buy" | "sell";
  pricing_type: PricingType;
  trade_type: string;
  counterparty_id: number;
  commodity_id: number;
  qty: Qty;
  rate_paise: Money;
  amount_paise: Money;
};

describe("lib_implements_port_against_mock", () => {
  it("formats a wire-shaped trade with no server", () => {
    const trade: TradeWire = {
      id: 1,
      ref: "T-1",
      version: 1,
      side: "buy",
      pricing_type: "FIXED_MCX",
      trade_type: "regular",
      counterparty_id: 7,
      commodity_id: 2,
      qty: { value: "1000000", unit_code: "g" },
      rate_paise: "7000000",
      amount_paise: "70000049",
    };
    expect(pricingName(trade.pricing_type)).toBe("Fixed (MCX)");
    expect(formatQty(trade.qty, gold)).toBe("100.0000g");
    expect(formatRate(trade.rate_paise, gold)).toBe("₹70,000/10g");
    expect(formatMoney(roundExactRupee(valueAtRate(trade.qty, trade.rate_paise, gold)))).toBe("₹7,00,000");
    expect(roundRupee(trade.amount_paise)).toEqual({ rounded: "70000000", round_off: "-49" });
  });

  it("names every pricing_type in contracts/openapi/core-v1.yaml", () => {
    const yaml = readRepoFile("contracts/openapi/core-v1.yaml");
    const enums = [...yaml.matchAll(/pricing_type:\s*\n\s*type:\s*string\s*\n\s*enum:\s*\[([^\]]*)\]/g)].map((m) =>
      m[1]
        .split(",")
        .map((s) => s.trim())
        .sort(),
    );
    expect(enums.length).toBeGreaterThan(0);
    for (const values of enums) {
      expect(Object.keys(PRICING_NAMES).sort()).toEqual(values);
      for (const v of values) {
        expect(pricingName(v)).toBe(PRICING_NAMES[v as PricingType]);
        expect(pricingName(v)).not.toBe(v);
        expect(pricingName(v)).not.toBe("");
      }
    }
  });
});

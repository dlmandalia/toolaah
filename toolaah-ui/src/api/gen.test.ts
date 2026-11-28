import { describe, expect, it } from "vitest";
import type { Problem, TradeCreate } from "./gen";

describe("generated OpenAPI types", () => {
  it("exposes Problem and TradeCreate", () => {
    const problem: Problem = {
      type: "urn:toolaah:err:BUSY",
      title: "busy",
      status: 503,
      code: "BUSY",
      code_num: 3004,
      trace_id: "t",
    };
    const create: TradeCreate = {
      side: "buy",
      pricing_type: "SPOT_USD",
      trade_type: "spot",
      counterparty_id: 1,
      commodity_id: 1,
      qty: { value: "10000", unit_code: "g" },
    };
    expect(problem.code).toBe("BUSY");
    expect(create.side).toBe("buy");
  });
});

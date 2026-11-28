import { describe, expect, it } from "vitest";
import { formatMoney, formatQty } from "../../src/screens/bookings_list/format";

describe("bookings_list format (string maths on i64)", () => {
  it("formats paise with Indian grouping and two decimals", () => {
    expect(formatMoney("123456789")).toBe("₹12,34,567.89");
    expect(formatMoney("5")).toBe("₹0.05");
    expect(formatMoney("-100000")).toBe("-₹1,000.00");
  });

  it("keeps every digit of a large i64 without float loss", () => {
    expect(formatMoney("9223372036854775807")).toBe("₹92,23,37,20,36,85,47,758.07");
  });

  it("formats qty at 1e-4 with its unit", () => {
    expect(formatQty({ value: "1200000", unit_code: "kg" })).toBe("120.0000 kg");
    expect(formatQty({ value: "1", unit_code: "g" })).toBe("0.0001 g");
    expect(formatQty({ value: "-25000", unit_code: "g" })).toBe("-2.5000 g");
  });
});

import { afterEach, describe, expect, it, vi } from "vitest";
import {
  LibError,
  formatMoney,
  formatQty,
  formatRoundOff,
  pricingName,
  rateLabel,
  roundRupee,
  valueAtRate,
  type LibErrorCode,
} from "../../src/lib";
import { gold, silver } from "./fixtures";

const cases: [string, LibErrorCode, () => unknown][] = [
  ["decimal money", "INVALID_INTEGER", () => formatMoney("1.5")],
  ["text money", "INVALID_INTEGER", () => roundRupee("abc")],
  ["empty money", "INVALID_INTEGER", () => formatRoundOff("")],
  ["20 digits", "INVALID_INTEGER", () => formatMoney("12345678901234567890")],
  ["bad qty value", "INVALID_INTEGER", () => formatQty({ value: "1e3", unit_code: "kg" }, silver)],
  ["above i64", "OUT_OF_RANGE", () => formatMoney("9223372036854775808")],
  ["below i64", "OUT_OF_RANGE", () => formatMoney("-9223372036854775809")],
  ["round input past i64", "OUT_OF_RANGE", () => roundRupee("-9223372036854775809")],
  [
    "valueAtRate overflow",
    "OUT_OF_RANGE",
    () => valueAtRate({ value: "9223372036854775807", unit_code: "g" }, "9223372036854775807", gold),
  ],
  ["unknown pricing type", "UNKNOWN_PRICING_TYPE", () => pricingName("BARTER")],
  ["raw-code lookalike", "UNKNOWN_PRICING_TYPE", () => pricingName("toString")],
  ["unit mismatch", "UNIT_MISMATCH", () => formatQty({ value: "1", unit_code: "g" }, silver)],
  ["basis unit mismatch", "UNIT_MISMATCH", () => rateLabel({ ...gold, rate_basis: { value: "1", unit_code: "x" } })],
  ["display_dp 5", "INVALID_DESCRIPTOR", () => formatQty({ value: "1", unit_code: "kg" }, { ...silver, display_dp: 5 })],
  ["display_dp 1.5", "INVALID_DESCRIPTOR", () => rateLabel({ ...silver, display_dp: 1.5 })],
  ["display_dp -1", "INVALID_DESCRIPTOR", () => rateLabel({ ...silver, display_dp: -1 })],
  ["zero basis", "INVALID_BASIS", () => rateLabel({ ...gold, rate_basis: { value: "0", unit_code: "g" } })],
  [
    "negative basis",
    "INVALID_BASIS",
    () => valueAtRate({ value: "1", unit_code: "g" }, "1", { ...gold, rate_basis: { value: "-1", unit_code: "g" } }),
  ],
];

describe("lib_errors_typed_zero_writes", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("throws only LibError with the right code and never fetches or writes storage", () => {
    const fetchSpy = vi.spyOn(globalThis, "fetch");
    const setItemSpy = vi.spyOn(globalThis.localStorage, "setItem");
    const seen = new Set<LibErrorCode>();
    for (const [name, code, fn] of cases) {
      let thrown: unknown;
      try {
        fn();
      } catch (e) {
        thrown = e;
      }
      expect(thrown, name).toBeInstanceOf(LibError);
      expect((thrown as LibError).code, name).toBe(code);
      seen.add(code);
    }
    expect([...seen].sort()).toEqual(
      ["INVALID_BASIS", "INVALID_DESCRIPTOR", "INVALID_INTEGER", "OUT_OF_RANGE", "UNIT_MISMATCH", "UNKNOWN_PRICING_TYPE"].sort(),
    );
    expect(fetchSpy).not.toHaveBeenCalled();
    expect(setItemSpy).not.toHaveBeenCalled();
  });
});

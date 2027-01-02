import { describe, expect, it } from "vitest";
import { abs, add, cmp, dec, fixed, indian, mul, paiseDec, plain, sub, type Dec } from "../../src/screens/desk";
import { bound } from "../../src/screens/desk/format";

const d = (s: string): Dec => dec(s) as Dec;

describe("desk exact decimals (CR-221)", () => {
  it("parses decimal strings and typed input exactly; empty is zero, other text is null", () => {
    expect(dec("31.000")).toEqual({ value: 31000n, scale: 3 });
    expect(dec("-0.1")).toEqual({ value: -1n, scale: 1 });
    expect(dec(".5")).toEqual({ value: 5n, scale: 1 });
    expect(dec("")).toEqual({ value: 0n, scale: 0 });
    expect(dec("1e3")).toBeNull();
    expect(dec("abc")).toBeNull();
    expect(dec("-")).toBeNull();
  });

  it("adds, subtracts, multiplies and compares without float noise", () => {
    expect(plain(sub(d("31.2"), d("30")))).toBe("1.2");
    expect(plain(add(d("0.1"), d("0.2")))).toBe("0.3");
    expect(plain(mul(d("0.1"), d("3")))).toBe("0.3");
    expect(cmp(d("1.000"), d("1"))).toBe(0);
    expect(cmp(d("0.999"), d("1"))).toBe(-1);
    expect(plain(abs(d("-2.50")))).toBe("2.5");
  });

  it("formats as toFixed, trimmed and en-IN grouped, rounding halves away from zero", () => {
    expect(fixed(d("0.4"), 3)).toBe("0.400");
    expect(fixed(d("0.0005"), 3)).toBe("0.001");
    expect(fixed(d("-0.25"), 1)).toBe("-0.3");
    expect(plain(d("90.000"))).toBe("90");
    expect(plain(d("29.9995"), 3)).toBe("30");
    expect(indian(d("37840.0"))).toBe("37,840");
    expect(indian(d("1234567.8915"))).toBe("12,34,567.892");
    expect(plain(paiseDec("9460000"))).toBe("94600");
    expect(plain(paiseDec("-50050"))).toBe("-500.5");
  });

  it("bound trims trailing zeros on the string", () => {
    expect(bound("90.000")).toBe("90");
    expect(bound("0.600")).toBe("0.6");
    expect(bound("60")).toBe("60");
    expect(bound("12345678901234.1230")).toBe("12345678901234.123");
  });
});

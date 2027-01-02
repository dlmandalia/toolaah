/**
 * Exact decimals for the CR-221 weights and money: a BigInt scaled by 10^scale, never a float. Read decimal
 * strings and typed input keep every digit; results are rounded only when shown.
 */
import { groupIndian } from "../../lib";

/** `value / 10^scale`. */
export type Dec = { value: bigint; scale: number };

const DECIMAL = /^(-?)(\d*)(?:\.(\d*))?$/;

export const ZERO: Dec = { value: 0n, scale: 0 };

/** Parses `"12.500"`, `"-0.1"` or typed input; an empty input is zero (as `Number("")`). Null if not a decimal. */
export function dec(text: string): Dec | null {
  const s = text.trim();
  if (s === "") return ZERO;
  const m = DECIMAL.exec(s);
  if (!m || (m[2] === "" && (m[3] ?? "") === "")) return null;
  const frac = m[3] ?? "";
  const magnitude = BigInt((m[2] || "0") + frac);
  return { value: m[1] ? -magnitude : magnitude, scale: frac.length };
}

/** An i64 paise string as rupees. */
export function paiseDec(paise: string | bigint): Dec {
  return { value: BigInt(paise), scale: 2 };
}

function rescale(a: Dec, scale: number): bigint {
  return a.value * 10n ** BigInt(scale - a.scale);
}

function aligned(a: Dec, b: Dec): [bigint, bigint, number] {
  const scale = Math.max(a.scale, b.scale);
  return [rescale(a, scale), rescale(b, scale), scale];
}

export function add(a: Dec, b: Dec): Dec {
  const [x, y, scale] = aligned(a, b);
  return { value: x + y, scale };
}

export function sub(a: Dec, b: Dec): Dec {
  const [x, y, scale] = aligned(a, b);
  return { value: x - y, scale };
}

export function mul(a: Dec, b: Dec): Dec {
  return { value: a.value * b.value, scale: a.scale + b.scale };
}

/** -1, 0 or 1 as `a` is below, equal to or above `b`. */
export function cmp(a: Dec, b: Dec): number {
  const [x, y] = aligned(a, b);
  return x < y ? -1 : x > y ? 1 : 0;
}

export function abs(a: Dec): Dec {
  return a.value < 0n ? { value: -a.value, scale: a.scale } : a;
}

/** Rounds to `dp` places, halves away from zero. */
function round(a: Dec, dp: number): bigint {
  if (a.scale <= dp) return rescale(a, dp);
  const step = 10n ** BigInt(a.scale - dp);
  const q = a.value / step;
  const r = a.value % step;
  const twice = (r < 0n ? -r : r) * 2n;
  return twice >= step ? q + (a.value < 0n ? -1n : 1n) : q;
}

function digits(n: bigint, dp: number): { neg: boolean; int: string; frac: string } {
  const neg = n < 0n;
  const s = (neg ? -n : n).toString().padStart(dp + 1, "0");
  return { neg, int: s.slice(0, s.length - dp), frac: s.slice(s.length - dp) };
}

/** Exactly `dp` places, as `Number.prototype.toFixed`: `"0.25"` at 3 -> `"0.250"`. */
export function fixed(a: Dec, dp: number): string {
  const d = digits(round(a, dp), dp);
  return `${d.neg ? "-" : ""}${d.int}${dp > 0 ? `.${d.frac}` : ""}`;
}

/** At most `dp` places, trailing zeros dropped: `"2.000"` -> `"2"`, `"0.250"` -> `"0.25"`. */
export function plain(a: Dec, dp = a.scale): string {
  const d = digits(round(a, dp), dp);
  const frac = d.frac.replace(/0+$/, "");
  return `${d.neg && (d.int !== "0" || frac !== "") ? "-" : ""}${d.int}${frac ? `.${frac}` : ""}`;
}

/** Indian grouping with at most three places, as `toLocaleString("en-IN")`: `1234567.5` -> `"12,34,567.5"`. */
export function indian(a: Dec): string {
  const d = digits(round(a, 3), 3);
  const frac = d.frac.replace(/0+$/, "");
  return `${d.neg && (d.int !== "0" || frac !== "") ? "-" : ""}${groupIndian(d.int)}${frac ? `.${frac}` : ""}`;
}

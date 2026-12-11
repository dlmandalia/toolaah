import { LibError } from "./errors";
import type { ExactMoney, Money } from "./types";

const I64_MIN = -(2n ** 63n);
const I64_MAX = 2n ** 63n - 1n;
const INTEGER = /^-?[0-9]{1,19}$/;

/** U+2212, the minus sign used for negative amounts in the prototype. */
export const MINUS = "−";

/** The rupee sign. */
export const RUPEE = "₹";

/** Returns `v`, or raises `OUT_OF_RANGE` when it does not fit in i64. */
export function checkI64(v: bigint): bigint {
  if (v < I64_MIN || v > I64_MAX) {
    throw new LibError("OUT_OF_RANGE", `${v} is outside i64`);
  }
  return v;
}

/** Parses an i64 integer string; anything else raises `INVALID_INTEGER` or `OUT_OF_RANGE`. */
export function parseI64(s: string): bigint {
  if (typeof s !== "string" || !INTEGER.test(s)) {
    throw new LibError("INVALID_INTEGER", `not an integer string: ${String(s)}`);
  }
  return checkI64(BigInt(s));
}

/** Groups a string of digits the Indian way: last three, then pairs (`1,42,500`). */
export function groupIndian(digits: string): string {
  if (digits.length <= 3) {
    return digits;
  }
  const head = digits.slice(0, -3);
  const groups: string[] = [];
  for (let end = head.length; end > 0; end -= 2) {
    groups.unshift(head.slice(Math.max(0, end - 2), end));
  }
  return `${groups.join(",")},${digits.slice(-3)}`;
}

function rupeeText(abs: bigint, alwaysPaise: boolean): string {
  const paise = abs % 100n;
  const decimals = alwaysPaise || paise !== 0n ? `.${paise.toString().padStart(2, "0")}` : "";
  return `${RUPEE}${groupIndian((abs / 100n).toString())}${decimals}`;
}

/** Formats paise as `₹1,42,500` (paise shown only when non-zero), negatives as `−₹500`. */
export function formatMoney(paise: Money): string {
  const v = parseI64(paise);
  return v < 0n ? `${MINUS}${rupeeText(-v, false)}` : rupeeText(v, false);
}

/** Rounds once to whole rupees like `Money::round_rupee`: halves away from zero, `round_off = rounded - paise` (FR-45). */
export function roundRupee(paise: Money): { rounded: Money; round_off: Money } {
  const v = parseI64(paise);
  const rem = v % 100n;
  const base = v - rem;
  const rounded = checkI64(rem >= 50n ? base + 100n : rem <= -50n ? base - 100n : base);
  return { rounded: rounded.toString(), round_off: checkI64(rounded - v).toString() };
}

/** Formats a round-off with a sign and two decimals: `+₹0.50`, `−₹0.49`, `+₹0.00` (FR-45). Display only. */
export function formatRoundOff(round_off: Money): string {
  const v = parseI64(round_off);
  return v < 0n ? `${MINUS}${rupeeText(-v, true)}` : `+${rupeeText(v, true)}`;
}

/** Rounds an exact value once to whole rupees like `ExactMoney::round_rupee`, returning paise. */
export function roundExactRupee(exact: ExactMoney): Money {
  if (exact.denom <= 0n) {
    throw new LibError("INVALID_BASIS", `denominator must be > 0, got ${exact.denom}`);
  }
  const step = exact.denom * 100n;
  const q = exact.numer / step;
  const r = exact.numer % step;
  const twice = (r < 0n ? -r : r) * 2n;
  const sign = exact.numer < 0n ? -1n : exact.numer > 0n ? 1n : 0n;
  const rupees = twice >= step ? q + sign : q;
  return checkI64(rupees * 100n).toString();
}

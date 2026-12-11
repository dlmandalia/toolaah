import { LibError } from "./errors";
import { MINUS, RUPEE, checkI64, formatMoney, groupIndian, parseI64 } from "./money";
import type { CommodityDescriptor, ExactMoney, Money, Qty } from "./types";

const SCALE = 10000n;
const STORED_DP = 4;

/** Checks a descriptor and returns its rate basis in 1e-4 of `base_unit`. */
export function validateDescriptor(d: CommodityDescriptor): bigint {
  const dp = d.display_dp;
  if (dp !== null && (!Number.isInteger(dp) || dp < 0 || dp > STORED_DP)) {
    throw new LibError("INVALID_DESCRIPTOR", `display_dp must be an integer 0..${STORED_DP} or null, got ${dp}`);
  }
  if (d.rate_basis.unit_code !== d.base_unit) {
    throw new LibError("UNIT_MISMATCH", `rate basis unit ${d.rate_basis.unit_code} is not ${d.base_unit}`);
  }
  const basis = parseI64(d.rate_basis.value);
  if (basis <= 0n) {
    throw new LibError("INVALID_BASIS", `rate basis must be > 0, got ${basis}`);
  }
  return basis;
}

function checkUnit(qty: Qty, d: CommodityDescriptor): void {
  if (qty.unit_code !== d.base_unit) {
    throw new LibError("UNIT_MISMATCH", `quantity unit ${qty.unit_code} is not ${d.base_unit}`);
  }
}

/** Renders a 1e-4 scaled value with at least `minDp` places, adding non-zero digits up to 4 rather than rounding. */
function scaledText(v: bigint, minDp: number): string {
  const abs = v < 0n ? -v : v;
  const frac = (abs % SCALE).toString().padStart(STORED_DP, "0");
  let dp = STORED_DP;
  while (dp > minDp && frac[dp - 1] === "0") {
    dp -= 1;
  }
  const text = `${groupIndian((abs / SCALE).toString())}${dp > 0 ? `.${frac.slice(0, dp)}` : ""}`;
  return v < 0n ? `${MINUS}${text}` : text;
}

/** Formats a quantity in the descriptor's base unit with `display_dp` places (4 when null), e.g. `120.0000` + unit (FR-34). */
export function formatQty(qty: Qty, d: CommodityDescriptor): string {
  validateDescriptor(d);
  checkUnit(qty, d);
  return `${scaledText(parseI64(qty.value), d.display_dp ?? STORED_DP)}${d.base_unit}`;
}

/** Returns `₹/` + rate basis + base unit; a basis of exactly 1 is omitted (FR-77). */
export function rateLabel(d: CommodityDescriptor): string {
  const basis = validateDescriptor(d);
  return `${RUPEE}/${basis === SCALE ? "" : scaledText(basis, 0)}${d.base_unit}`;
}

/** Formats a rate in paise per basis, e.g. `₹1,42,500/10` + unit (FR-77). */
export function formatRate(ratePaise: Money, d: CommodityDescriptor): string {
  return `${formatMoney(ratePaise)}${rateLabel(d).slice(RUPEE.length)}`;
}

function gcd(a: bigint, b: bigint): bigint {
  let x = a < 0n ? -a : a;
  let y = b;
  while (y !== 0n) {
    [x, y] = [y, x % y];
  }
  return x;
}

/** Exact paise value of `qty` at `ratePaise` per rate basis, in lowest terms, like Rust `value_at_rate` (FR-77). */
export function valueAtRate(qty: Qty, ratePaise: Money, d: CommodityDescriptor): ExactMoney {
  const basis = validateDescriptor(d);
  checkUnit(qty, d);
  const num = parseI64(qty.value) * parseI64(ratePaise);
  checkI64(num / basis);
  const g = gcd(num, basis);
  return { numer: num / g, denom: basis / g };
}

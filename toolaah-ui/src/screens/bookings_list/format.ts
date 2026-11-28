import type { components } from "../../api/gen";

type Qty = components["schemas"]["Qty"];

// i64 strings are split as text; no value is ever turned into a JS number.
function splitScaled(value: string, scale: number): { sign: string; whole: string; frac: string } {
  const sign = value.startsWith("-") ? "-" : "";
  const digits = (sign ? value.slice(1) : value).padStart(scale + 1, "0");
  const whole = digits.slice(0, digits.length - scale).replace(/^0+(?=\d)/, "");
  return { sign, whole, frac: digits.slice(digits.length - scale) };
}

function groupIndian(whole: string): string {
  if (whole.length <= 3) return whole;
  const head = whole.slice(0, -3);
  return `${head.replace(/\B(?=(\d{2})+$)/g, ",")},${whole.slice(-3)}`;
}

/** Money is a string i64 in paise. */
export function formatMoney(paise: string): string {
  const { sign, whole, frac } = splitScaled(paise, 2);
  return `${sign}₹${groupIndian(whole)}.${frac}`;
}

/** Qty value is a string i64 at 1e-4 of `unit_code`. */
export function formatQty(qty: Qty): string {
  const { sign, whole, frac } = splitScaled(qty.value, 4);
  return `${sign}${whole}.${frac} ${qty.unit_code}`;
}

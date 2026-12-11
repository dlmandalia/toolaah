import type { Money } from "../../api/gen";

/** Indian digit grouping: last three digits, then pairs (1,00,000). */
function groupIndian(whole: string): string {
  if (whole.length <= 3) return whole;
  const head = whole.slice(0, -3);
  const tail = whole.slice(-3);
  return head.replace(/\B(?=(\d{2})+$)/g, ",") + "," + tail;
}

/** Paise string to `₹` + en-IN grouping + 2 decimals, without floats. */
export function formatPaise(paise: Money): string {
  const canonical = BigInt(paise).toString();
  const negative = canonical.startsWith("-");
  const digits = (negative ? canonical.slice(1) : canonical).padStart(3, "0");
  const whole = digits.slice(0, -2);
  const frac = digits.slice(-2);
  return (negative ? "-" : "") + "₹" + groupIndian(whole) + "." + frac;
}

/** Integer basis points to a percentage with 2 decimals (10 bp -> 0.10%). */
export function formatBp(bp: number): string {
  const digits = String(bp).padStart(3, "0");
  return digits.slice(0, -2) + "." + digits.slice(-2) + "%";
}

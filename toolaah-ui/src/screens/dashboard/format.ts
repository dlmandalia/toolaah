// Hand-rolled Indian grouping (no locale APIs) so Linux and Windows render the same.
const MINUS = "−";

function groupIndian(digits: string): string {
  if (digits.length <= 3) return digits;
  const head = digits.slice(0, -3).replace(/\B(?=(\d{2})+$)/g, ",");
  return `${head},${digits.slice(-3)}`;
}

/** `"1205000"`, `"kg"` -> `120.5000 kg`. */
export function formatQty(netQtyE4: string, unitCode: string): string {
  const n = BigInt(netQtyE4);
  const abs = n < 0n ? -n : n;
  const frac = (abs % 10000n).toString().padStart(4, "0");
  return `${n < 0n ? MINUS : ""}${groupIndian((abs / 10000n).toString())}.${frac} ${unitCode}`;
}

/** Paise `"14250000"` -> `₹1,42,500.00`. */
export function formatValue(netValue: string): string {
  const n = BigInt(netValue);
  const abs = n < 0n ? -n : n;
  const paise = (abs % 100n).toString().padStart(2, "0");
  return `${n < 0n ? MINUS : ""}₹${groupIndian((abs / 100n).toString())}.${paise}`;
}

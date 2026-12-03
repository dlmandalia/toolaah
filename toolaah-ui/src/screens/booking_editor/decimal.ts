// Exact decimal <-> contract integer strings. String and BigInt maths only:
// money is paise (scale 2), quantity is 1e-4 of the base unit (scale 4).

const DECIMAL = /^(-?)(\d*)(?:\.(\d*))?$/;
const I64_MAX = 9223372036854775807n;

export type Scaled = { ok: true; value: bigint } | { ok: false; error: "format" | "scale" | "range" };

/** Parses typed text such as "940.01" into an integer scaled by 10^scale. Never rounds. */
export function toScaled(input: string, scale: number): Scaled {
  const m = DECIMAL.exec(input.trim());
  if (!m || (m[2] === "" && (m[3] ?? "") === "")) return { ok: false, error: "format" };
  const frac = m[3] ?? "";
  if (frac.length > scale) return { ok: false, error: "scale" };
  const magnitude = BigInt((m[2] || "0") + frac.padEnd(scale, "0"));
  if (magnitude > I64_MAX) return { ok: false, error: "range" };
  return { ok: true, value: m[1] ? -magnitude : magnitude };
}

/** Shows a contract integer string scaled by 10^scale, e.g. "15016900" at 2 -> "150169". */
export function fromScaled(value: string, scale: number): string {
  const n = BigInt(value);
  const neg = n < 0n;
  const digits = (neg ? -n : n).toString().padStart(scale + 1, "0");
  const int = digits.slice(0, digits.length - scale);
  const frac = digits.slice(digits.length - scale).replace(/0+$/, "");
  return `${neg ? "-" : ""}${int}${frac ? `.${frac}` : ""}`;
}

export function sameScaled(a: string | undefined, b: bigint): boolean {
  return a !== undefined && BigInt(a) === b;
}

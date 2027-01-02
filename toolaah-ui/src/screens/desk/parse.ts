/** Helpers for the CR-221 parsers: pure, never throwing. Items are open objects in the contract. */
export type ResultShapeError = { kind: "RESULT_SHAPE"; reason: string };

export type Parsed<T> = { ok: true; value: T } | { ok: false; error: ResultShapeError };

export type Rec = Record<string, unknown>;

const DECIMAL = /^-?[0-9]{1,15}(\.[0-9]{1,4})?$/;
const PAISE = /^-?[0-9]{1,19}$/;
const DATE = /^[0-9]{4}-(0[1-9]|1[0-2])-(0[1-9]|[12][0-9]|3[01])$/;
const I64_MIN = -(2n ** 63n);
const I64_MAX = 2n ** 63n - 1n;

export function isRecord(v: unknown): v is Rec {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

export function isText(v: unknown): v is string {
  return typeof v === "string" && v !== "";
}

export function isDecimal(v: unknown): v is string {
  return typeof v === "string" && DECIMAL.test(v);
}

export function isPaise(v: unknown): v is string {
  if (typeof v !== "string" || !PAISE.test(v)) return false;
  const n = BigInt(v);
  return n >= I64_MIN && n <= I64_MAX;
}

export function isDate(v: unknown): v is string {
  return typeof v === "string" && DATE.test(v);
}

export function isInstant(v: unknown): v is string {
  return typeof v === "string" && /^[0-9]{4}-[0-9]{2}-[0-9]{2}T/.test(v) && !Number.isNaN(Date.parse(v));
}

export function isCount(v: unknown): v is number {
  return typeof v === "number" && Number.isSafeInteger(v) && v >= 0;
}

export function shape(reason: string): { ok: false; error: ResultShapeError } {
  return { ok: false, error: { kind: "RESULT_SHAPE", reason } };
}

/** The first field of `fields` in `raw` that `test` rejects, as a shape reason; null when all pass. */
export function check(raw: Rec, at: string, test: (v: unknown) => boolean, what: string, fields: readonly string[]) {
  for (const f of fields) if (!test(raw[f])) return `${at}.${f} is not ${what}`;
  return null;
}

/**
 * Reads the items of `kind` with `read`, in API order, and skips every other kind. A non-object item or a
 * bad item of `kind` gives the result-shape error.
 */
export function itemsOf<T>(items: unknown[], source: string, kind: string, read: (raw: Rec, at: string) => T | string): Parsed<T[]> {
  const out: T[] = [];
  for (const [i, raw] of items.entries()) {
    const at = `${source} items[${i}]`;
    if (!isRecord(raw)) return shape(`${at} is not an object`);
    if (raw.kind !== kind) continue;
    const v = read(raw, at);
    if (typeof v === "string") return shape(v);
    out.push(v);
  }
  return { ok: true, value: out };
}

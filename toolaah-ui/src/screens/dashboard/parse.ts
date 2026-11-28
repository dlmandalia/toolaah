/** One `GET /dashboard` row (ruling 27-11; the contract item is still an open object). */
export type DashboardRow = {
  party_id: string;
  party_name: string;
  period: string;
  commodity_code: string;
  unit_code: string;
  /** i64 as string: quantity x 10^4 in `unit_code`. */
  net_qty_e4: string;
  /** i64 as string: paise. */
  net_value: string;
};

export type DashboardPage = { items: DashboardRow[]; next_cursor: string | null };

export type ResultShapeError = { kind: "RESULT_SHAPE"; reason: string };

export type ParseResult = { ok: true; page: DashboardPage } | { ok: false; error: ResultShapeError };

const FIELDS = [
  "party_id",
  "party_name",
  "period",
  "commodity_code",
  "unit_code",
  "net_qty_e4",
  "net_value",
] as const;

const PERIOD = /^[0-9]{4}-(0[1-9]|1[0-2])$/;
const INT = /^-?[0-9]{1,19}$/;
const I64_MIN = -(2n ** 63n);
const I64_MAX = 2n ** 63n - 1n;

function isI64(s: string): boolean {
  if (!INT.test(s)) return false;
  const n = BigInt(s);
  return n >= I64_MIN && n <= I64_MAX;
}

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

function shape(reason: string): ParseResult {
  return { ok: false, error: { kind: "RESULT_SHAPE", reason } };
}

/** Pure; never throws. */
export function parseDashboardPage(body: unknown): ParseResult {
  if (!isRecord(body)) return shape("body is not an object");
  if (!Array.isArray(body.items)) return shape("items is not an array");
  const cursor = body.next_cursor;
  if (cursor !== null && typeof cursor !== "string") return shape("next_cursor is not a string or null");
  const items: DashboardRow[] = [];
  for (const [i, raw] of body.items.entries()) {
    if (!isRecord(raw)) return shape(`items[${i}] is not an object`);
    for (const f of FIELDS) {
      if (typeof raw[f] !== "string") return shape(`items[${i}].${f} is not a string`);
    }
    const row = Object.fromEntries(FIELDS.map((f) => [f, raw[f]])) as DashboardRow;
    if (!PERIOD.test(row.period)) return shape(`items[${i}].period is not YYYY-MM`);
    if (!isI64(row.net_qty_e4)) return shape(`items[${i}].net_qty_e4 is not an i64 string`);
    if (!isI64(row.net_value)) return shape(`items[${i}].net_value is not an i64 string`);
    items.push(row);
  }
  return { ok: true, page: { items, next_cursor: cursor } };
}

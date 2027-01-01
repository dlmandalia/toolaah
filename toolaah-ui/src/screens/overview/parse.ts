/**
 * Overview reads (CR-220). `GET /status` and `GET /pending` page items are open objects in the contract;
 * the Overview reads the items whose `kind` it knows and skips the rest. Field map: toolaah-ui/README.md.
 */

/** One `GET /status` item of kind `position`: nominal quantities as decimal strings in `unit_code`. */
export type Position = {
  commodity_code: "gold" | "silver";
  unit_code: string;
  remaining_nominal: string;
  sales_nominal: string;
  purchases_nominal: string;
};

/** The `GET /status` item of kind `desk`: the business day's counts and manual receipts (paise, i64 string). */
export type Desk = {
  awaiting_receipt_count: number;
  sales_count: number;
  purchases_count: number;
  manual_receipts_paise: string;
};

/** One `GET /pending` item the Overview lists under "Needs your attention", in API order. */
export type Attention =
  | { kind: "rate_pending"; booking_count: number }
  | { kind: "delivery_ready"; delivery_ref: string; party_name: string; detail: string }
  | { kind: "stock_import"; import_count: number; detail: string };

export type Overview = { gold: Position; silver: Position; desk: Desk; attention: Attention[] };

export type Page = { items: unknown[]; next_cursor: string | null };

export type ResultShapeError = { kind: "RESULT_SHAPE"; reason: string };

export type PageResult = { ok: true; page: Page } | { ok: false; error: ResultShapeError };
export type ParseResult = { ok: true; overview: Overview } | { ok: false; error: ResultShapeError };

const DECIMAL = /^-?[0-9]{1,15}(\.[0-9]{1,4})?$/;
const PAISE = /^[0-9]{1,19}$/;
const I64_MAX = 2n ** 63n - 1n;

type Rec = Record<string, unknown>;

function isRecord(v: unknown): v is Rec {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

function isCount(v: unknown): v is number {
  return typeof v === "number" && Number.isSafeInteger(v) && v >= 0;
}

function isText(v: unknown): v is string {
  return typeof v === "string" && v !== "";
}

function shape(reason: string): { ok: false; error: ResultShapeError } {
  return { ok: false, error: { kind: "RESULT_SHAPE", reason } };
}

/** A `{ items, next_cursor }` page. Pure; never throws. */
export function parsePage(body: unknown): PageResult {
  if (!isRecord(body)) return shape("body is not an object");
  if (!Array.isArray(body.items)) return shape("items is not an array");
  const cursor = body.next_cursor;
  if (cursor !== null && typeof cursor !== "string") return shape("next_cursor is not a string or null");
  return { ok: true, page: { items: body.items, next_cursor: cursor } };
}

function position(raw: Rec, at: string): Position | string {
  if (raw.commodity_code !== "gold" && raw.commodity_code !== "silver") return `${at}.commodity_code is not gold or silver`;
  if (!isText(raw.unit_code)) return `${at}.unit_code is not a string`;
  for (const f of ["remaining_nominal", "sales_nominal", "purchases_nominal"] as const) {
    const v = raw[f];
    if (typeof v !== "string" || !DECIMAL.test(v)) return `${at}.${f} is not a decimal string`;
  }
  return {
    commodity_code: raw.commodity_code,
    unit_code: raw.unit_code,
    remaining_nominal: raw.remaining_nominal as string,
    sales_nominal: raw.sales_nominal as string,
    purchases_nominal: raw.purchases_nominal as string,
  };
}

function desk(raw: Rec, at: string): Desk | string {
  for (const f of ["awaiting_receipt_count", "sales_count", "purchases_count"] as const) {
    if (!isCount(raw[f])) return `${at}.${f} is not a count`;
  }
  const paise = raw.manual_receipts_paise;
  if (typeof paise !== "string" || !PAISE.test(paise) || BigInt(paise) > I64_MAX) {
    return `${at}.manual_receipts_paise is not a non-negative i64 string`;
  }
  return {
    awaiting_receipt_count: raw.awaiting_receipt_count as number,
    sales_count: raw.sales_count as number,
    purchases_count: raw.purchases_count as number,
    manual_receipts_paise: paise,
  };
}

function attention(raw: Rec, at: string): Attention | string | null {
  switch (raw.kind) {
    case "rate_pending":
      if (!isCount(raw.booking_count)) return `${at}.booking_count is not a count`;
      return { kind: "rate_pending", booking_count: raw.booking_count };
    case "delivery_ready":
      for (const f of ["delivery_ref", "party_name", "detail"] as const) {
        if (!isText(raw[f])) return `${at}.${f} is not a string`;
      }
      return {
        kind: "delivery_ready",
        delivery_ref: raw.delivery_ref as string,
        party_name: raw.party_name as string,
        detail: raw.detail as string,
      };
    case "stock_import":
      if (!isCount(raw.import_count)) return `${at}.import_count is not a count`;
      if (!isText(raw.detail)) return `${at}.detail is not a string`;
      return { kind: "stock_import", import_count: raw.import_count, detail: raw.detail };
    default:
      return null;
  }
}

/** The Overview from every `GET /status` and `GET /pending` item. Pure; never throws. */
export function parseOverview(statusItems: unknown[], pendingItems: unknown[]): ParseResult {
  const positions: Partial<Record<Position["commodity_code"], Position>> = {};
  let deskItem: Desk | undefined;
  for (const [i, raw] of statusItems.entries()) {
    const at = `status items[${i}]`;
    if (!isRecord(raw)) return shape(`${at} is not an object`);
    if (raw.kind === "position") {
      const p = position(raw, at);
      if (typeof p === "string") return shape(p);
      if (positions[p.commodity_code]) return shape(`${at} repeats the ${p.commodity_code} position`);
      positions[p.commodity_code] = p;
    } else if (raw.kind === "desk") {
      const d = desk(raw, at);
      if (typeof d === "string") return shape(d);
      if (deskItem) return shape(`${at} repeats the desk`);
      deskItem = d;
    }
  }
  if (!positions.gold) return shape("status has no gold position");
  if (!positions.silver) return shape("status has no silver position");
  if (!deskItem) return shape("status has no desk");

  const rows: Attention[] = [];
  for (const [i, raw] of pendingItems.entries()) {
    const at = `pending items[${i}]`;
    if (!isRecord(raw)) return shape(`${at} is not an object`);
    const a = attention(raw, at);
    if (typeof a === "string") return shape(a);
    if (a) rows.push(a);
  }
  return { ok: true, overview: { gold: positions.gold, silver: positions.silver, desk: deskItem, attention: rows } };
}

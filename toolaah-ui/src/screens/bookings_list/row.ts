import type { components } from "../../api/gen";
import { parseI64 } from "../../lib";

type Trade = components["schemas"]["Trade"];

export type BookingSource = "pending" | "status";

/** One `items[]` entry of getPending / getStatus. Field names follow `Trade`; see evidence/U1.91/row-shape.md. */
export interface BookingRow {
  id: number;
  ref?: string;
  side?: Trade["side"];
  pricing_type?: Trade["pricing_type"];
  counterparty_id?: number;
  commodity_id?: number;
  qty?: Trade["qty"];
  premium_paise?: string;
  mcx_paise?: string;
  gst_incl_price_paise?: string;
  spot_usd_oz_e4?: string;
  state?: string;
  allotment?: string;
  do_number?: string;
  net_paise?: string;
}

export type BookingState = {
  label: string;
  incomplete: boolean;
  reasons: string[];
  awaitingPremium: boolean;
};

export type ParseResult = { ok: true; row: BookingRow } | { ok: false; message: string };

const SIDES: readonly string[] = ["buy", "sell"] satisfies Trade["side"][];
const PRICING_TYPES: readonly string[] = [
  "FIXED_MCX",
  "UNFIXED_MCX_LATER",
  "OUTRIGHT",
  "SPOT_USD",
] satisfies Trade["pricing_type"][];

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isI64(value: unknown): value is string {
  if (typeof value !== "string") return false;
  try {
    parseI64(value);
    return true;
  } catch {
    return false;
  }
}

function isId(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value);
}

export function parseRow(item: unknown): ParseResult {
  if (!isRecord(item)) return { ok: false, message: "item is not an object" };
  const id = item.id ?? item.trade_id;
  if (!isId(id)) return { ok: false, message: "item has no integer id or trade_id" };
  const row: BookingRow = { id };
  const bad = (key: string): ParseResult => ({ ok: false, message: `trade ${id}: bad ${key}` });

  for (const key of ["ref", "state", "allotment", "do_number"] as const) {
    const v = item[key];
    if (v === undefined || v === null) continue;
    if (typeof v !== "string") return bad(key);
    row[key] = v;
  }
  for (const key of ["counterparty_id", "commodity_id"] as const) {
    const v = item[key];
    if (v === undefined || v === null) continue;
    if (!isId(v)) return bad(key);
    row[key] = v;
  }
  for (const key of ["premium_paise", "mcx_paise", "gst_incl_price_paise", "spot_usd_oz_e4", "net_paise"] as const) {
    const v = item[key];
    if (v === undefined || v === null) continue;
    if (!isI64(v)) return bad(key);
    row[key] = v;
  }
  if (item.side !== undefined && item.side !== null) {
    if (typeof item.side !== "string" || !SIDES.includes(item.side)) return bad("side");
    row.side = item.side as Trade["side"];
  }
  if (item.pricing_type !== undefined && item.pricing_type !== null) {
    if (typeof item.pricing_type !== "string" || !PRICING_TYPES.includes(item.pricing_type)) return bad("pricing_type");
    row.pricing_type = item.pricing_type as Trade["pricing_type"];
  }
  if (item.qty !== undefined && item.qty !== null) {
    const q = item.qty;
    if (!isRecord(q) || !isI64(q.value) || typeof q.unit_code !== "string") {
      return bad("qty");
    }
    row.qty = { value: q.value, unit_code: q.unit_code };
  }
  return { ok: true, row };
}

/** Requirement 5: server state, then awaiting premium, then missing counterparty / price. Pending rows are always INCOMPLETE. */
export function deriveState(row: BookingRow, source: BookingSource): BookingState {
  if (row.state !== undefined) {
    const label = source === "pending" ? "INCOMPLETE" : row.state;
    return { label, incomplete: label === "INCOMPLETE", reasons: [], awaitingPremium: false };
  }
  if (row.mcx_paise !== undefined && row.premium_paise === undefined) {
    return { label: "INCOMPLETE", incomplete: true, reasons: ["Awaiting premium"], awaitingPremium: true };
  }
  const reasons: string[] = [];
  if (row.counterparty_id === undefined) reasons.push("Counterparty missing");
  const hasPrice =
    row.mcx_paise !== undefined ||
    row.premium_paise !== undefined ||
    row.gst_incl_price_paise !== undefined ||
    row.spot_usd_oz_e4 !== undefined;
  if (!hasPrice) reasons.push("Price missing");
  const incomplete = reasons.length > 0 || source === "pending";
  return { label: incomplete ? "INCOMPLETE" : "Complete", incomplete, reasons, awaitingPremium: false };
}

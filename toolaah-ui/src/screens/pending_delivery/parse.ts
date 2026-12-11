import { parseI64, type Qty } from "../../lib";
import type { CommodityPending, DateRow, GrandLine, PartyPending, PendingDeliverySnapshot } from "./port";

export type SnapshotParse = { ok: true; value: PendingDeliverySnapshot } | { ok: false };

const ISO_DATE = /^[0-9]{4}-[0-9]{2}-[0-9]{2}$/;

class Shape extends Error {}

function record(v: unknown): Record<string, unknown> {
  if (typeof v !== "object" || v === null || Array.isArray(v)) throw new Shape();
  return v as Record<string, unknown>;
}

function list(v: unknown): unknown[] {
  if (!Array.isArray(v)) throw new Shape();
  return v;
}

function id(v: unknown): number {
  if (typeof v !== "number" || !Number.isSafeInteger(v)) throw new Shape();
  return v;
}

function text(v: unknown): string {
  if (typeof v !== "string" || v.trim() === "") throw new Shape();
  return v;
}

function qty(v: unknown): Qty {
  const r = record(v);
  const value = text(r.value);
  try {
    parseI64(value);
  } catch {
    throw new Shape();
  }
  return { value, unit_code: text(r.unit_code) };
}

function dateRow(v: unknown): DateRow {
  const r = record(v);
  const date = r.promised_date;
  if (date !== null && (typeof date !== "string" || !ISO_DATE.test(date))) throw new Shape();
  return { promised_date: date, pending: qty(r.pending), incomplete_qty: qty(r.incomplete_qty) };
}

function grandLine(v: unknown): GrandLine {
  const r = record(v);
  const line: GrandLine = {
    commodity_id: id(r.commodity_id),
    commodity_name: text(r.commodity_name),
    unit_code: text(r.unit_code),
    booked: qty(r.booked),
    delivered: qty(r.delivered),
    pending: qty(r.pending),
  };
  if ("netted" in r) {
    line.netted = qty(r.netted);
    checkNetted(line, line.netted);
  }
  return line;
}

// api.md §7 v061: netted is never negative, and a netted line must hold booked − delivered − netted
// = pending within itself. A missing or 0 netted runs no check, so v053 lines parse as before.
function checkNetted(line: GrandLine, netted: Qty) {
  const n = parseI64(netted.value);
  if (n < 0n) throw new Shape();
  if (n > 0n) {
    const left = parseI64(line.booked.value) - parseI64(line.delivered.value) - n;
    if (left !== parseI64(line.pending.value)) throw new Shape();
  }
}

function commodity(v: unknown): CommodityPending {
  return { ...grandLine(v), rows: list(record(v).rows).map(dateRow) };
}

function party(v: unknown): PartyPending {
  const r = record(v);
  return {
    party_id: id(r.party_id),
    party_name: text(r.party_name),
    buy: list(r.buy).map(commodity),
    sell: list(r.sell).map(commodity),
  };
}

/** Pure; never throws. Any field out of shape fails the whole body, so no partial report is shown. */
export function parseSnapshot(body: unknown): SnapshotParse {
  try {
    const r = record(body);
    const grand = record(r.grand_totals);
    return {
      ok: true,
      value: {
        parties: list(r.parties).map(party),
        grand_totals: { buy: list(grand.buy).map(grandLine), sell: list(grand.sell).map(grandLine) },
      },
    };
  } catch (e) {
    if (e instanceof Shape) return { ok: false };
    throw e;
  }
}

import type { Qty } from "../../api/gen";

/**
 * One allotment change in the preview. Provisional: the contract leaves the
 * 200 body open and toolaah-ports has no impact DTO, so these names live here only.
 */
export type ImpactChange = {
  bar_id?: number | string;
  bar_serial?: string;
  from_trade_id?: number | string;
  to_trade_id?: number | string;
  qty?: Qty;
  effect?: string;
};

export type ImpactShapeError = { kind: "IMPACT_SHAPE"; reason: string };

export type ParseImpactResult =
  | { ok: true; changes: ImpactChange[] }
  | { ok: false; error: ImpactShapeError };

type Obj = Record<string, unknown>;

const isObj = (v: unknown): v is Obj => typeof v === "object" && v !== null && !Array.isArray(v);

const isId = (v: unknown): v is number | string =>
  (typeof v === "number" && Number.isSafeInteger(v)) || (typeof v === "string" && /^\d+$/.test(v));

const isQty = (v: unknown): v is Qty =>
  isObj(v) && typeof v.value === "string" && typeof v.unit_code === "string";

function parseRow(v: unknown): ImpactChange | null {
  if (!isObj(v)) return null;
  const row: ImpactChange = {};
  if (v.bar_id !== undefined) {
    if (!isId(v.bar_id)) return null;
    row.bar_id = v.bar_id;
  }
  if (v.bar_serial !== undefined) {
    if (typeof v.bar_serial !== "string") return null;
    row.bar_serial = v.bar_serial;
  }
  if (row.bar_id === undefined && row.bar_serial === undefined) return null;
  for (const key of ["from_trade_id", "to_trade_id"] as const) {
    if (v[key] !== undefined) {
      const id = v[key];
      if (!isId(id)) return null;
      row[key] = id;
    }
  }
  if (v.qty !== undefined) {
    if (!isQty(v.qty)) return null;
    row.qty = { value: v.qty.value, unit_code: v.qty.unit_code };
  }
  if (v.effect !== undefined) {
    if (typeof v.effect !== "string") return null;
    row.effect = v.effect;
  }
  return row;
}

const shape = (reason: string): ParseImpactResult => ({
  ok: false,
  error: { kind: "IMPACT_SHAPE", reason },
});

/** Pure and total: every input maps to a result, nothing throws. */
export function parseImpact(body: unknown, expectedTradeId: number | string): ParseImpactResult {
  if (!isObj(body)) return shape("body is not an object");
  if (!isId(body.trade_id) || String(body.trade_id) !== String(expectedTradeId)) {
    return shape("trade_id does not match");
  }
  if (!Array.isArray(body.changes)) return shape("changes is not an array");
  const changes: ImpactChange[] = [];
  for (const raw of body.changes) {
    const row = parseRow(raw);
    if (row === null) return shape("invalid change row");
    changes.push(row);
  }
  return { ok: true, changes };
}

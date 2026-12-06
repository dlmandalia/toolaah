/** Pure helpers for the Receipts screen: buy trade no., bar no. and brand as text, exact `Qty.value` strings for weight and declared weight, and the received-bars parser. */
import type { operations, Qty } from "../../api/gen";
import type { ReceiptsError } from "./errors";

/** Trims outer whitespace only, so leading zeros and inner text stay as typed. */
export function normaliseBarNo(s: string): string {
  return s.trim();
}

/** Trims outer whitespace; a whole number of 1 up to `Number.MAX_SAFE_INTEGER` in ASCII digits, else null. */
export function toTradeId(s: string): number | null {
  const t = s.trim();
  if (!/^[0-9]+$/.test(t)) return null;
  const n = Number(t);
  return n >= 1 && n <= Number.MAX_SAFE_INTEGER ? n : null;
}

/** Turns a decimal of up to 4 places into the exact `Qty.value` (x10^4) by string arithmetic. Null when not above 0 or not representable. */
export function toQtyValue(s: string): string | null {
  const m = /^([0-9]+)(?:\.([0-9]{1,4}))?$/.exec(s);
  if (m === null) return null;
  const digits = (m[1] + (m[2] ?? "").padEnd(4, "0")).replace(/^0+/, "");
  if (digits === "" || digits.length > 19) return null;
  return digits;
}

/** Shows a `Qty.value` (1e-4 of the unit) as a decimal by string formatting. */
export function formatQty(q: Qty): string {
  const neg = q.value.startsWith("-");
  const digits = (neg ? q.value.slice(1) : q.value).padStart(5, "0");
  const whole = digits.slice(0, -4).replace(/^0+(?=[0-9])/, "");
  const frac = digits.slice(-4).replace(/0+$/, "");
  return `${neg ? "-" : ""}${whole}${frac === "" ? "" : `.${frac}`} ${q.unit_code}`;
}

export interface EntryRow {
  barNo: string;
  weight: string;
  brand: string;
  declaredWeight: string;
}

export interface RowErrors {
  barNo?: string;
  weight?: string;
  brand?: string;
  declaredWeight?: string;
}

export function rowErrors(row: EntryRow): RowErrors {
  return {
    ...(normaliseBarNo(row.barNo) === "" ? { barNo: "Bar no. required" } : {}),
    ...(toQtyValue(row.weight) === null ? { weight: "Enter a weight above 0, up to 4 decimals" } : {}),
    ...(row.brand.trim() === "" ? { brand: "Brand required" } : {}),
    ...(toQtyValue(row.declaredWeight) === null
      ? { declaredWeight: "Enter a declared weight above 0, up to 4 decimals" }
      : {}),
  };
}

type ReceiptBody = operations["createReceipt"]["requestBody"]["content"]["application/json"];
type ValidationError = Extract<ReceiptsError, { kind: "VALIDATION" }>;

export type BuildBarsResult =
  | { ok: true; trade_id: ReceiptBody["trade_id"]; bars: ReceiptBody["bars"] }
  | { ok: false; error: ValidationError };

/** Builds the `createReceipt` trade and bars in screen order, or a VALIDATION error naming the bad rows (0-based) and fields. The brand is sent as typed. */
export function buildBars(rows: EntryRow[], unitCode: string, tradeId: string): BuildBarsResult {
  const bad: number[] = [];
  const fields: ValidationError["fields"] = [];
  const bars: ReceiptBody["bars"] = [];
  const trade = toTradeId(tradeId);
  if (trade === null) fields.push({ row: null, field: "trade_id" });
  rows.forEach((row, i) => {
    const barNo = normaliseBarNo(row.barNo);
    const value = toQtyValue(row.weight);
    const declared = toQtyValue(row.declaredWeight);
    const before = fields.length;
    if (barNo === "") fields.push({ row: i, field: "bar_no" });
    if (value === null) fields.push({ row: i, field: "weight" });
    if (row.brand.trim() === "") fields.push({ row: i, field: "brand" });
    if (declared === null) fields.push({ row: i, field: "declared_weight" });
    if (fields.length > before) bad.push(i);
    else if (value !== null && declared !== null) {
      bars.push({
        bar_no: barNo,
        weight: { value, unit_code: unitCode },
        brand: row.brand,
        declared_weight: { value: declared, unit_code: unitCode },
      });
    }
  });
  return trade === null || bad.length > 0
    ? { ok: false, error: { kind: "VALIDATION", rows: bad, fields } }
    : { ok: true, trade_id: trade, bars };
}

export type DupState =
  | { state: "none" }
  | { state: "flagged" | "marked_same" | "marked_distinct"; match_bar_no: string };

export interface ReceivedBar {
  bar_no: string;
  weight: Qty;
  supplier: string;
  brand: string;
  dup: DupState;
}

export type ParseReceivedResult =
  | { ok: true; bars: ReceivedBar[] }
  | { ok: false; error: Extract<ReceiptsError, { kind: "RECEIVED_SHAPE" }> };

const QTY_VALUE = /^-?[0-9]{1,19}$/;
const DECIDED = ["flagged", "marked_same", "marked_distinct"];

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

function parseDup(v: unknown): DupState | null {
  if (!isRecord(v)) return null;
  if (v.state === "none") return { state: "none" };
  if (typeof v.state === "string" && DECIDED.includes(v.state) && typeof v.match_bar_no === "string") {
    return { state: v.state as "flagged" | "marked_same" | "marked_distinct", match_bar_no: v.match_bar_no };
  }
  return null;
}

function parseBar(v: unknown): ReceivedBar | null {
  if (!isRecord(v)) return null;
  const { bar_no, weight, supplier, brand } = v;
  if (typeof bar_no !== "string" || typeof supplier !== "string" || typeof brand !== "string") return null;
  if (!isRecord(weight) || typeof weight.value !== "string" || !QTY_VALUE.test(weight.value)) return null;
  if (typeof weight.unit_code !== "string") return null;
  const dup = parseDup(v.dup);
  if (dup === null) return null;
  return { bar_no, weight: { value: weight.value, unit_code: weight.unit_code }, supplier, brand, dup };
}

/** Checks the passed-in received bars. `undefined` is an empty list; anything malformed is a RECEIVED_SHAPE error. Never throws. */
export function parseReceivedBars(input: unknown): ParseReceivedResult {
  if (input === undefined) return { ok: true, bars: [] };
  if (!Array.isArray(input)) return { ok: false, error: { kind: "RECEIVED_SHAPE", reason: "not a list" } };
  const bars: ReceivedBar[] = [];
  for (let i = 0; i < input.length; i++) {
    const b = parseBar(input[i]);
    if (b === null) return { ok: false, error: { kind: "RECEIVED_SHAPE", reason: `bar ${i + 1} is malformed` } };
    bars.push(b);
  }
  return { ok: true, bars };
}

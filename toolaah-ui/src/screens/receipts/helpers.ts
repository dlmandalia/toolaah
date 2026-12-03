/** Pure helpers for the Receipts screen: bar no. as text, exact `Qty.value` strings, and the received-bars parser. */
import type { Qty } from "../../api/gen";
import type { ReceiptsError } from "./errors";

/** Trims outer whitespace only, so leading zeros and inner text stay as typed. */
export function normaliseBarNo(s: string): string {
  return s.trim();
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
}

export interface RowErrors {
  barNo?: string;
  weight?: string;
}

export function rowErrors(row: EntryRow): RowErrors {
  return {
    ...(normaliseBarNo(row.barNo) === "" ? { barNo: "Bar no. required" } : {}),
    ...(toQtyValue(row.weight) === null ? { weight: "Enter a weight above 0, up to 4 decimals" } : {}),
  };
}

export type BuildBarsResult =
  | { ok: true; bars: { bar_no: string; weight: Qty }[] }
  | { ok: false; error: Extract<ReceiptsError, { kind: "VALIDATION" }> };

/** Builds the `createReceipt` bars in screen order, or a VALIDATION error naming the bad rows (0-based). */
export function buildBars(rows: EntryRow[], unitCode: string): BuildBarsResult {
  const bad: number[] = [];
  const bars: { bar_no: string; weight: Qty }[] = [];
  rows.forEach((row, i) => {
    const value = toQtyValue(row.weight);
    const barNo = normaliseBarNo(row.barNo);
    if (value === null || barNo === "") bad.push(i);
    else bars.push({ bar_no: barNo, weight: { value, unit_code: unitCode } });
  });
  return bad.length > 0 ? { ok: false, error: { kind: "VALIDATION", rows: bad } } : { ok: true, bars };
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

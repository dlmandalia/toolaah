import type { Trade, TradeCreate, TradePatch, operations } from "../../api/gen";

/** The four SPOT_USD contract keys (TradeCreate / TradePatch / Trade). */
export type SpotField =
  | "spot_usd_oz_e4"
  | "spot_prem_usd_oz_e4"
  | "fx_usd_inr_e4"
  | "duty_inr_per_unit_paise";

export const SPOT_FIELDS: readonly SpotField[] = [
  "spot_usd_oz_e4",
  "spot_prem_usd_oz_e4",
  "fx_usd_inr_e4",
  "duty_inr_per_unit_paise",
];

/** What the user typed, keyed by contract field. */
export type SpotInputs = Record<SpotField, string>;

/** Contract-typed fragment merged into the request body. */
export type SpotFragment = Pick<TradeCreate, SpotField>;

export type SpotErrorKind =
  | "empty"
  | "not_decimal"
  | "too_many_decimals"
  | "negative"
  | "zero"
  | "out_of_range";

export type SpotError = { field: SpotField; kind: SpotErrorKind };

export type SpotResult =
  | { ok: true; value: Required<SpotFragment> }
  | { ok: false; errors: SpotError[] };

type Rule = { scale: number; allowNegative: boolean; allowZero: boolean };

/** Scale is the power of ten (e4 = 4, paise = 2). */
const RULES: Record<SpotField, Rule> = {
  spot_usd_oz_e4: { scale: 4, allowNegative: false, allowZero: false },
  spot_prem_usd_oz_e4: { scale: 4, allowNegative: true, allowZero: true },
  fx_usd_inr_e4: { scale: 4, allowNegative: false, allowZero: false },
  duty_inr_per_unit_paise: { scale: 2, allowNegative: false, allowZero: true },
};

export function scaleOf(field: SpotField): number {
  return RULES[field].scale;
}

const PLAIN_DECIMAL = /^(-?)([0-9]+)(?:\.([0-9]+))?$/;
const I64_MAX = 9223372036854775807n;
const I64_MIN = -9223372036854775808n;

function convert(field: SpotField, raw: string): { value: string } | { kind: SpotErrorKind } {
  const { scale, allowNegative, allowZero } = RULES[field];
  const text = raw.trim();
  if (text === "") return { kind: "empty" };
  const match = PLAIN_DECIMAL.exec(text);
  if (!match) return { kind: "not_decimal" };
  const [, sign, whole, frac = ""] = match;
  if (frac.length > scale) return { kind: "too_many_decimals" };
  const scaled = BigInt(sign + whole + frac.padEnd(scale, "0"));
  if (scaled > I64_MAX || scaled < I64_MIN) return { kind: "out_of_range" };
  if (scaled < 0n && !allowNegative) return { kind: "negative" };
  if (scaled === 0n && !allowZero) return { kind: "zero" };
  return { value: scaled.toString() };
}

/** Typed decimals to contract integer strings. String/BigInt only; never throws. */
export function toSpotFragment(inputs: SpotInputs): SpotResult {
  const value: Partial<Record<SpotField, string>> = {};
  const errors: SpotError[] = [];
  for (const field of SPOT_FIELDS) {
    const out = convert(field, inputs[field]);
    if ("kind" in out) errors.push({ field, kind: out.kind });
    else value[field] = out.value;
  }
  if (errors.length > 0) return { ok: false, errors };
  return { ok: true, value: value as Required<SpotFragment> };
}

/** Exact inverse of conversion: contract integer string to the shortest decimal. */
function unscale(stored: string, scale: number): string {
  const negative = stored.startsWith("-");
  const digits = (negative ? stored.slice(1) : stored).padStart(scale + 1, "0");
  const whole = digits.slice(0, digits.length - scale);
  const frac = digits.slice(digits.length - scale).replace(/0+$/, "");
  return (negative ? "-" : "") + whole + (frac ? "." + frac : "");
}

/** Display strings for a saved trade; a missing field shows as "". */
export function spotDisplay(trade: Trade): SpotInputs {
  const shown = {} as SpotInputs;
  for (const field of SPOT_FIELDS) {
    const stored = trade[field];
    shown[field] = stored === undefined ? "" : unscale(stored, scaleOf(field));
  }
  return shown;
}

export type CreateTradeBody = operations["createTrade"]["requestBody"]["content"]["application/json"];
export type PatchTradeBody = operations["patchTrade"]["requestBody"]["content"]["application/json"];

/** Shape of the generated createTrade call: the body in, whatever the caller returns out. */
export type CreateTradeSend<R> = (body: CreateTradeBody) => R;
export type PatchTradeSend<R> = (body: PatchTradeBody) => R;

export type SaveResult<R> = { ok: true; sent: R } | { ok: false; errors: SpotError[] };

/**
 * Port surface: validate, then send once. Any validation error sends nothing.
 * Spot keys are only added when the base pricing type is SPOT_USD.
 */
export function saveSpot<B extends TradeCreate | TradePatch, R>(
  base: B,
  inputs: SpotInputs,
  send: (body: B) => R,
): SaveResult<R> {
  if (base.pricing_type !== "SPOT_USD") return { ok: true, sent: send(base) };
  const result = toSpotFragment(inputs);
  if (!result.ok) return result;
  return { ok: true, sent: send({ ...base, ...result.value }) };
}

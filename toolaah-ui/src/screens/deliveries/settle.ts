/**
 * The Settle weight (SCR-14) projection: the prototype's setMode()/calc(), generalised from its fixed
 * figures to a delivery's read ones. Pure; weights and rupees are exact decimals (`desk/decimal.ts`).
 */
import { add, cmp, dec, fixed, indian, mul, plain, sub, ZERO, type Dec } from "../desk/decimal";

export type SettleMode = "part" | "all" | "carry";

/** The weight figures a settlement projects from: the difference to settle and the opening balance. */
export type SettleBasis = {
  /** Actual minus nominal weight, in the weight unit. */
  difference: Dec;
  /** The weight account balance before this delivery. */
  opening: Dec;
  /** `customer` or `supplier`, as the projection sentence names the debtor. */
  debtor: string;
  unit: string;
};

/** The priced quantity default of part pricing, as the prototype's setMode(). */
export const PART_DEFAULT = "0.4";

/** What setMode() puts in `#priced` for `mode`, and whether it stays editable. */
export function modeDefault(mode: SettleMode, basis: SettleBasis): { priced: string; editable: boolean } {
  const priced = mode === "all" ? plain(basis.difference) : mode === "carry" ? "0" : PART_DEFAULT;
  return { priced, editable: mode === "part" };
}

/** Whether a priced quantity and rate can be projected: 0..difference, and a positive rate when pricing. */
export function validSettlement(q: Dec, r: Dec, basis: SettleBasis): boolean {
  return !(cmp(q, ZERO) < 0 || cmp(q, basis.difference) > 0 || (cmp(q, ZERO) > 0 && cmp(r, ZERO) <= 0));
}

/** The `#projection` text for the raw `#priced` and `#rate` values, as the prototype's calc(). */
export function settleProjection(priced: string, rate: string, basis: SettleBasis): string {
  const q = dec(priced);
  const r = dec(rate);
  const u = basis.unit;
  if (q === null || r === null || !validSettlement(q, r, basis)) {
    return `Enter priced weight between 0 and ${plain(basis.difference)}${u} and a positive rate when pricing.`;
  }
  const carry = sub(basis.difference, q);
  const closing = sub(add(basis.opening, basis.difference), q);
  return `Price ${fixed(q, 3)}${u} = ₹${indian(mul(q, r))}. Carry ${fixed(carry, 3)}${u}. Projected closing: ${basis.debtor} owes us ${fixed(closing, 3)}${u}.`;
}

/**
 * The Settle weight (SCR-14) projection: the prototype's setMode()/calc(), generalised from its fixed
 * figures to a delivery's read ones. Pure.
 */

export type SettleMode = "part" | "all" | "carry";

/** The weight figures a settlement projects from: the difference to settle and the opening balance. */
export type SettleBasis = {
  /** Actual minus nominal weight, in the weight unit. */
  difference: number;
  /** The weight account balance before this delivery. */
  opening: number;
  /** `customer` or `supplier`, as the projection sentence names the debtor. */
  debtor: string;
  unit: string;
};

/** The priced quantity default of part pricing, as the prototype's setMode(). */
export const PART_DEFAULT = 0.4;

/** What setMode() puts in `#priced` for `mode`, and whether it stays editable. */
export function modeDefault(mode: SettleMode, basis: SettleBasis): { priced: string; editable: boolean } {
  const priced = mode === "all" ? basis.difference : mode === "carry" ? 0 : PART_DEFAULT;
  return { priced: String(priced), editable: mode === "part" };
}

/** Whether a priced quantity and rate can be projected: 0..difference, and a positive rate when pricing. */
export function validSettlement(q: number, r: number, basis: SettleBasis): boolean {
  return !(q < 0 || q > basis.difference || (q > 0 && r <= 0));
}

/** The `#projection` text for the raw `#priced` and `#rate` values, as the prototype's calc(). */
export function settleProjection(priced: string, rate: string, basis: SettleBasis): string {
  const q = Number(priced);
  const r = Number(rate);
  const u = basis.unit;
  if (!validSettlement(q, r, basis)) {
    return `Enter priced weight between 0 and ${basis.difference}${u} and a positive rate when pricing.`;
  }
  return `Price ${q.toFixed(3)}${u} = ₹${(q * r).toLocaleString("en-IN")}. Carry ${(basis.difference - q).toFixed(3)}${u}. Projected closing: ${basis.debtor} owes us ${(basis.opening + basis.difference - q).toFixed(3)}${u}.`;
}

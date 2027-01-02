/**
 * The Supplier receipt (SCR-13) preview: the prototype's supplierMode()/supplierPreview(), generalised from
 * its fixed figures to a receipt's read ones. Pure; weights and rupees are exact decimals (`desk/decimal.ts`).
 */
import { cmp, dec, fixed, indian, mul, plain, sub, ZERO, type Dec } from "../desk/decimal";
import { PART_DEFAULT, type SettleMode } from "../deliveries/settle";
import type { SupplierReceipt } from "./parse";

/** The weight a receipt leaves to settle, nominal minus actual, and who owes it. */
export type SupplierBasis = { difference: Dec; debtor: string; unit: string };

export function supplierBasis(r: SupplierReceipt): SupplierBasis {
  return {
    difference: sub(dec(r.nominal_weight) ?? ZERO, dec(r.actual_weight) ?? ZERO),
    debtor: r.account_side === "SUPPLIER" ? "supplier" : "customer",
    unit: r.unit_code,
  };
}

/** What supplierMode() puts in `#supplierQty` for `mode`, and whether it stays editable. */
export function supplierModeDefault(mode: SettleMode, basis: SupplierBasis): { priced: string; editable: boolean } {
  const priced = mode === "all" ? plain(basis.difference) : mode === "carry" ? "0" : PART_DEFAULT;
  return { priced, editable: mode === "part" };
}

/** The `#supplierProjection` text for the raw `#supplierQty` and `#supplierRate` values, as supplierPreview(). */
export function supplierPreview(priced: string, rate: string, basis: SupplierBasis): string {
  const q = dec(priced);
  const r = dec(rate);
  const u = basis.unit;
  if (
    q === null ||
    r === null ||
    cmp(q, ZERO) < 0 ||
    cmp(q, basis.difference) > 0 ||
    (cmp(q, ZERO) > 0 && cmp(r, ZERO) <= 0)
  ) {
    return `Enter 0–${plain(basis.difference)}${u} priced and a positive adjustment rate when pricing.`;
  }
  return `Price ${fixed(q, 3)}${u} = ₹${indian(mul(q, r))}; carry ${fixed(sub(basis.difference, q), 3)}${u} that ${basis.debtor} owes us. Draft only.`;
}

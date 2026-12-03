/** Paise as an i64 string, as in `components.schemas.Money` of `contracts/openapi/core-v1.yaml`. */
export type Money = string;

/** A quantity in 1e-4 of `unit_code`, as in `components.schemas.Qty`. */
export type Qty = { value: string; unit_code: string };

/** The `pricing_type` enum of the trade schemas. */
export type PricingType = "FIXED_MCX" | "UNFIXED_MCX_LATER" | "OUTRIGHT" | "SPOT_USD";

/** A `commodity` row plus the quantity a rate is quoted per (FR-34, FR-77), supplied by the caller. */
export type CommodityDescriptor = {
  code: string;
  name: string;
  base_unit: string;
  display_dp: number | null;
  rate_basis: Qty;
};

/** An exact paise value `numer / denom` in lowest terms with `denom > 0` (Rust `ExactMoney`). */
export type ExactMoney = { numer: bigint; denom: bigint };

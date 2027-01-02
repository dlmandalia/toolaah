/**
 * Delivery Dashboard read (CR-221): the `GET /v1/pending` items of kind `delivery`, in API order; other kinds
 * (the Overview's among them) are skipped. Field map: toolaah-ui/README.md.
 */
import { check, isDecimal, isInstant, isPaise, isText, itemsOf, type Parsed } from "../desk/parse";

/** One `GET /pending` item of kind `delivery`: a delivery awaiting receipt, its booking and weight. */
export type Delivery = {
  delivery_ref: string;
  party_name: string;
  logistics_name: string;
  receipt_confirmed: boolean;
  unit_code: string;
  selected_nominal: string;
  selected_units: string;
  /** Null until bars are allocated. */
  allocated_actual: string | null;
  confirmed_nominal: string;
  booking_ref: string;
  rate_basis: string;
  reference_rate_paise: string;
  premium_paise: string;
  amount_left_paise: string;
  amount_as_of: string;
  shortfall_decision_recorded: boolean;
  account_side: "CUSTOMER" | "SUPPLIER";
  /** Weight account balance before this delivery. */
  opening_weight: string;
  nominal_weight: string;
  actual_weight: string;
  /** The bar the delivery's receipt and allocation name. */
  bar_ref: string;
};

/** Every delivery from the `GET /pending` items. Pure; never throws. */
export function parseDeliveries(pendingItems: unknown[]): Parsed<Delivery[]> {
  return itemsOf(pendingItems, "pending", "delivery", (raw, at) => {
    const bad =
      check(raw, at, isText, "a string", [
        "delivery_ref",
        "party_name",
        "logistics_name",
        "unit_code",
        "selected_units",
        "booking_ref",
        "rate_basis",
        "bar_ref",
      ]) ??
      check(raw, at, isDecimal, "a decimal string", [
        "selected_nominal",
        "confirmed_nominal",
        "opening_weight",
        "nominal_weight",
        "actual_weight",
      ]) ??
      check(raw, at, isPaise, "an i64 paise string", ["reference_rate_paise", "premium_paise", "amount_left_paise"]) ??
      check(raw, at, (v) => typeof v === "boolean", "a boolean", ["receipt_confirmed", "shortfall_decision_recorded"]);
    if (bad) return bad;
    if (raw.allocated_actual !== null && !isDecimal(raw.allocated_actual)) {
      return `${at}.allocated_actual is not a decimal string or null`;
    }
    if (!isInstant(raw.amount_as_of)) return `${at}.amount_as_of is not an RFC 3339 instant`;
    if (raw.account_side !== "CUSTOMER" && raw.account_side !== "SUPPLIER") {
      return `${at}.account_side is not CUSTOMER or SUPPLIER`;
    }
    const s = (f: string) => raw[f] as string;
    return {
      delivery_ref: s("delivery_ref"),
      party_name: s("party_name"),
      logistics_name: s("logistics_name"),
      receipt_confirmed: raw.receipt_confirmed as boolean,
      unit_code: s("unit_code"),
      selected_nominal: s("selected_nominal"),
      selected_units: s("selected_units"),
      allocated_actual: raw.allocated_actual,
      confirmed_nominal: s("confirmed_nominal"),
      booking_ref: s("booking_ref"),
      rate_basis: s("rate_basis"),
      reference_rate_paise: s("reference_rate_paise"),
      premium_paise: s("premium_paise"),
      amount_left_paise: s("amount_left_paise"),
      amount_as_of: raw.amount_as_of,
      shortfall_decision_recorded: raw.shortfall_decision_recorded as boolean,
      account_side: raw.account_side,
      opening_weight: s("opening_weight"),
      nominal_weight: s("nominal_weight"),
      actual_weight: s("actual_weight"),
      bar_ref: s("bar_ref"),
    };
  });
}

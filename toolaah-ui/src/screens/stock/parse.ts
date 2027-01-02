/**
 * Stock reads (CR-222): the `GET /v1/status` items of kind `stock_bar` (Available stock) and the
 * `GET /v1/pending` items of kind `supplier_receipt` (the Supplier receipt dialog), in API order; other kinds
 * are skipped. Field map: toolaah-ui/README.md.
 */
import { check, isDecimal, isText, itemsOf, type Parsed } from "../desk/parse";

/** A bar that can be reserved for a delivery, or one that is not available yet (with its badge). */
export type BarState =
  | { available: true; purity: string; logistics_name: string; reserve_for: string }
  | { available: false; detail: string; badge: string };

/** One `GET /status` item of kind `stock_bar`: a physical bar and its actual weight. */
export type StockBar = {
  bar_ref: string;
  commodity_code: "gold" | "silver";
  unit_code: string;
  actual_weight: string;
  state: BarState;
};

/** One `GET /pending` item of kind `supplier_receipt`: a purchase receipt whose actual weight differs. */
export type SupplierReceipt = {
  party_name: string;
  account_side: "CUSTOMER" | "SUPPLIER";
  booking_ref: string;
  unit_code: string;
  rate_basis: string;
  nominal_weight: string;
  actual_weight: string;
};

export type Stock = { bars: StockBar[]; receipts: SupplierReceipt[] };

/** Every stock bar from the `GET /status` items. Pure; never throws. */
export function parseStockBars(statusItems: unknown[]): Parsed<StockBar[]> {
  return itemsOf(statusItems, "status", "stock_bar", (raw, at) => {
    if (raw.commodity_code !== "gold" && raw.commodity_code !== "silver") return `${at}.commodity_code is not gold or silver`;
    const bad =
      check(raw, at, isText, "a string", ["bar_ref", "unit_code"]) ??
      check(raw, at, isDecimal, "a decimal string", ["actual_weight"]);
    if (bad) return bad;
    let state: BarState;
    if (raw.available === true) {
      const badState = check(raw, at, isText, "a string", ["purity", "logistics_name", "reserve_for"]);
      if (badState) return badState;
      state = {
        available: true,
        purity: raw.purity as string,
        logistics_name: raw.logistics_name as string,
        reserve_for: raw.reserve_for as string,
      };
    } else if (raw.available === false) {
      const badState = check(raw, at, isText, "a string", ["detail", "badge"]);
      if (badState) return badState;
      state = { available: false, detail: raw.detail as string, badge: raw.badge as string };
    } else {
      return `${at}.available is not a boolean`;
    }
    return {
      bar_ref: raw.bar_ref as string,
      commodity_code: raw.commodity_code,
      unit_code: raw.unit_code as string,
      actual_weight: raw.actual_weight as string,
      state,
    };
  });
}

/** Every supplier receipt from the `GET /pending` items. Pure; never throws. */
export function parseSupplierReceipts(pendingItems: unknown[]): Parsed<SupplierReceipt[]> {
  return itemsOf(pendingItems, "pending", "supplier_receipt", (raw, at) => {
    const bad =
      check(raw, at, isText, "a string", ["party_name", "booking_ref", "unit_code", "rate_basis"]) ??
      check(raw, at, isDecimal, "a decimal string", ["nominal_weight", "actual_weight"]);
    if (bad) return bad;
    if (raw.account_side !== "CUSTOMER" && raw.account_side !== "SUPPLIER") {
      return `${at}.account_side is not CUSTOMER or SUPPLIER`;
    }
    const s = (f: string) => raw[f] as string;
    return {
      party_name: s("party_name"),
      account_side: raw.account_side,
      booking_ref: s("booking_ref"),
      unit_code: s("unit_code"),
      rate_basis: s("rate_basis"),
      nominal_weight: s("nominal_weight"),
      actual_weight: s("actual_weight"),
    };
  });
}

/** The Stock page's bars and supplier receipts. Pure; never throws. */
export function parseStock(statusItems: unknown[], pendingItems: unknown[]): Parsed<Stock> {
  const bars = parseStockBars(statusItems);
  if (!bars.ok) return bars;
  const receipts = parseSupplierReceipts(pendingItems);
  if (!receipts.ok) return receipts;
  return { ok: true, value: { bars: bars.value, receipts: receipts.value } };
}

/**
 * Gold and Silver Ledger reads (CR-221): the `GET /v1/status` items of kind `ledger_booking` and
 * `weight_account`, in API order; other kinds are skipped. Field map: toolaah-ui/README.md.
 */
import { check, isCount, isDate, isDecimal, isPaise, isRecord, isText, itemsOf, type Parsed, type Rec } from "../desk/parse";

export type Commodity = "gold" | "silver";
export type Direction = "SALE" | "PURCHASE";

/** One `GET /status` item of kind `ledger_booking`: a booking with its nominal quantities and pricing. */
export type LedgerBooking = {
  commodity_code: Commodity;
  direction: Direction;
  party_name: string;
  nickname: string;
  booking_ref: string;
  booking_date: string;
  unit_code: string;
  booked_nominal: string;
  selected_nominal: string;
  confirmed_nominal: string;
  available_nominal: string;
  rate_basis: string;
  reference_rate_paise: string;
  premium_paise: string;
  pricing_status: string;
  pricing_amber: boolean;
  receipt_status: string;
  planned_units: number;
  planned_unit: string;
};

export type WeightEntry = { date: string; detail: string };

/** One `GET /status` item of kind `weight_account`: a customer or supplier weight balance and its history. */
export type WeightAccount = {
  commodity_code: Commodity;
  account_side: "CUSTOMER" | "SUPPLIER";
  party_name: string;
  balance_nominal: string;
  unit_code: string;
  history: WeightEntry[];
};

export type Ledger = { bookings: LedgerBooking[]; accounts: WeightAccount[] };

function commodity(raw: Rec, at: string): Commodity | string {
  return raw.commodity_code === "gold" || raw.commodity_code === "silver"
    ? raw.commodity_code
    : `${at}.commodity_code is not gold or silver`;
}

function booking(raw: Rec, at: string): LedgerBooking | string {
  const c = commodity(raw, at);
  if (c !== "gold" && c !== "silver") return c;
  if (raw.direction !== "SALE" && raw.direction !== "PURCHASE") return `${at}.direction is not SALE or PURCHASE`;
  const bad =
    check(raw, at, isText, "a string", [
      "party_name",
      "nickname",
      "booking_ref",
      "unit_code",
      "rate_basis",
      "pricing_status",
      "receipt_status",
      "planned_unit",
    ]) ??
    check(raw, at, isDecimal, "a decimal string", [
      "booked_nominal",
      "selected_nominal",
      "confirmed_nominal",
      "available_nominal",
    ]) ??
    check(raw, at, isPaise, "an i64 paise string", ["reference_rate_paise", "premium_paise"]);
  if (bad) return bad;
  if (!isDate(raw.booking_date)) return `${at}.booking_date is not a YYYY-MM-DD date`;
  if (raw.pricing_tone !== "ok" && raw.pricing_tone !== "amber") return `${at}.pricing_tone is not ok or amber`;
  if (!isCount(raw.planned_units)) return `${at}.planned_units is not a count`;
  const s = (f: string) => raw[f] as string;
  return {
    commodity_code: c,
    direction: raw.direction,
    party_name: s("party_name"),
    nickname: s("nickname"),
    booking_ref: s("booking_ref"),
    booking_date: s("booking_date"),
    unit_code: s("unit_code"),
    booked_nominal: s("booked_nominal"),
    selected_nominal: s("selected_nominal"),
    confirmed_nominal: s("confirmed_nominal"),
    available_nominal: s("available_nominal"),
    rate_basis: s("rate_basis"),
    reference_rate_paise: s("reference_rate_paise"),
    premium_paise: s("premium_paise"),
    pricing_status: s("pricing_status"),
    pricing_amber: raw.pricing_tone === "amber",
    receipt_status: s("receipt_status"),
    planned_units: raw.planned_units,
    planned_unit: s("planned_unit"),
  };
}

function account(raw: Rec, at: string): WeightAccount | string {
  const c = commodity(raw, at);
  if (c !== "gold" && c !== "silver") return c;
  if (raw.account_side !== "CUSTOMER" && raw.account_side !== "SUPPLIER") {
    return `${at}.account_side is not CUSTOMER or SUPPLIER`;
  }
  const bad = check(raw, at, isText, "a string", ["party_name", "unit_code"]);
  if (bad) return bad;
  if (!isDecimal(raw.balance_nominal)) return `${at}.balance_nominal is not a decimal string`;
  if (!Array.isArray(raw.history)) return `${at}.history is not a list`;
  const history: WeightEntry[] = [];
  for (const [i, e] of raw.history.entries()) {
    if (!isRecord(e) || !isDate(e.date) || !isText(e.detail)) return `${at}.history[${i}] is not a dated entry`;
    history.push({ date: e.date, detail: e.detail });
  }
  return {
    commodity_code: c,
    account_side: raw.account_side,
    party_name: raw.party_name as string,
    balance_nominal: raw.balance_nominal,
    unit_code: raw.unit_code as string,
    history,
  };
}

/** The ledger bookings and weight accounts from every `GET /status` item. Pure; never throws. */
export function parseLedger(statusItems: unknown[]): Parsed<Ledger> {
  const bookings = itemsOf(statusItems, "status", "ledger_booking", booking);
  if (!bookings.ok) return bookings;
  const accounts = itemsOf(statusItems, "status", "weight_account", account);
  if (!accounts.ok) return accounts;
  return { ok: true, value: { bookings: bookings.value, accounts: accounts.value } };
}

/** Reference Rate plus premium, in paise. */
export function netRatePaise(b: { reference_rate_paise: string; premium_paise: string }): string {
  return (BigInt(b.reference_rate_paise) + BigInt(b.premium_paise)).toString();
}

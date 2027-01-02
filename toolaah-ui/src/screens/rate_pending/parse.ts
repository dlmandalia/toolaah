/**
 * Reference Rate Pending read (CR-221): the `GET /v1/pending` items of kind `rate_pending_booking`, in API
 * order; other kinds (the Overview's among them) are skipped. Field map: toolaah-ui/README.md.
 */
import { check, isDecimal, isPaise, isText, itemsOf, type Parsed } from "../desk/parse";

/** One `GET /pending` item of kind `rate_pending_booking`: a booking whose Reference Rate is not fixed. */
export type RatePendingBooking = {
  booking_ref: string;
  party_name: string;
  commodity_code: "gold" | "silver";
  unit_code: string;
  unfixed_nominal: string;
  rate_basis: string;
  premium_paise: string;
  last_reference_rate_paise: string;
};

/** Every rate-pending booking from the `GET /pending` items. Pure; never throws. */
export function parseRatePending(pendingItems: unknown[]): Parsed<RatePendingBooking[]> {
  return itemsOf(pendingItems, "pending", "rate_pending_booking", (raw, at) => {
    if (raw.commodity_code !== "gold" && raw.commodity_code !== "silver") return `${at}.commodity_code is not gold or silver`;
    const bad =
      check(raw, at, isText, "a string", ["booking_ref", "party_name", "unit_code", "rate_basis"]) ??
      check(raw, at, isDecimal, "a decimal string", ["unfixed_nominal"]) ??
      check(raw, at, isPaise, "an i64 paise string", ["premium_paise", "last_reference_rate_paise"]);
    if (bad) return bad;
    const s = (f: string) => raw[f] as string;
    return {
      booking_ref: s("booking_ref"),
      party_name: s("party_name"),
      commodity_code: raw.commodity_code,
      unit_code: s("unit_code"),
      unfixed_nominal: s("unfixed_nominal"),
      rate_basis: s("rate_basis"),
      premium_paise: s("premium_paise"),
      last_reference_rate_paise: s("last_reference_rate_paise"),
    };
  });
}

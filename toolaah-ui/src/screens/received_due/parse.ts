/**
 * Received & Due reads (CR-222): the Recorded history is the `GET /v1/events` items of kind `money_entry`, in
 * API order; the Legal company options are the `legal_names` of the `GET /v1/status` `booking_party` items.
 * Other kinds are skipped. Field map: toolaah-ui/README.md.
 */
import { parseBookingParties } from "../booking/parse";
import { isInstant, isPaise, isText, itemsOf, type Parsed } from "../desk/parse";

export type EntryType = "remaining" | "customer_receipt" | "supplier_payment";

/** One `GET /events` item of kind `money_entry`: a manually recorded amount, in paise (i64 string). */
export type MoneyEntry = {
  at: string;
  entry_type: EntryType;
  amount_paise: string;
  /** The booking the entry names, when it names one. */
  booking_ref: string | null;
};

export type ReceivedDue = { legal_names: string[]; entries: MoneyEntry[] };

const ENTRY_TYPES: readonly string[] = ["remaining", "customer_receipt", "supplier_payment"];

/** Every money entry from the `GET /events` items. Pure; never throws. */
export function parseMoneyEntries(eventItems: unknown[]): Parsed<MoneyEntry[]> {
  return itemsOf(eventItems, "events", "money_entry", (raw, at) => {
    if (!isInstant(raw.at)) return `${at}.at is not an RFC 3339 instant`;
    if (typeof raw.entry_type !== "string" || !ENTRY_TYPES.includes(raw.entry_type)) {
      return `${at}.entry_type is not remaining, customer_receipt or supplier_payment`;
    }
    if (!isPaise(raw.amount_paise)) return `${at}.amount_paise is not an i64 paise string`;
    if (raw.booking_ref !== undefined && !isText(raw.booking_ref)) return `${at}.booking_ref is not a string`;
    return {
      at: raw.at,
      entry_type: raw.entry_type as EntryType,
      amount_paise: raw.amount_paise,
      booking_ref: raw.booking_ref ?? null,
    };
  });
}

/** The Received & Due page's company options and entries. Pure; never throws. */
export function parseReceivedDue(statusItems: unknown[], eventItems: unknown[]): Parsed<ReceivedDue> {
  const parties = parseBookingParties(statusItems);
  if (!parties.ok) return parties;
  const entries = parseMoneyEntries(eventItems);
  if (!entries.ok) return entries;
  return { ok: true, value: { legal_names: parties.value.flatMap((p) => p.legal_names), entries: entries.value } };
}

/**
 * New booking (SCR-07) read (CR-221): the Nickname and Legal company options are the `GET /v1/status` items
 * of kind `booking_party`, in API order. Field map: toolaah-ui/README.md.
 */
import { isText, itemsOf, type Parsed } from "../desk/parse";

/** One `GET /status` item of kind `booking_party`: a nickname and the legal companies booked under it. */
export type BookingParty = { nickname: string; legal_names: string[] };

/** The booking parties from every `GET /status` item. Pure; never throws. */
export function parseBookingParties(statusItems: unknown[]): Parsed<BookingParty[]> {
  return itemsOf(statusItems, "status", "booking_party", (raw, at) => {
    if (!isText(raw.nickname)) return `${at}.nickname is not a string`;
    const names = raw.legal_names;
    if (!Array.isArray(names) || names.length === 0 || !names.every(isText)) {
      return `${at}.legal_names is not a non-empty list of strings`;
    }
    return { nickname: raw.nickname, legal_names: names };
  });
}

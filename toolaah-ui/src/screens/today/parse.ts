/**
 * Today read (CR-221): the `GET /v1/events` items of kind `activity`, in API order; other kinds are skipped.
 * Field map: toolaah-ui/README.md.
 */
import { isDate, isInstant, isPaise, isText, itemsOf, type Parsed } from "../desk/parse";

/** What the row shows on its right: a status badge, or an amount in paise (i64 string). */
export type ActivityValue = { badge: string; amber: boolean } | { amount_paise: string };

/** One `GET /events` item of kind `activity`. */
export type Activity = {
  business_date: string;
  at: string;
  title: string;
  detail: string;
  value: ActivityValue;
};

/** Every activity from the `GET /events` items. Pure; never throws. */
export function parseActivities(eventItems: unknown[]): Parsed<Activity[]> {
  return itemsOf(eventItems, "events", "activity", (raw, at) => {
    if (!isDate(raw.business_date)) return `${at}.business_date is not a YYYY-MM-DD date`;
    if (!isInstant(raw.at)) return `${at}.at is not an RFC 3339 instant`;
    if (!isText(raw.title)) return `${at}.title is not a string`;
    if (!isText(raw.detail)) return `${at}.detail is not a string`;
    let value: ActivityValue;
    if (raw.badge !== undefined) {
      if (!isText(raw.badge)) return `${at}.badge is not a string`;
      if (raw.badge_tone !== "ok" && raw.badge_tone !== "amber") return `${at}.badge_tone is not ok or amber`;
      value = { badge: raw.badge, amber: raw.badge_tone === "amber" };
    } else if (isPaise(raw.amount_paise)) {
      value = { amount_paise: raw.amount_paise };
    } else {
      return `${at} has neither a badge nor an amount_paise i64 string`;
    }
    return { business_date: raw.business_date, at: raw.at, title: raw.title, detail: raw.detail, value };
  });
}

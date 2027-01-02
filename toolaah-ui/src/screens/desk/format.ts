const IST_DATE = new Intl.DateTimeFormat("en-GB", {
  year: "numeric",
  month: "2-digit",
  day: "2-digit",
  timeZone: "Asia/Kolkata",
});
const DAY_MONTH = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short", timeZone: "Asia/Kolkata" });
const TIME = new Intl.DateTimeFormat("en-GB", {
  hour: "2-digit",
  minute: "2-digit",
  hourCycle: "h23",
  timeZone: "Asia/Kolkata",
});

function part(parts: Intl.DateTimeFormatPart[], type: Intl.DateTimeFormatPartTypes): string {
  return parts.find((p) => p.type === type)?.value ?? "";
}

/** The Asia/Kolkata business date of `now` as an `<input type="date">` value, `YYYY-MM-DD`. */
export function businessDate(now: Date): string {
  const parts = IST_DATE.formatToParts(now);
  return `${part(parts, "year")}-${part(parts, "month")}-${part(parts, "day")}`;
}

/** A `YYYY-MM-DD` business date as the prototype's short date, e.g. `2026-01-05` -> `5 Jan`. */
export function shortDate(date: string): string {
  return DAY_MONTH.format(new Date(`${date}T12:00:00+05:30`));
}

/** An RFC 3339 instant as its Asia/Kolkata time, `HH:MM`. */
export function shortTime(instant: string): string {
  return TIME.format(new Date(instant));
}

/** An RFC 3339 instant as the prototype's day, month and time, e.g. `5 Jan, 09:30` (Asia/Kolkata). */
export function shortDateTime(instant: string): string {
  const d = new Date(instant);
  return `${DAY_MONTH.format(d)}, ${TIME.format(d)}`;
}

const WORDS = ["Zero", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine", "Ten", "Eleven", "Twelve"];

/** A count at the start of a sentence: words up to twelve (`3` -> `Three`), digits above. */
export function countWord(n: number): string {
  return WORDS[n] ?? String(n);
}

/** A decimal string as an input bound or value, without trailing zeros: `"1.500"` -> `"1.5"`, `"12.000"` -> `"12"`. */
export function bound(decimal: string): string {
  const [int, frac = ""] = decimal.split(".");
  const kept = frac.replace(/0+$/, "");
  return kept ? `${int}.${kept}` : int;
}

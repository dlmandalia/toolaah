const DESK_DATE = new Intl.DateTimeFormat("en-GB", { day: "2-digit", month: "short", timeZone: "Asia/Kolkata" });

/** The Daily desk business date in Asia/Kolkata, e.g. `{ day: "07", month: "Nov" }`. */
export function deskDate(date: Date): { day: string; month: string } {
  const parts = DESK_DATE.formatToParts(date);
  const part = (type: Intl.DateTimeFormatPartTypes) => parts.find((p) => p.type === type)?.value ?? "";
  return { day: part("day"), month: part("month") };
}

/** `2` -> `2 bookings`, `1` -> `1 booking`. */
export function counted(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

/**
 * Settings page read (CR-222): the one `GET /v1/status` item of kind `business_settings`; other kinds are
 * skipped. Field map: toolaah-ui/README.md.
 */
import { check, isDate, isDecimal, isText, itemsOf, shape, type Parsed } from "../desk/parse";

/** The `GET /status` item of kind `business_settings`: the business profile the Settings page shows. */
export type BusinessSettings = {
  timezone: string;
  /** Percentages as decimal strings. */
  gst_percent: string;
  tds_percent: string;
  effective_date: string;
};

/** The business settings from the `GET /status` items; exactly one item is expected. Pure; never throws. */
export function parseBusinessSettings(statusItems: unknown[]): Parsed<BusinessSettings> {
  const all = itemsOf(statusItems, "status", "business_settings", (raw, at) => {
    const bad =
      check(raw, at, isText, "a string", ["timezone"]) ??
      check(raw, at, isDecimal, "a decimal string", ["gst_percent", "tds_percent"]) ??
      check(raw, at, isDate, "a YYYY-MM-DD date", ["effective_date"]);
    if (bad) return bad;
    return {
      timezone: raw.timezone as string,
      gst_percent: raw.gst_percent as string,
      tds_percent: raw.tds_percent as string,
      effective_date: raw.effective_date as string,
    };
  });
  if (!all.ok) return all;
  if (all.value.length !== 1) return shape(`status has ${all.value.length} business_settings items, not one`);
  return { ok: true, value: all.value[0] };
}

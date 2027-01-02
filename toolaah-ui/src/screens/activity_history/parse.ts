/**
 * Activity history reads (CR-222): the deliveries of `GET /v1/pending` (`deliveries/parse.ts`) and the
 * `GET /v1/events` items of kind `audit`, in API order; other kinds are skipped. Field map: toolaah-ui/README.md.
 */
import { parseDeliveries, type Delivery } from "../deliveries/parse";
import { check, isText, itemsOf, type Parsed } from "../desk/parse";

/** One `GET /events` item of kind `audit`: a recorded action on a delivery's records. */
export type AuditRecord = {
  delivery_ref: string;
  /** The record the action was on, e.g. its booking. */
  ref: string;
  action: string;
  actor: string;
  source: string;
  request_id: string;
};

export type DeliveryHistory = { delivery: Delivery; audit: AuditRecord[] };

/** Every audit record from the `GET /events` items. Pure; never throws. */
export function parseAudit(eventItems: unknown[]): Parsed<AuditRecord[]> {
  return itemsOf(eventItems, "events", "audit", (raw, at) => {
    const fields = ["delivery_ref", "ref", "action", "actor", "source", "request_id"] as const;
    const bad = check(raw, at, isText, "a string", fields);
    if (bad) return bad;
    const s = (f: (typeof fields)[number]) => raw[f] as string;
    return {
      delivery_ref: s("delivery_ref"),
      ref: s("ref"),
      action: s("action"),
      actor: s("actor"),
      source: s("source"),
      request_id: s("request_id"),
    };
  });
}

/** Each delivery with the audit records that name it. Pure; never throws. */
export function parseActivityHistory(pendingItems: unknown[], eventItems: unknown[]): Parsed<DeliveryHistory[]> {
  const deliveries = parseDeliveries(pendingItems);
  if (!deliveries.ok) return deliveries;
  const audit = parseAudit(eventItems);
  if (!audit.ok) return audit;
  return {
    ok: true,
    value: deliveries.value.map((d) => ({ delivery: d, audit: audit.value.filter((a) => a.delivery_ref === d.delivery_ref) })),
  };
}

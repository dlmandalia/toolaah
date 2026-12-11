/**
 * U2.55 (M32): pending-delivery dashboard (FR-157, ADR-007).
 *
 * Renders the GET /reports/pending-delivery snapshot for all parties (04-lld/10-delta-v053-api.md §1, §5;
 * 10-delta-v053-data.md §3): a panel per party with Buy before Sell, never netted; each commodity's working
 * line `booked − delivered = pending`, its dated rows as given and 'No date' last (left out when 0);
 * INCOMPLETE on rows with `incomplete_qty > 0`; then grand totals per side, one line per commodity/unit.
 * The screen has no date, range, as-of or party control, and the read port takes no arguments. It does no
 * arithmetic on quantities. 3007 shows Retry; 2026 and 2027 show a message; nothing partial is shown.
 */
export { PendingDeliveryReport, default } from "./PendingDeliveryReport";
export type { PendingDeliveryReportProps } from "./PendingDeliveryReport";
export { canRetry, errorMessage, problemCode, type PendingDeliveryError } from "./errors";
export { parseSnapshot, type SnapshotParse } from "./parse";
export type {
  CommodityPending,
  DateRow,
  GrandLine,
  PartyPending,
  PendingDeliverySnapshot,
  ReadAnswer,
  ReadPendingDelivery,
} from "./port";

/**
 * Pending-delivery snapshot and read port (FR-157).
 *
 * The shape mirrors 04-lld/10-delta-v053-api.md §1 and 10-delta-v053-data.md §3. It is declared here
 * and must be reconciled with contracts/openapi/paths/pending_delivery.yaml (U2.54) by the merger
 * (evidence/U2.55/defects.md). Quantities are 1e-4 scaled integer strings; there are no floats.
 */
import type { Qty } from "../../lib";

/** One date row; `promised_date` null is the 'No date' row (data.md §3 n1). */
export type DateRow = { promised_date: string | null; pending: Qty; incomplete_qty: Qty };

/**
 * One commodity in a section: working line `booked − delivered − netted = pending`, then its date rows.
 * `netted` is shown only if > 0; absent means 0 and the line is `booked − delivered = pending`
 * (04-lld/12-delta-v061-api.md §7, CR-066).
 */
export type CommodityPending = {
  commodity_id: number;
  commodity_name: string;
  unit_code: string;
  booked: Qty;
  delivered: Qty;
  netted?: Qty;
  pending: Qty;
  rows: DateRow[];
};

/** One party: buy and sell sections, never netted. */
export type PartyPending = {
  party_id: number;
  party_name: string;
  buy: CommodityPending[];
  sell: CommodityPending[];
};

/** One grand-total line for one commodity/unit (ADR-007), with the same working line and `netted` rule. */
export type GrandLine = Omit<CommodityPending, "rows">;

export type PendingDeliverySnapshot = {
  parties: PartyPending[];
  grand_totals: { buy: GrandLine[]; sell: GrandLine[] };
};

export type ReadAnswer = { status: number; body: unknown };
/** Supplied by the wiring unit. It takes no arguments, so no date or party parameter can be sent. */
export type ReadPendingDelivery = () => Promise<ReadAnswer>;

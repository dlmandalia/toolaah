import { useCallback, useEffect, useRef, useState } from "react";
import { formatMoney, formatQty, pricingName, type Qty } from "../../lib";
import { errorMessage, type BookingsError } from "./errors";
import type { BookingsReadClient } from "./port";
import { deriveState, parseRow, type BookingRow, type BookingSource } from "./row";

/** Rows per read; the contract allows 1..200. */
export const PAGE_LIMIT = 50;

const DASH = "—";

const SIDE_LABELS: Record<NonNullable<BookingRow["side"]>, string> = { buy: "Buy", sell: "Sell" };

// The read rows carry no commodity descriptor, so qty shows in its own unit at the stored 4 places.
function qtyText(qty: Qty): string {
  return formatQty(qty, {
    code: qty.unit_code,
    name: qty.unit_code,
    base_unit: qty.unit_code,
    display_dp: null,
    rate_basis: { value: "10000", unit_code: qty.unit_code },
  });
}

export type PageResult =
  | { ok: true; rows: BookingRow[]; nextCursor: string | null }
  | { ok: false; error: BookingsError };

/** Fetches one page of one read. Never rejects: every failure comes back as a typed error. */
export async function fetchPage(
  client: BookingsReadClient,
  source: BookingSource,
  cursor?: string,
): Promise<PageResult> {
  const query = cursor === undefined ? { limit: PAGE_LIMIT } : { cursor, limit: PAGE_LIMIT };
  let result;
  try {
    result = source === "pending" ? await client.getPending(query) : await client.getStatus(query);
  } catch (e: unknown) {
    return { ok: false, error: { kind: "network", message: e instanceof Error ? e.message : String(e) } };
  }
  if (result.status !== 200) {
    return { ok: false, error: { kind: "http", status: result.status, code: result.error?.code ?? null } };
  }
  const { items, next_cursor } = result.data ?? {};
  if (!Array.isArray(items) || !(typeof next_cursor === "string" || next_cursor === null)) {
    return { ok: false, error: { kind: "parse", message: `${source}: page is not {items, next_cursor}` } };
  }
  const rows: BookingRow[] = [];
  for (const item of items) {
    const parsed = parseRow(item);
    if (!parsed.ok) return { ok: false, error: { kind: "parse", message: `${source}: ${parsed.message}` } };
    rows.push(parsed.row);
  }
  return { ok: true, rows, nextCursor: next_cursor };
}

type Feed = { rows: BookingRow[]; cursor: string | null };
const EMPTY_FEED: Feed = { rows: [], cursor: null };

type View = {
  pending: Feed;
  status: Feed;
  loaded: boolean;
  busy: boolean;
  error: BookingsError | null;
  retry: "initial" | "more";
};

function cell(value: string | undefined) {
  return value === undefined || value === "" ? DASH : value;
}

function Row({ row, source }: { row: BookingRow; source: BookingSource }) {
  const state = deriveState(row, source);
  // Awaiting-premium rows have no allotment, DO or net yet (FR-68), whatever the row carries.
  const hide = state.awaitingPremium;
  return (
    <div className="row" data-booking-id={row.id} data-state={state.label}>
      <div>
        <strong data-field="ref">{cell(row.ref)}</strong>
        <br />
        <small>
          <span data-field="side">{cell(row.side && SIDE_LABELS[row.side])}</span> ·{" "}
          <span data-field="pricing_type">{cell(row.pricing_type && pricingName(row.pricing_type))}</span> · Counterparty{" "}
          <span data-field="counterparty">{cell(row.counterparty_id === undefined ? undefined : `#${row.counterparty_id}`)}</span>{" "}
          · Commodity{" "}
          <span data-field="commodity">{cell(row.commodity_id === undefined ? undefined : `#${row.commodity_id}`)}</span> ·
          Qty <span data-field="qty">{cell(row.qty && qtyText(row.qty))}</span>
        </small>
        <br />
        <small>
          Allotment <span data-field="allotment">{hide ? DASH : cell(row.allotment)}</span> · DO{" "}
          <span data-field="do">{hide ? DASH : cell(row.do_number)}</span> · Net{" "}
          <span data-field="net">{hide ? DASH : cell(row.net_paise && formatMoney(row.net_paise))}</span>
        </small>
      </div>
      <div>
        <span className={state.incomplete ? "badge amber" : "badge"}>{state.label}</span>
        {state.reasons.length > 0 && (
          <>
            <br />
            <small data-field="reason">{state.reasons.join(" · ")}</small>
          </>
        )}
      </div>
    </div>
  );
}

/** Read-only bookings list (M32, U1.91). INCOMPLETE rows (FR-7, FR-68) come first. */
export function BookingsList({ client }: { client: BookingsReadClient }) {
  const [view, setView] = useState<View>({
    pending: EMPTY_FEED,
    status: EMPTY_FEED,
    loaded: false,
    busy: true,
    error: null,
    retry: "initial",
  });
  const alive = useRef(true);
  const feeds = useRef({ pending: EMPTY_FEED, status: EMPTY_FEED });
  feeds.current = { pending: view.pending, status: view.status };

  const loadInitial = useCallback(async () => {
    setView((v) => ({ ...v, busy: true, error: null }));
    const [pending, status] = await Promise.all([fetchPage(client, "pending"), fetchPage(client, "status")]);
    if (!alive.current) return;
    if (!pending.ok || !status.ok) {
      const error = !pending.ok ? pending.error : !status.ok ? status.error : null;
      setView((v) => ({ ...v, busy: false, error, retry: "initial" }));
      return;
    }
    setView({
      pending: { rows: pending.rows, cursor: pending.nextCursor },
      status: { rows: status.rows, cursor: status.nextCursor },
      loaded: true,
      busy: false,
      error: null,
      retry: "initial",
    });
  }, [client]);

  const loadMore = useCallback(async () => {
    const { pending, status } = feeds.current;
    setView((v) => ({ ...v, busy: true, error: null }));
    const [morePending, moreStatus] = await Promise.all([
      pending.cursor === null ? null : fetchPage(client, "pending", pending.cursor),
      status.cursor === null ? null : fetchPage(client, "status", status.cursor),
    ]);
    if (!alive.current) return;
    for (const r of [morePending, moreStatus]) {
      if (r && !r.ok) {
        const error = r.error;
        setView((v) => ({ ...v, busy: false, error, retry: "more" }));
        return;
      }
    }
    // All-or-nothing: rows are appended only when every requested page parsed.
    setView((v) => ({
      ...v,
      pending: morePending?.ok
        ? { rows: [...v.pending.rows, ...morePending.rows], cursor: morePending.nextCursor }
        : v.pending,
      status: moreStatus?.ok ? { rows: [...v.status.rows, ...moreStatus.rows], cursor: moreStatus.nextCursor } : v.status,
      busy: false,
      error: null,
    }));
  }, [client]);

  useEffect(() => {
    alive.current = true;
    void loadInitial();
    return () => {
      alive.current = false;
    };
  }, [loadInitial]);

  const pendingIds = new Set(view.pending.rows.map((r) => r.id));
  const listed = [
    ...view.pending.rows.map((row) => ({ row, source: "pending" as const })),
    ...view.status.rows.filter((r) => !pendingIds.has(r.id)).map((row) => ({ row, source: "status" as const })),
  ];
  const ordered = [
    ...listed.filter((l) => deriveState(l.row, l.source).incomplete),
    ...listed.filter((l) => !deriveState(l.row, l.source).incomplete),
  ];
  const hasMore = view.pending.cursor !== null || view.status.cursor !== null;

  return (
    <article className="panel">
      <h2>Bookings</h2>
      {view.busy && !view.loaded && <p role="status">Loading bookings…</p>}
      {view.error && (
        <div
          className="notice"
          role="alert"
          data-error-kind={view.error.kind}
          data-error-status={view.error.kind === "http" ? view.error.status : undefined}
          data-error-code={view.error.kind === "http" ? (view.error.code ?? undefined) : undefined}
        >
          {errorMessage(view.error)}{" "}
          <button type="button" onClick={() => void (view.retry === "initial" ? loadInitial() : loadMore())}>
            Retry
          </button>
        </div>
      )}
      {view.loaded && ordered.length === 0 && <p className="empty">No bookings</p>}
      {ordered.map(({ row, source }) => (
        <Row key={`${source}-${row.id}`} row={row} source={source} />
      ))}
      {view.loaded && hasMore && !view.error && (
        <div className="actions">
          <button type="button" disabled={view.busy} onClick={() => void loadMore()}>
            Load more
          </button>
        </div>
      )}
    </article>
  );
}

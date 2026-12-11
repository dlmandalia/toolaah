import { useCallback, useEffect, useState } from "react";
import { MINUS, formatQty, parseI64, type Qty } from "../../lib";
import { canRetry, errorMessage, problemCode, type PendingDeliveryError } from "./errors";
import { parseSnapshot } from "./parse";
import type { CommodityPending, DateRow, GrandLine, PendingDeliverySnapshot, ReadPendingDelivery } from "./port";

export type PendingDeliveryReportProps = { read: ReadPendingDelivery };

type View =
  | { state: "loading" }
  | { state: "ready"; snapshot: PendingDeliverySnapshot }
  | { state: "error"; error: PendingDeliveryError };

type Side = "buy" | "sell";
const SIDE_LABELS: Record<Side, string> = { buy: "Buy", sell: "Sell" };
const SIDES: Side[] = ["buy", "sell"];

// The snapshot carries no commodity descriptor, so qty shows in its own unit at the stored 4 places.
function qtyText(qty: Qty): string {
  return formatQty(qty, {
    code: qty.unit_code,
    name: qty.unit_code,
    base_unit: qty.unit_code,
    display_dp: null,
    rate_basis: { value: "10000", unit_code: qty.unit_code },
  });
}

/** Calls the port once and never rejects: every failure comes back as a typed error. */
async function fetchReport(read: ReadPendingDelivery): Promise<View> {
  let answer;
  try {
    answer = await read();
  } catch {
    return { state: "error", error: { kind: "network" } };
  }
  if (answer.status !== 200) {
    const code = problemCode(answer.status, answer.body);
    return { state: "error", error: { kind: "http", status: answer.status, code } };
  }
  const parsed = parseSnapshot(answer.body);
  return parsed.ok ? { state: "ready", snapshot: parsed.value } : { state: "error", error: { kind: "parse" } };
}

/** Pending-delivery dashboard (FR-157): every party in the snapshot, exactly as the server sends it. */
export function PendingDeliveryReport({ read }: PendingDeliveryReportProps) {
  const [view, setView] = useState<View>({ state: "loading" });

  const load = useCallback(async () => {
    setView({ state: "loading" });
    setView(await fetchReport(read));
  }, [read]);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <div>
      <article className="panel">
        <h2>Pending delivery</h2>
        {view.state === "loading" && (
          <p className="help" role="status">
            Loading…
          </p>
        )}
        {view.state === "error" && (
          <div className="notice" role="alert">
            <p>{errorMessage(view.error)}</p>
            {canRetry(view.error) && (
              <div className="actions">
                <button type="button" onClick={() => void load()}>
                  Retry
                </button>
              </div>
            )}
          </div>
        )}
        {view.state === "ready" && view.snapshot.parties.length === 0 && (
          <p className="help">Nothing is pending delivery.</p>
        )}
      </article>
      {view.state === "ready" && view.snapshot.parties.length > 0 && <Report snapshot={view.snapshot} />}
    </div>
  );
}

function Report({ snapshot }: { snapshot: PendingDeliverySnapshot }) {
  return (
    <>
      {snapshot.parties.map((party, i) => (
        <article className="panel" key={i} data-section="party" data-party-id={party.party_id}>
          <h2>{party.party_name}</h2>
          {SIDES.filter((side) => party[side].length > 0).map((side) => (
            <section key={side} data-side={side}>
              <h3>{SIDE_LABELS[side]}</h3>
              {party[side].map((c, j) => (
                <Commodity key={j} commodity={c} />
              ))}
            </section>
          ))}
        </article>
      ))}
      <article className="panel" data-section="grand">
        <h2>Grand totals</h2>
        {SIDES.filter((side) => snapshot.grand_totals[side].length > 0).map((side) => (
          <section key={side} data-side={side}>
            <h3>{SIDE_LABELS[side]}</h3>
            {snapshot.grand_totals[side].map((g, j) => (
              <Working key={j} line={g} kind="grand" />
            ))}
          </section>
        ))}
      </article>
    </>
  );
}

function Working({ line, kind }: { line: GrandLine; kind: "working" | "grand" }) {
  // netted is shown only if > 0 (api.md §7 v061); parse has already checked the identity.
  const netted = line.netted !== undefined && parseI64(line.netted.value) > 0n ? line.netted : null;
  return (
    <div className="row" data-row={kind} data-commodity-id={kind === "grand" ? line.commodity_id : undefined}>
      <div>{line.commodity_name}</div>
      {netted === null ? (
        <div>
          {qtyText(line.booked)} {MINUS} {qtyText(line.delivered)} = {qtyText(line.pending)}
        </div>
      ) : (
        <div>
          {qtyText(line.booked)} {MINUS} {qtyText(line.delivered)} {MINUS} {qtyText(netted)} = {qtyText(line.pending)}
        </div>
      )}
    </div>
  );
}

function Commodity({ commodity }: { commodity: CommodityPending }) {
  const dated = commodity.rows.filter((r) => r.promised_date !== null);
  // 'No date' is its own row, always last, and left out when its pending is 0 (data.md §3 n1).
  const noDate = commodity.rows.filter((r) => r.promised_date === null && parseI64(r.pending.value) !== 0n);
  return (
    <div data-commodity-id={commodity.commodity_id}>
      <Working line={commodity} kind="working" />
      {dated.map((r, i) => (
        <Row key={`d${i}`} row={r} />
      ))}
      {noDate.map((r, i) => (
        <Row key={`n${i}`} row={r} />
      ))}
    </div>
  );
}

function Row({ row }: { row: DateRow }) {
  const date = row.promised_date;
  return (
    <div className="row" data-row={date === null ? "no-date" : "date"} data-date={date ?? undefined}>
      <div>{date ?? "No date"}</div>
      <div>
        {qtyText(row.pending)}
        {parseI64(row.incomplete_qty.value) > 0n && (
          <>
            {" "}
            <span className="badge amber">INCOMPLETE {qtyText(row.incomplete_qty)}</span>
          </>
        )}
      </div>
    </div>
  );
}

export default PendingDeliveryReport;

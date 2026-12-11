import { useEffect, useState } from "react";
import { callDashboard, type DashboardError, type GetDashboard } from "./call";
import { formatQty, formatValue } from "./format";
import type { DashboardRow } from "./parse";
import { buildDisplayRows } from "./totals";

const PAGE_LIMIT = 200;

type State =
  | { phase: "loading" }
  | { phase: "ready"; rows: DashboardRow[] }
  | { phase: "error"; error: DashboardError };

export type DashboardScreenProps = { getDashboard: GetDashboard };

function errorMessage(error: DashboardError): string {
  switch (error.kind) {
    case "PROBLEM":
      return `The dashboard could not be loaded (${error.code}).`;
    case "NETWORK":
      return "The dashboard could not be reached.";
    case "RESULT_SHAPE":
      return "The dashboard answer was not in the expected shape.";
    case "UNEXPECTED_RESPONSE":
      return `The dashboard gave an unexpected answer (status ${error.status}).`;
  }
}

/** M32 dashboard (FR-33): net qty and value by party and month, with FY totals. Read-only. */
export function DashboardScreen({ getDashboard }: DashboardScreenProps) {
  const [attempt, setAttempt] = useState(0);
  const [state, setState] = useState<State>({ phase: "loading" });

  useEffect(() => {
    let cancelled = false;
    async function loadAll() {
      const rows: DashboardRow[] = [];
      let cursor: string | undefined;
      for (;;) {
        const req = cursor === undefined ? { limit: PAGE_LIMIT } : { cursor, limit: PAGE_LIMIT };
        const res = await callDashboard(getDashboard, req);
        if (cancelled) return;
        if (!res.ok) {
          setState({ phase: "error", error: res.error });
          return;
        }
        rows.push(...res.page.items);
        const next = res.page.next_cursor;
        if (next === null || next === "") break;
        cursor = next;
      }
      setState({ phase: "ready", rows });
    }
    void loadAll();
    return () => {
      cancelled = true;
    };
  }, [getDashboard, attempt]);

  function retry() {
    setState({ phase: "loading" });
    setAttempt((n) => n + 1);
  }

  return (
    <article className="panel">
      <h2>Net position by party and period</h2>
      {state.phase === "loading" && (
        <p role="status" className="muted">
          Loading dashboard
        </p>
      )}
      {state.phase === "error" && (
        <div role="alert" className="notice">
          <p>{errorMessage(state.error)}</p>
          <div className="actions">
            <button type="button" className="primary" onClick={retry}>
              Retry
            </button>
          </div>
        </div>
      )}
      {state.phase === "ready" && state.rows.length === 0 && <p className="empty muted">No dashboard rows yet</p>}
      {state.phase === "ready" && state.rows.length > 0 && (
        <table>
          <thead>
            <tr>
              <th scope="col">Party</th>
              <th scope="col">Period</th>
              <th scope="col">Commodity</th>
              <th scope="col">Unit</th>
              <th scope="col">Net qty</th>
              <th scope="col">Net value</th>
            </tr>
          </thead>
          <tbody>
            {buildDisplayRows(state.rows).map((d, i) =>
              d.kind === "month" ? (
                <tr key={i} data-row="month">
                  <td>{d.row.party_name}</td>
                  <td>{d.row.period}</td>
                  <td>{d.row.commodity_code}</td>
                  <td>{d.row.unit_code}</td>
                  <td>{formatQty(d.row.net_qty_e4, d.row.unit_code)}</td>
                  <td>{formatValue(d.row.net_value)}</td>
                </tr>
              ) : (
                <tr key={i} data-row="fy-total">
                  <td>
                    <strong>{d.row.party_name}</strong>
                  </td>
                  <td>
                    <strong>{`${d.row.fy} total`}</strong>
                  </td>
                  <td>
                    <strong>{d.row.commodity_code}</strong>
                  </td>
                  <td>
                    <strong>{d.row.unit_code}</strong>
                  </td>
                  <td>
                    <strong>{formatQty(d.row.net_qty_e4, d.row.unit_code)}</strong>
                  </td>
                  <td>
                    <strong>{formatValue(d.row.net_value)}</strong>
                  </td>
                </tr>
              ),
            )}
          </tbody>
        </table>
      )}
    </article>
  );
}

export default DashboardScreen;

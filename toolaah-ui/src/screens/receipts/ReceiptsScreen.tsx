/** Receipts screen (U1.99): enter the buy trade no. once, then received bars and boxes by bar no., weight, brand and declared weight; show the passed-in received bars with their same-bar flag. */
import { useId, useMemo, useRef, useState } from "react";
import { callCreateReceipt, type CreateReceipt } from "./client";
import { messageFor, type ReceiptsError } from "./errors";
import { buildBars, formatQty, parseReceivedBars, rowErrors, toTradeId, type EntryRow, type ReceivedBar } from "./helpers";

export interface ReceiptsScreenProps {
  createReceipt: CreateReceipt;
  /** Base unit of the typed weights, for example `kg`. */
  unitCode: string;
  /** Checked by `parseReceivedBars`; the screen never works out a match itself. */
  receivedBars: unknown;
}

interface Row extends EntryRow {
  id: number;
  touchedBar: boolean;
  touchedWeight: boolean;
  touchedBrand: boolean;
  touchedDeclared: boolean;
}

type Status =
  | { kind: "idle" }
  | { kind: "saving" }
  | { kind: "saved"; count: number }
  | { kind: "in_progress" }
  | { kind: "error"; error: ReceiptsError };

export function ReceiptsScreen({ createReceipt, unitCode, receivedBars }: ReceiptsScreenProps) {
  const uid = useId();
  const nextId = useRef(1);
  const emptyRow = (): Row => ({
    id: nextId.current++,
    barNo: "",
    weight: "",
    brand: "",
    declaredWeight: "",
    touchedBar: false,
    touchedWeight: false,
    touchedBrand: false,
    touchedDeclared: false,
  });
  const [rows, setRows] = useState<Row[]>(() => [emptyRow()]);
  const [tradeId, setTradeId] = useState("");
  const [touchedTrade, setTouchedTrade] = useState(false);
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  const keyRef = useRef<string | null>(null);
  const inFlight = useRef(false);
  const received = useMemo(() => parseReceivedBars(receivedBars), [receivedBars]);

  const saving = status.kind === "saving";
  const tradeBad = toTradeId(tradeId) === null;
  const invalid = tradeBad || rows.some((r) => Object.keys(rowErrors(r)).length > 0);
  const tradeErr = touchedTrade && tradeBad ? "Enter a trade no. of 1 or more" : undefined;
  const tradeErrId = `${uid}-trade-err`;

  // Any edit after a failed or pending submit means the next Save is a new request with a new key.
  function edit(next: Row[]) {
    keyRef.current = null;
    setRows(next);
    setStatus({ kind: "idle" });
  }

  function change(id: number, patch: Partial<Row>) {
    edit(rows.map((r) => (r.id === id ? { ...r, ...patch } : r)));
  }

  function changeTrade(value: string) {
    keyRef.current = null;
    setTradeId(value);
    setTouchedTrade(true);
    setStatus({ kind: "idle" });
  }

  async function submit() {
    if (inFlight.current) return;
    const built = buildBars(rows, unitCode, tradeId);
    if (!built.ok) return;
    const key = (keyRef.current ??= crypto.randomUUID());
    inFlight.current = true;
    setStatus({ kind: "saving" });
    const r = await callCreateReceipt(createReceipt, {
      header: { "Idempotency-Key": key, "X-Source": "ui" },
      body: { trade_id: built.trade_id, bars: built.bars },
    });
    inFlight.current = false;
    if (!r.ok) {
      setStatus({ kind: "error", error: r.error });
    } else if (r.state === "in_progress") {
      setStatus({ kind: "in_progress" });
    } else {
      keyRef.current = null;
      setRows([emptyRow()]);
      setTradeId("");
      setTouchedTrade(false);
      setStatus({ kind: "saved", count: built.bars.length });
    }
  }

  return (
    <section>
      <article className="panel" aria-labelledby={`${uid}-entry`}>
        <h2 id={`${uid}-entry`}>Receive bars</h2>
        <p className="help">A box is entered as a bar.</p>
        <div className="formgrid">
          <label>
            Buy trade no.
            <input
              type="text"
              value={tradeId}
              disabled={saving}
              aria-invalid={tradeErr ? true : undefined}
              aria-describedby={tradeErr ? tradeErrId : undefined}
              onChange={(e) => changeTrade(e.target.value)}
            />
          </label>
          {tradeErr && (
            <p className="help" id={tradeErrId}>
              {tradeErr}
            </p>
          )}
        </div>
        {rows.map((row) => {
          const errs = rowErrors(row);
          const barErr = row.touchedBar ? errs.barNo : undefined;
          const weightErr = row.touchedWeight ? errs.weight : undefined;
          const brandErr = row.touchedBrand ? errs.brand : undefined;
          const declaredErr = row.touchedDeclared ? errs.declaredWeight : undefined;
          const barErrId = `${uid}-bar-${row.id}-err`;
          const weightErrId = `${uid}-weight-${row.id}-err`;
          const brandErrId = `${uid}-brand-${row.id}-err`;
          const declaredErrId = `${uid}-declared-${row.id}-err`;
          return (
            <div className="row" key={row.id}>
              <div className="formgrid">
                <label>
                  Bar no.
                  <input
                    type="text"
                    value={row.barNo}
                    disabled={saving}
                    aria-invalid={barErr ? true : undefined}
                    aria-describedby={barErr ? barErrId : undefined}
                    onChange={(e) => change(row.id, { barNo: e.target.value, touchedBar: true })}
                  />
                </label>
                <label>
                  {`Weight (${unitCode})`}
                  <input
                    type="text"
                    value={row.weight}
                    disabled={saving}
                    aria-invalid={weightErr ? true : undefined}
                    aria-describedby={weightErr ? weightErrId : undefined}
                    onChange={(e) => change(row.id, { weight: e.target.value, touchedWeight: true })}
                  />
                </label>
                <label>
                  Brand
                  <input
                    type="text"
                    value={row.brand}
                    disabled={saving}
                    aria-invalid={brandErr ? true : undefined}
                    aria-describedby={brandErr ? brandErrId : undefined}
                    onChange={(e) => change(row.id, { brand: e.target.value, touchedBrand: true })}
                  />
                </label>
                <label>
                  {`Declared weight (${unitCode})`}
                  <input
                    type="text"
                    value={row.declaredWeight}
                    disabled={saving}
                    aria-invalid={declaredErr ? true : undefined}
                    aria-describedby={declaredErr ? declaredErrId : undefined}
                    onChange={(e) => change(row.id, { declaredWeight: e.target.value, touchedDeclared: true })}
                  />
                </label>
                {barErr && (
                  <p className="help" id={barErrId}>
                    {barErr}
                  </p>
                )}
                {weightErr && (
                  <p className="help" id={weightErrId}>
                    {weightErr}
                  </p>
                )}
                {brandErr && (
                  <p className="help" id={brandErrId}>
                    {brandErr}
                  </p>
                )}
                {declaredErr && (
                  <p className="help" id={declaredErrId}>
                    {declaredErr}
                  </p>
                )}
              </div>
              <button
                type="button"
                disabled={saving || rows.length === 1}
                onClick={() => edit(rows.filter((r) => r.id !== row.id))}
              >
                Remove
              </button>
            </div>
          );
        })}
        <div className="actions">
          <button type="button" disabled={saving} onClick={() => edit([...rows, emptyRow()])}>
            Add bar
          </button>
          <button type="button" className="primary" disabled={saving || invalid} onClick={() => void submit()}>
            Save
          </button>
        </div>
        {saving && (
          <p className="help" role="status">
            Saving
          </p>
        )}
        {status.kind === "saved" && (
          <p className="notice" role="status">
            {`Receipt saved · ${status.count} ${status.count === 1 ? "bar" : "bars"}`}
          </p>
        )}
        {status.kind === "in_progress" && (
          <p className="notice" role="status">
            In progress
          </p>
        )}
        {status.kind === "error" && <ErrorNotice error={status.error} onRetry={() => void submit()} />}
      </article>
      <article className="panel" aria-labelledby={`${uid}-received`}>
        <h2 id={`${uid}-received`}>Received bars</h2>
        {!received.ok ? (
          <p className="notice" role="alert">
            {messageFor(received.error)}
          </p>
        ) : received.bars.length === 0 ? (
          <p className="empty">No received bars yet.</p>
        ) : (
          received.bars.map((b, i) => <ReceivedRow key={i} bar={b} />)
        )}
      </article>
    </section>
  );
}

function ErrorNotice({ error, onRetry }: { error: ReceiptsError; onRetry: () => void }) {
  return (
    <div className="notice" role="alert">
      <p>{messageFor(error)}</p>
      {error.kind === "PROBLEM" && error.detail !== undefined && <p>{error.detail}</p>}
      {error.kind === "PROBLEM" &&
        error.fields.map((f, i) => (
          <p className="help" key={i}>
            {`${f.path}: ${f.rule}`}
          </p>
        ))}
      <div className="actions">
        <button type="button" onClick={onRetry}>
          Retry
        </button>
      </div>
    </div>
  );
}

function ReceivedRow({ bar }: { bar: ReceivedBar }) {
  const { dup } = bar;
  return (
    <div className="row">
      <div>
        <strong>{bar.bar_no}</strong>
        <br />
        <small>{`${formatQty(bar.weight)} · ${bar.supplier} · ${bar.brand}`}</small>
        {dup.state === "flagged" && <p className="help">{`Matches bar ${dup.match_bar_no}`}</p>}
      </div>
      {dup.state === "flagged" && <span className="badge amber">Possible same bar</span>}
      {dup.state === "marked_same" && <span className="badge">{`Marked same as bar ${dup.match_bar_no}`}</span>}
      {dup.state === "marked_distinct" && <span className="badge">{`Marked distinct from bar ${dup.match_bar_no}`}</span>}
    </div>
  );
}

export default ReceiptsScreen;

import { useEffect, useId, useState } from "react";
import type { TradePatch } from "../../api/gen";
import { callPreview, stableJson, type ImpactClient, type ImpactError, type PreviewResult } from "./call";
import type { ImpactChange } from "./parse";

export type ReallotImpactPanelProps = {
  tradeId: number;
  patch: TradePatch;
  onConfirm: () => void;
  onCancel: () => void;
  client: ImpactClient;
};

const PROBLEM_MESSAGES: Record<string, string> = {
  UNAUTHORIZED: "Not authorised to preview this edit.",
  NOT_FOUND: "Trade not found.",
  INTERNAL: "The server failed to preview this edit.",
  BUSY: "The server is busy. Try again.",
  DEADLINE: "The preview timed out. Try again.",
};

export function errorMessage(error: ImpactError): string {
  switch (error.kind) {
    case "PROBLEM":
      return PROBLEM_MESSAGES[error.code] ?? "The preview failed.";
    case "NETWORK":
      return "Could not reach the server.";
    case "IMPACT_SHAPE":
      return "The impact preview could not be read.";
    case "UNEXPECTED_RESPONSE":
      return "Unexpected response from the server.";
  }
}

const DASH = "—";

const show = (v: number | string | undefined) => (v === undefined ? DASH : String(v));

function ChangeRow({ change }: { change: ImpactChange }) {
  return (
    <div className="row">
      <div>
        <strong>Bar {change.bar_serial ?? show(change.bar_id)}</strong>
        <div className="help">
          From trade <span>{show(change.from_trade_id)}</span> to trade <span>{show(change.to_trade_id)}</span>
        </div>
      </div>
      <div className="amount">{change.qty ? `${change.qty.value} ${change.qty.unit_code}` : DASH}</div>
      <span className="badge">{change.effect ?? DASH}</span>
    </div>
  );
}

/** Read-only preview of what a proposed trade edit does to allotments. Never saves. */
export function ReallotImpactPanel({ tradeId, patch, onConfirm, onCancel, client }: ReallotImpactPanelProps) {
  const headingId = useId();
  const patchKey = stableJson(patch);
  const [attempt, setAttempt] = useState(0);
  const requestKey = `${tradeId}|${patchKey}|${attempt}`;
  const [answer, setAnswer] = useState<{ key: string; result: PreviewResult } | null>(null);

  useEffect(() => {
    let live = true;
    void callPreview(client, tradeId, JSON.parse(patchKey) as TradePatch).then((result) => {
      if (live) setAnswer({ key: requestKey, result });
    });
    return () => {
      live = false;
    };
    // Keyed by trade id, patch content and retry count only, so re-renders never re-call.
  }, [requestKey]);

  const result = answer?.key === requestKey ? answer.result : null;
  const ready = result?.ok === true;

  return (
    <section className="panel" aria-labelledby={headingId}>
      <h2 id={headingId}>Re-allot impact</h2>
      {result === null && (
        <p className="help" role="status">
          Loading impact…
        </p>
      )}
      {result?.ok === false && (
        <div className="notice" role="alert">
          <p>{errorMessage(result.error)}</p>
          <div className="actions">
            <button type="button" onClick={() => setAttempt((n) => n + 1)}>
              Retry
            </button>
          </div>
        </div>
      )}
      {result?.ok === true && result.changes.length === 0 && <p className="empty">No allotment changes</p>}
      {result?.ok === true && result.changes.map((change, i) => <ChangeRow key={i} change={change} />)}
      <div className="actions">
        <button type="button" onClick={onCancel}>
          Cancel
        </button>
        <button type="button" className="primary" disabled={!ready} onClick={() => ready && onConfirm()}>
          Confirm
        </button>
      </div>
    </section>
  );
}

export default ReallotImpactPanel;

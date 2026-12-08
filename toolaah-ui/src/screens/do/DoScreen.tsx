import { useMemo, useRef, useState } from "react";
import { callFile, callWrite, errorMessage, type DoError } from "./errors";
import type { DoClient, Id } from "./port";
import {
  CHECK_LABELS,
  PART_LABELS,
  STATE_LABELS,
  blockCauses,
  currentVersion,
  parseDoView,
  sortedVersions,
  warningText,
  type DoView,
  type DoWarningView,
} from "./view";

type Action =
  | { op: "create" }
  | { op: "approve"; id: Id }
  | { op: "download"; doc_id: Id; version: number };

/** One submit. A Retry reruns the same attempt, so it keeps its Idempotency-Key. */
interface Attempt {
  action: Action;
  key: string;
}

type Status =
  | { phase: "idle" }
  | { phase: "loading" }
  | { phase: "saved"; op: "create" | "approve"; id: Id; version: number }
  | { phase: "in_progress" }
  | { phase: "error"; error: DoError; attempt: Attempt };

export interface DoScreenProps {
  client: DoClient;
  /** The DO view, checked by `parseDoView` before anything is drawn. */
  view: unknown;
}

function saveFile(blob: Blob, name: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  URL.revokeObjectURL(url);
}

function ErrorState({ error, onRetry }: { error: DoError; onRetry?: () => void }) {
  return (
    <div className="notice" role="alert">
      <strong>{errorMessage(error)}</strong>
      {error.kind === "PROBLEM" && (
        <>
          {" "}
          <span className="badge amber">{error.code}</span>
          {error.detail && <p>{error.detail}</p>}
          <p className="help">Trace {error.trace_id}</p>
        </>
      )}
      {onRetry && (
        <div className="actions">
          <button onClick={onRetry}>Retry</button>
        </div>
      )}
    </div>
  );
}

export function DoScreen({ client, view: input }: DoScreenProps) {
  const parsed = useMemo(() => parseDoView(input), [input]);
  const [status, setStatus] = useState<Status>({ phase: "idle" });
  const [createdId, setCreatedId] = useState<Id | null>(null);
  const [createdWarning, setCreatedWarning] = useState<DoWarningView | null>(null);
  const inFlight = useRef(false);

  if (!parsed.ok) return <ErrorState error={parsed.error} />;
  const view: DoView = parsed.view;

  const causes = blockCauses(view);
  const blocked = causes.length > 0;
  const busy = status.phase === "loading";
  const targetId = createdId ?? view.do_id;
  const current = currentVersion(view);
  // After a create in this session its answer is the newest server result; otherwise the view's.
  const warning = createdId === null ? view.warning : createdWarning;

  async function run(attempt: Attempt) {
    if (inFlight.current) return;
    inFlight.current = true;
    setStatus({ phase: "loading" });
    const { action, key } = attempt;
    const header = { "Idempotency-Key": key, "X-Source": "ui" as const };
    if (action.op === "download") {
      const result = await callFile(() => client.getDocFile({ path: { id: action.doc_id, n: action.version } }));
      inFlight.current = false;
      if (!result.ok) return setStatus({ phase: "error", error: result.error, attempt });
      saveFile(result.value, `do-${action.doc_id}-v${action.version}`);
      return setStatus({ phase: "idle" });
    }
    const result = await callWrite(() =>
      action.op === "create"
        ? client.createDo({ header, body: { trade_ids: view.trades.map((t) => t.trade_id), vault_id: view.vault_id } })
        : client.approveDo({ path: { id: action.id }, header }),
    );
    inFlight.current = false;
    if (!result.ok) return setStatus({ phase: "error", error: result.error, attempt });
    if (result.value.kind === "IN_PROGRESS") return setStatus({ phase: "in_progress" });
    if (action.op === "create") {
      setCreatedId(result.value.id);
      setCreatedWarning(result.value.warning);
    }
    setStatus({ phase: "saved", op: action.op, id: result.value.id, version: result.value.version });
  }

  function submit(action: Action) {
    if (busy || (action.op !== "download" && blocked)) return;
    void run({ action, key: crypto.randomUUID() });
  }

  function download(doc_id: Id, version: number) {
    return () => submit({ op: "download", doc_id, version });
  }

  return (
    <div>
      <article className="panel">
        <div className="row">
          <div>
            <p className="eyebrow">Delivery order</p>
            <h2>{view.do_number ?? "No DO number yet"}</h2>
            {view.invoice_no !== null && <small>Invoice {view.invoice_no}</small>}
          </div>
          <span className={blocked ? "badge amber" : "badge"}>{blocked ? "Blocked" : "Ready"}</span>
        </div>
        <ol className="steps">
          {view.checks.map((c) => (
            <li key={c.id}>
              {CHECK_LABELS[c.id]} <span className={c.pass ? "badge" : "badge amber"}>{c.pass ? "OK" : "Blocked"}</span>
              {!c.pass && c.reason && <p className="help">{c.reason}</p>}
            </li>
          ))}
        </ol>
        <p className="help">
          Collector {view.collector.name} · Aadhaar ••••<span>{view.collector.aadhaar_last4}</span>
        </p>
        {view.trades.map((t) => (
          <p className="help" key={String(t.trade_id)}>
            Trade {t.trade_id} · rate {t.rate}
          </p>
        ))}
        {warning !== null && (
          <div className="notice" role="status">
            {warningText(warning)}
          </div>
        )}
        {blocked && (
          <div className="notice" role="status">
            <strong>DO blocked</strong>
            <ul>
              {causes.map((c) => (
                <li key={c}>{c}</li>
              ))}
            </ul>
          </div>
        )}
        <div className="actions">
          {view.do_id === null && createdId === null && (
            <button className="primary" disabled={blocked || busy} onClick={() => submit({ op: "create" })}>
              Create DO
            </button>
          )}
          {targetId !== null && (
            <button className="primary" disabled={blocked || busy} onClick={() => submit({ op: "approve", id: targetId })}>
              Approve DO
            </button>
          )}
        </div>
      </article>
      {status.phase === "loading" && <p role="status">Working…</p>}
      {status.phase === "in_progress" && <p role="status">In progress</p>}
      {status.phase === "saved" && (
        <p role="status">
          <strong>
            DO {status.id} · version {status.version}
          </strong>{" "}
          <span className="badge">{status.op === "create" ? "Created" : "Approved"}</span>
        </p>
      )}
      {status.phase === "error" && <ErrorState error={status.error} onRetry={() => void run(status.attempt)} />}

      <article className="panel">
        <h3>Versions</h3>
        {view.versions.length === 0 ? (
          <p className="empty">No DO yet</p>
        ) : (
          sortedVersions(view).map((v) => (
            <div className="row" key={v.version}>
              <div>
                <strong>v{v.version}</strong> <span>{v.number}</span>{" "}
                <span className="badge">{STATE_LABELS[v.state]}</span>
                {v.version === current && <span className="badge">Current</span>}
                {v.burned && <span className="badge amber">Burned, not reused</span>}
                <p className="help">
                  sha256 <span title={v.sha256}>{v.sha256.slice(0, 12)}</span>
                </p>
              </div>
              <button aria-label={`Download v${v.version}`} disabled={busy} onClick={download(v.doc_id, v.version)}>
                Download
              </button>
            </div>
          ))
        )}
      </article>

      <article className="panel">
        <h3>Pack</h3>
        {view.pack.map((p) => (
          <div className="row" key={p.part}>
            <span>{PART_LABELS[p.part]}</span>
            <span className={p.present ? "badge" : "badge amber"}>{p.present ? "Present" : "Missing"}</span>
            {p.present && p.doc_id !== undefined && p.version !== undefined && (
              <button aria-label={`Download ${PART_LABELS[p.part]}`} disabled={busy} onClick={download(p.doc_id, p.version)}>
                Download
              </button>
            )}
          </div>
        ))}
        {view.pack
          .filter((p) => !p.present)
          .map((p) => (
            <p className="help" key={p.part}>
              Blocked: missing {PART_LABELS[p.part]}
            </p>
          ))}
      </article>
    </div>
  );
}

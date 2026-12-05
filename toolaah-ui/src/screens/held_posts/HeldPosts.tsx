import { useCallback, useEffect, useRef, useState } from "react";
import { call, errorMessage, type HeldError } from "./errors";
import type { HeldAction, HeldPostsClient, HeldRow, PostEvent } from "./port";

/** A row as shown: its state follows the row's events once a write subscribed to them. */
type ShownRow = Omit<HeldRow, "state"> & { state: HeldRow["state"] | PostEvent["state"] };

type Op = "resend" | "mark_sent" | "drop";

/** One write. A Retry reruns the same attempt, so it keeps its Idempotency-Key. */
interface Attempt {
  op: Op;
  id: number;
  version: number;
  reason: string;
  key: string;
}

type Status = { phase: "idle" } | { phase: "loading" } | { phase: "error"; error: HeldError; attempt: Attempt };

const LABELS: Record<HeldAction, string> = { resend: "Resend", mark_sent: "Mark sent", drop: "Drop" };

export interface HeldPostsProps {
  client: HeldPostsClient;
}

function ErrorState({ error, onRetry }: { error: HeldError; onRetry?: () => void }) {
  return (
    <div className="notice" role="alert">
      <strong>{errorMessage(error)}</strong>
      {error.kind === "PROBLEM" && (
        <>
          {" "}
          <span className="badge amber">{error.problem.code}</span>
          <p className="help">Trace {error.problem.trace_id}</p>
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

export function HeldPosts({ client }: HeldPostsProps) {
  const [rows, setRows] = useState<ShownRow[] | null>(null);
  const [listError, setListError] = useState<HeldError | null>(null);
  const [status, setStatus] = useState<Status>({ phase: "idle" });
  const [step, setStep] = useState<{ id: number; op: Op } | null>(null);
  const [reason, setReason] = useState("");
  const [notSeen, setNotSeen] = useState<ReadonlySet<number>>(new Set());
  const inFlight = useRef(false);
  const subs = useRef(new Map<number, () => void>());

  const load = useCallback(async () => {
    const result = await call(() => client.listHeld({}));
    if (!result.ok) return setListError(result.error);
    setListError(null);
    setRows(result.value);
  }, [client]);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    const open = subs.current;
    return () => {
      open.forEach((close) => close());
      open.clear();
    };
  }, []);

  function close(id: number) {
    subs.current.get(id)?.();
    subs.current.delete(id);
  }

  function watch(id: number) {
    if (subs.current.has(id)) return;
    const stop = client.subscribe(id, (ev) => {
      setRows((rs) => rs && rs.map((r) => (r.id === ev.id ? { ...r, state: ev.state, version: ev.version } : r)));
      if (ev.state === "POSTED" || ev.state === "DROPPED") close(id);
    });
    subs.current.set(id, stop);
  }

  async function run(attempt: Attempt) {
    if (inFlight.current) return;
    inFlight.current = true;
    setStatus({ phase: "loading" });
    const { op, id, version: expected_version, key } = attempt;
    const header = { "Idempotency-Key": key, "X-Source": "ui" as const };
    const path = { id };
    const result =
      op === "resend"
        ? await call(() => client.resend({ path, header, body: { expected_version } }))
        : op === "mark_sent"
          ? await call(() => client.markSent({ path, header, body: { expected_version, seen_in_group: true } }))
          : await call(() => client.drop({ path, header, body: { expected_version, reason: attempt.reason } }));
    inFlight.current = false;
    setStatus(result.ok ? { phase: "idle" } : { phase: "error", error: result.error, attempt });
    await load();
    if (result.ok && op !== "drop") watch(id);
  }

  function submit(op: Op, row: ShownRow, why = "") {
    setStep(null);
    setReason("");
    void run({ op, id: row.id, version: row.version, reason: why, key: crypto.randomUUID() });
  }

  function open(id: number, op: Op) {
    setReason("");
    setStep({ id, op });
  }

  function seenNo(id: number) {
    setStep(null);
    setNotSeen((s) => new Set(s).add(id));
  }

  const busy = status.phase === "loading";

  function stepFor(row: ShownRow) {
    if (step?.id !== row.id) return null;
    const cancel = (
      <button disabled={busy} onClick={() => setStep(null)}>
        Cancel
      </button>
    );
    switch (step.op) {
      case "resend":
        return (
          <div className="inline">
            <p>Resend may duplicate the message in the LKS group.</p>
            <div className="actions">
              <button className="primary" disabled={busy} onClick={() => submit("resend", row)}>
                Resend anyway
              </button>
              {cancel}
            </div>
          </div>
        );
      case "mark_sent":
        return (
          <div className="inline">
            <p>Seen in the LKS group?</p>
            <div className="actions">
              <button className="primary" disabled={busy} onClick={() => submit("mark_sent", row)}>
                Yes
              </button>
              <button disabled={busy} onClick={() => seenNo(row.id)}>
                No
              </button>
            </div>
          </div>
        );
      case "drop":
        return (
          <div className="inline">
            <label>
              Reason
              <input type="text" value={reason} onChange={(e) => setReason(e.target.value)} />
            </label>
            <div className="actions">
              <button
                className="primary"
                disabled={busy || reason.trim() === ""}
                onClick={() => submit("drop", row, reason.trim())}
              >
                Drop post
              </button>
              {cancel}
            </div>
          </div>
        );
    }
  }

  return (
    <div>
      <article className="panel">
        <p className="eyebrow">Booking posts</p>
        <h2>Held posts</h2>
        {rows === null && listError === null && <p role="status">Loading…</p>}
        {listError && <ErrorState error={listError} onRetry={() => void load()} />}
        {rows !== null && rows.length === 0 && <p className="empty">No held booking posts</p>}
        {rows?.map((row) => (
          <div className="row" role="group" aria-label={`Booking post ${row.id}`} key={row.id}>
            <div>
              <strong>#{row.id}</strong> <span className={row.state === "ACKED" ? "badge" : "badge amber"}>{row.state}</span>
              <p className="help">
                Age {row.age_s} s · {row.auto_attempts} auto · {row.manual_resends} manual
                {row.last_reason !== null && ` · ${row.last_reason}`}
              </p>
              {stepFor(row)}
            </div>
            <div className="actions">
              {row.actions
                .filter((a) => !(a === "mark_sent" && notSeen.has(row.id)))
                .map((a) => (
                  <button key={a} disabled={busy} onClick={() => open(row.id, a)}>
                    {LABELS[a]}
                  </button>
                ))}
            </div>
          </div>
        ))}
      </article>
      {status.phase === "loading" && <p role="status">Working…</p>}
      {status.phase === "error" && <ErrorState error={status.error} onRetry={() => void run(status.attempt)} />}
    </div>
  );
}

import { useId, useRef, useState } from "react";
import {
  EOD_KINDS,
  EOD_KIND_LABELS,
  callEod,
  kolkataToday,
  type EodError,
  type EodResult,
  type RunEod,
} from "./eod";

export type TodayEodCheckProps = {
  runEod: RunEod;
  /** Default business date (YYYY-MM-DD); falls back to today in Asia/Kolkata. */
  today?: string;
};

type View =
  | { state: "idle" }
  | { state: "running" }
  | { state: "in_progress" }
  | { state: "done"; result: EodResult }
  | { state: "error"; error: EodError };

function errorText(error: EodError): string {
  switch (error.kind) {
    case "VALIDATION":
      return error.message;
    case "PROBLEM":
      return `Check failed: ${error.code}${error.detail ? ` · ${error.detail}` : ""} (trace ${error.trace_id})`;
    case "NETWORK":
      return "Could not reach the server.";
    case "RESULT_SHAPE":
      return "The server's answer could not be read.";
    case "UNEXPECTED_RESPONSE":
      return `Unexpected answer from the server (status ${error.status}).`;
  }
}

/** End-of-day check panel (FR-28): one file, one day, findings exactly as the server returns them. */
export function TodayEodCheck({ runEod, today }: TodayEodCheckProps) {
  const [date, setDate] = useState(() => today ?? kolkataToday());
  const [file, setFile] = useState<File | null>(null);
  const [view, setView] = useState<View>({ state: "idle" });
  // Kept across a failed submit so Retry replays it; cleared when the date or file changes.
  const key = useRef<string | null>(null);
  const inFlight = useRef(false);
  const ids = useId();
  const fileHelpId = `${ids}-file-help`;
  const fileErrorId = `${ids}-file-error`;

  const running = view.state === "running";
  const tooLarge = view.state === "error" && view.error.kind === "VALIDATION";

  async function submit() {
    if (inFlight.current || !file || !date) return;
    inFlight.current = true;
    const idempotencyKey = key.current ?? crypto.randomUUID();
    key.current = idempotencyKey;
    setView({ state: "running" });
    const outcome = await callEod(runEod, { date, file, idempotencyKey });
    inFlight.current = false;
    if (!outcome.ok) {
      setView({ state: "error", error: outcome.error });
      return;
    }
    key.current = null;
    setView(
      outcome.value.state === "DONE" ? { state: "done", result: outcome.value.result } : { state: "in_progress" },
    );
  }

  const describedBy = [file ? fileHelpId : "", tooLarge ? fileErrorId : ""].filter(Boolean).join(" ");

  return (
    <article className="panel">
      <h2>End-of-day check</h2>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <div className="formgrid">
          <label>
            Business date
            <input
              type="date"
              value={date}
              onChange={(e) => {
                key.current = null;
                setDate(e.target.value);
              }}
            />
          </label>
          <label>
            Day file
            <input
              type="file"
              aria-invalid={tooLarge}
              aria-describedby={describedBy || undefined}
              onChange={(e) => {
                key.current = null;
                setFile(e.target.files?.[0] ?? null);
                if (tooLarge) setView({ state: "idle" });
              }}
            />
          </label>
        </div>
        {file && (
          <p className="help" id={fileHelpId}>
            {file.name}
          </p>
        )}
        <div className="actions">
          <button type="submit" className="primary" disabled={running || !file || !date}>
            Run check
          </button>
        </div>
      </form>

      {running && (
        <p className="help" role="status">
          Checking…
        </p>
      )}
      {view.state === "in_progress" && (
        <p className="notice" role="status">
          Check in progress
        </p>
      )}
      {view.state === "error" && (
        <div className="notice" role="alert" id={tooLarge ? fileErrorId : undefined}>
          <p>{errorText(view.error)}</p>
          {!tooLarge && (
            <div className="actions">
              <button type="button" onClick={() => void submit()}>
                Retry
              </button>
            </div>
          )}
        </div>
      )}
      {view.state === "done" && <Findings result={view.result} />}
    </article>
  );
}

function Findings({ result }: { result: EodResult }) {
  const groups = EOD_KINDS.map((kind) => ({
    kind,
    items: result.mismatches.filter((m) => m.kind === kind),
  }));
  return (
    <>
      <div>
        {groups.map(({ kind, items }) => (
          <div className="row" key={kind}>
            <span data-testid="eod-count-label">{EOD_KIND_LABELS[kind]}</span>
            <strong data-testid={`eod-count-${kind}`}>{items.length}</strong>
          </div>
        ))}
      </div>
      {result.mismatches.length === 0 ? (
        <p className="empty">No differences for {result.date}</p>
      ) : (
        groups
          .filter((g) => g.items.length > 0)
          .map(({ kind, items }) => (
            <section key={kind} data-testid="eod-group">
              <h3>{EOD_KIND_LABELS[kind]}</h3>
              {items.map((item, i) => (
                <div className="row" key={i} data-testid="eod-finding">
                  <span data-testid="eod-detail">{item.detail}</span>
                  <span className="badge amber">{EOD_KIND_LABELS[kind]}</span>
                </div>
              ))}
            </section>
          ))
      )}
    </>
  );
}

export default TodayEodCheck;

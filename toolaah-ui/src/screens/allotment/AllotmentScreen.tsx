import { useId, useRef, useState, type ChangeEvent, type FormEvent } from "react";
import {
  XLSX_CONTENT_TYPE,
  callAllotment,
  callDocFile,
  checkUpload,
  newIdempotencyKey,
  validateRunForm,
  type AllotmentApi,
  type AllotmentError,
  type AllotmentOutcome,
  type Id,
  type PartyFile,
  type Plan,
  type RunAllotmentBody,
  type RunForm,
  type RunFormErrors,
} from "./allotment";

export type AllotmentScreenProps = { api: AllotmentApi; files: PartyFile[] };

type Status =
  | { kind: "idle" }
  | { kind: "loading" }
  | { kind: "job"; id: Id }
  | { kind: "in_progress" }
  | { kind: "error"; error: AllotmentError };

type Attempt = { kind: "run"; body: RunAllotmentBody; key: string } | { kind: "upload"; file: File; key: string };

const sameBody = (a: RunAllotmentBody, b: RunAllotmentBody) =>
  a.date === b.date && a.party === b.party && a.peti === b.peti;

function errorTitle(error: AllotmentError, failed = "Allotment failed"): string {
  switch (error.kind) {
    case "PROBLEM":
      return `${failed}: ${error.code}`;
    case "NETWORK":
      return "Could not reach the server.";
    case "PLAN_SHAPE":
      return "The server sent a plan this screen cannot read.";
    case "UNEXPECTED_RESPONSE":
      return `Unexpected answer from the server (status ${error.status}).`;
    case "VALIDATION":
      return error.message;
  }
}

function ErrorDetail({ error }: { error: AllotmentError }) {
  if (error.kind !== "PROBLEM") return null;
  return (
    <>
      {error.detail && <p>{error.detail}</p>}
      {error.fields.map((f, i) => (
        <p key={i}>
          {f.path}: {f.rule}
        </p>
      ))}
      <p className="help">Trace {error.trace_id}</p>
    </>
  );
}

function saveBlob(blob: Blob, name: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  URL.revokeObjectURL(url);
}

export function AllotmentScreen({ api, files }: AllotmentScreenProps) {
  const ids = useId();
  const [form, setForm] = useState<RunForm>({ date: "", party: "", peti: "" });
  const [formErrors, setFormErrors] = useState<RunFormErrors>({});
  const [uploadError, setUploadError] = useState<string | null>(null);
  const [plan, setPlan] = useState<Plan | null>(null);
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  const [fileErrors, setFileErrors] = useState<Record<number, AllotmentError>>({});
  const inFlight = useRef(false);
  const failed = useRef<Attempt | null>(null);

  async function send(attempt: Attempt) {
    if (inFlight.current) return;
    inFlight.current = true;
    setStatus({ kind: "loading" });
    const headers = { "Idempotency-Key": attempt.key, "X-Source": "ui" as const };
    const outcome: AllotmentOutcome = await callAllotment(() =>
      attempt.kind === "run"
        ? api.runAllotment({ body: attempt.body, headers })
        : api.uploadManualAllotment({ body: attempt.file, contentType: XLSX_CONTENT_TYPE, headers }),
    );
    inFlight.current = false;
    if (!outcome.ok) {
      failed.current = attempt;
      setStatus({ kind: "error", error: outcome.error });
      return;
    }
    failed.current = null;
    if (outcome.kind === "plan") {
      setPlan(outcome.plan);
      setStatus({ kind: "idle" });
    } else if (outcome.kind === "job") {
      setStatus({ kind: "job", id: outcome.job_id });
    } else {
      setStatus({ kind: "in_progress" });
    }
  }

  function onSubmit(e: FormEvent) {
    e.preventDefault();
    if (inFlight.current) return;
    const checked = validateRunForm(form);
    if (!checked.ok) {
      setFormErrors(checked.errors);
      return;
    }
    setFormErrors({});
    const last = failed.current;
    // Resubmitting the same failed body is a retry and keeps its key.
    const key = last?.kind === "run" && sameBody(last.body, checked.body) ? last.key : newIdempotencyKey();
    void send({ kind: "run", body: checked.body, key });
  }

  function onPick(e: ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file || inFlight.current) return;
    const refused = checkUpload(file);
    if (refused) {
      setUploadError(errorTitle(refused));
      return;
    }
    setUploadError(null);
    void send({ kind: "upload", file, key: newIdempotencyKey() });
  }

  function retry() {
    if (failed.current) void send(failed.current);
  }

  async function download(index: number, file: PartyFile) {
    const outcome = await callDocFile(() => api.getDocFile({ path: { id: file.doc_id, n: file.version } }));
    setFileErrors((prev) => {
      const next = { ...prev };
      if (outcome.ok) delete next[index];
      else next[index] = outcome.error;
      return next;
    });
    if (outcome.ok) saveBlob(outcome.blob, `${file.party_name}-doc${file.doc_id}-v${file.version}.xlsx`);
  }

  const busy = status.kind === "loading";
  const field = (name: keyof RunForm, label: string, type: string) => {
    const errId = `${ids}-${name}-err`;
    const error = formErrors[name];
    return (
      <div>
        <label>
          {label}
          <input
            type={type}
            value={form[name]}
            aria-invalid={error ? true : undefined}
            aria-describedby={error ? errId : undefined}
            onChange={(e) => setForm({ ...form, [name]: e.target.value })}
          />
        </label>
        {error && (
          <p className="help" id={errId}>
            {error}
          </p>
        )}
      </div>
    );
  };
  const uploadErrId = `${ids}-upload-err`;

  return (
    <>
      <article className="panel">
        <h2>Run allotment</h2>
        <form onSubmit={onSubmit} noValidate>
          <div className="formgrid">
            {field("date", "Date", "date")}
            {field("party", "Party id", "text")}
            {field("peti", "Peti", "text")}
          </div>
          <div className="actions">
            <button className="primary" type="submit" disabled={busy}>
              Run allotment
            </button>
          </div>
        </form>
        <label>
          Path B sheet (.xlsx)
          <input
            type="file"
            accept=".xlsx"
            disabled={busy}
            aria-invalid={uploadError ? true : undefined}
            aria-describedby={uploadError ? uploadErrId : undefined}
            onChange={onPick}
          />
        </label>
        {uploadError && (
          <p className="help" id={uploadErrId}>
            {uploadError}
          </p>
        )}
        <p className="help">The server checks every bar in the sheet. Valid bars are kept as a pinned allotment.</p>
      </article>

      <article className="panel">
        <h2>Allotment plan</h2>
        {status.kind === "loading" && <div className="notice">Running allotment…</div>}
        {status.kind === "job" && <div className="notice">{`Allotment running · job ${status.id}`}</div>}
        {status.kind === "in_progress" && <div className="notice">Allotment already running</div>}
        {status.kind === "error" && (
          <div className="notice" role="alert">
            <strong>{errorTitle(status.error)}</strong>
            <ErrorDetail error={status.error} />
            <div className="actions">
              <button type="button" onClick={retry}>
                Retry
              </button>
            </div>
          </div>
        )}
        {plan === null ? (
          status.kind === "idle" && <p className="empty">No plan yet. Run an allotment or upload a Path B sheet.</p>
        ) : plan.lines.length === 0 ? (
          <p className="empty">The plan has no bars.</p>
        ) : (
          <div role="list" aria-label="Allotment plan">
            {plan.lines.map((line, i) => (
              <div className="row" role="listitem" key={i}>
                <div>
                  <strong>{`Bar ${line.bar_id}`}</strong>
                  <br />
                  <small>{`Trade ${line.trade_id}`}</small>
                </div>
                {line.pinned && <span className="badge">Pinned</span>}
              </div>
            ))}
          </div>
        )}
      </article>

      <article className="panel">
        <h2>Party files</h2>
        {files.length === 0 ? (
          <p className="empty">No party files yet.</p>
        ) : (
          <div role="list" aria-label="Party files">
            {files.map((file, i) => (
              <div className="row" role="listitem" key={i}>
                <div>
                  <strong>{file.party_name}</strong>
                  <br />
                  <small>{`Document ${file.doc_id} · version ${file.version}`}</small>
                  {fileErrors[i] && (
                    <p className="help" role="alert">
                      {errorTitle(fileErrors[i], "Download failed")}
                    </p>
                  )}
                </div>
                {file.state === "awaiting_yes" ? (
                  <span className="badge amber">Waiting for yes in the group; not sent</span>
                ) : (
                  <span className="badge">Sent</span>
                )}
                <button type="button" onClick={() => void download(i, file)}>
                  {`Download ${file.party_name} file`}
                </button>
              </div>
            ))}
          </div>
        )}
      </article>
    </>
  );
}

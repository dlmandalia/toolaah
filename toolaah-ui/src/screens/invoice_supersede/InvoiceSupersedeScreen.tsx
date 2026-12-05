import { useEffect, useRef, useState } from "react";
import { BIND_TOKEN_STALE, call, errorMessage, type SupersedeError } from "./errors";
import type { BindPrompt, Confirmed, InvoiceSupersedeClient, UiActor } from "./port";

/** An invoice id and the version the confirm CAS expects. */
export interface InvoiceRef {
  id: number;
  version: number;
}

export interface InvoiceSupersedeScreenProps {
  client: InvoiceSupersedeClient;
  oldInvoice: InvoiceRef;
  newInvoice: InvoiceRef;
  /** The declared user name and device id, sent as the FR-2 actor. */
  user: string;
  deviceId: string;
}

type Prompt = { phase: "loading" } | { phase: "ready"; prompt: BindPrompt } | { phase: "error"; error: SupersedeError };

type Status =
  | { phase: "idle" }
  | { phase: "loading" }
  | { phase: "done"; result: Confirmed }
  | { phase: "error"; error: SupersedeError };

function readPrompt(data: unknown): BindPrompt | null {
  const d = data as Partial<BindPrompt> | null;
  return d && typeof d.token === "string" && d.token !== "" && typeof d.prompt === "string"
    ? { token: d.token, prompt: d.prompt }
    : null;
}

function readConfirmed(data: unknown): Confirmed | null {
  const d = data as Partial<Confirmed> | null;
  return d && d.old === "SUPERSEDED" && d.new === "CURRENT" ? (d as Confirmed) : null;
}

function isStale(error: SupersedeError): boolean {
  return error.kind === "PROBLEM" && error.problem.code_num === BIND_TOKEN_STALE;
}

function ErrorState({ error }: { error: SupersedeError }) {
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
    </div>
  );
}

/**
 * The FR-156 prompt `Inv N replaces M?` and its Supersede button. The prompt never binds: only a
 * clerk's click sends the confirm, with the prompt's token, the exact old/new pair, the expected
 * versions and the actor. A 2023 stale token is shown and never retried.
 */
export function InvoiceSupersedeScreen({ client, oldInvoice, newInvoice, user, deviceId }: InvoiceSupersedeScreenProps) {
  const [prompt, setPrompt] = useState<Prompt>({ phase: "loading" });
  const [status, setStatus] = useState<Status>({ phase: "idle" });
  const inFlight = useRef(false);
  const actor: UiActor = { user, device_id: deviceId };

  useEffect(() => {
    let live = true;
    setPrompt({ phase: "loading" });
    void call(
      () =>
        client.createInvoiceBindPrompt({
          path: { id: newInvoice.id },
          header: { "Idempotency-Key": crypto.randomUUID(), "X-Source": "ui" },
          body: { old_invoice_id: oldInvoice.id, actor: { user, device_id: deviceId } },
        }),
      readPrompt,
    ).then((r) => {
      if (live) setPrompt(r.ok ? { phase: "ready", prompt: r.value } : { phase: "error", error: r.error });
    });
    return () => {
      live = false;
    };
  }, [client, oldInvoice.id, newInvoice.id, user, deviceId]);

  async function supersede(token: string) {
    if (inFlight.current) return;
    inFlight.current = true;
    setStatus({ phase: "loading" });
    const result = await call(
      () =>
        client.confirmInvoiceSupersede({
          header: { "Idempotency-Key": crypto.randomUUID(), "X-Source": "ui" },
          body: {
            old_invoice_id: oldInvoice.id,
            new_invoice_id: newInvoice.id,
            bind_token: token,
            expected_versions: { old: oldInvoice.version, new: newInvoice.version },
            actor,
          },
        }),
      readConfirmed,
    );
    inFlight.current = false;
    setStatus(result.ok ? { phase: "done", result: result.value } : { phase: "error", error: result.error });
  }

  const stale = status.phase === "error" && isStale(status.error);
  const busy = status.phase === "loading";

  return (
    <div>
      <article className="panel">
        <p className="eyebrow">Invoice {newInvoice.id}</p>
        {prompt.phase === "loading" && <p className="help">Loading prompt…</p>}
        {prompt.phase === "error" && <ErrorState error={prompt.error} />}
        {prompt.phase === "ready" && (
          <>
            <h2>{prompt.prompt.prompt}</h2>
            <p className="help">
              Supersede invoice {oldInvoice.id} (v{oldInvoice.version}) with invoice {newInvoice.id} (v{newInvoice.version})
            </p>
            {status.phase !== "done" && (
              <div className="actions">
                <button className="primary" disabled={busy || stale} onClick={() => void supersede(prompt.prompt.token)}>
                  Supersede
                </button>
              </div>
            )}
          </>
        )}
      </article>
      {busy && <p role="status">Working…</p>}
      {status.phase === "done" && (
        <p role="status">
          <strong>
            Invoice {oldInvoice.id} → invoice {newInvoice.id}
          </strong>{" "}
          <span className="badge">Superseded</span>
          {status.result.adjust_id !== undefined && <span className="help"> · adjustment {status.result.adjust_id}</span>}
        </p>
      )}
      {status.phase === "error" && <ErrorState error={status.error} />}
    </div>
  );
}

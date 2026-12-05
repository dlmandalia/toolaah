import { useEffect, useRef, useState } from "react";
import { call, errorMessage, type EscalateError } from "./errors";
import type { AskState, Banner, BannerPage, Escalated, QueryEscalateClient } from "./port";

export interface QueryEscalateScreenProps {
  client: QueryEscalateClient;
  ask: { id: number; state: AskState };
  /** The declared user name and device id, sent as the FR-2 actor. */
  user: string;
  deviceId: string;
}

type Status =
  | { phase: "idle" }
  | { phase: "loading" }
  | { phase: "done"; result: Escalated }
  | { phase: "error"; error: EscalateError };

type Banners = { phase: "loading" } | { phase: "ready"; items: Banner[]; next?: string } | { phase: "error"; error: EscalateError };

/** 04-lld/00-error-codes-2.md 2021 `QUERY_ESCALATE_STATE`: the ask is no longer OPEN. */
const QUERY_ESCALATE_STATE = 2021;

function readEscalated(data: unknown): Escalated | null {
  const d = data as Partial<Escalated> | null;
  return d && d.ask === "ESCALATED" && typeof d.banner_id === "number" && typeof d.outbox_id === "number"
    ? (d as Escalated)
    : null;
}

function readPage(data: unknown): BannerPage | null {
  const d = data as Partial<BannerPage> | null;
  if (!d || !Array.isArray(d.items)) return null;
  const ok = d.items.every((b) => typeof b?.ask_id === "number" && typeof b.at === "string" && typeof b.actor === "string");
  return ok ? { items: d.items, next_cursor: typeof d.next_cursor === "string" ? d.next_cursor : undefined } : null;
}

function ErrorState({ error }: { error: EscalateError }) {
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
 * The Escalate button for an open query (R5: button or WA tap only) and the banner list from
 * `GET /v1/banners`, the guaranteed channel (R3). The list draws the same whatever the WhatsApp
 * outcome. This kind has no control to send the WhatsApp message again (R3-3).
 */
export function QueryEscalateScreen({ client, ask, user, deviceId }: QueryEscalateScreenProps) {
  const [status, setStatus] = useState<Status>({ phase: "idle" });
  const [banners, setBanners] = useState<Banners>({ phase: "loading" });
  const [reload, setReload] = useState(0);
  const inFlight = useRef(false);

  useEffect(() => {
    let live = true;
    void call(() => client.listBanners({}), readPage).then((r) => {
      if (!live) return;
      setBanners(r.ok ? { phase: "ready", items: r.value.items, next: r.value.next_cursor } : { phase: "error", error: r.error });
    });
    return () => {
      live = false;
    };
  }, [client, reload]);

  async function more(cursor: string, items: Banner[]) {
    const r = await call(() => client.listBanners({ cursor }), readPage);
    setBanners(r.ok ? { phase: "ready", items: [...items, ...r.value.items], next: r.value.next_cursor } : { phase: "error", error: r.error });
  }

  async function escalate() {
    if (inFlight.current) return;
    inFlight.current = true;
    setStatus({ phase: "loading" });
    const result = await call(
      () =>
        client.escalateAsk({
          path: { id: ask.id },
          header: { "Idempotency-Key": crypto.randomUUID(), "X-Source": "ui" },
          body: { actor: { user, device_id: deviceId } },
        }),
      readEscalated,
    );
    inFlight.current = false;
    if (!result.ok) return setStatus({ phase: "error", error: result.error });
    setStatus({ phase: "done", result: result.value });
    setReload((n) => n + 1);
  }

  const notOpen =
    status.phase === "error" && status.error.kind === "PROBLEM" && status.error.problem.code_num === QUERY_ESCALATE_STATE;
  const canEscalate = ask.state === "OPEN" && status.phase !== "done" && !notOpen;

  return (
    <div>
      <article className="panel">
        <div className="row">
          <div>
            <p className="eyebrow">Query</p>
            <h2>Query {ask.id}</h2>
          </div>
          <span className={ask.state === "OPEN" ? "badge amber" : "badge"}>{ask.state}</span>
        </div>
        {canEscalate && (
          <div className="actions">
            <button className="primary" disabled={status.phase === "loading"} onClick={() => void escalate()}>
              Escalate
            </button>
          </div>
        )}
      </article>
      {status.phase === "loading" && <p role="status">Working…</p>}
      {status.phase === "done" && (
        <p role="status">
          <strong>Escalated to Dipen</strong> <span className="badge">Banner {status.result.banner_id}</span>
        </p>
      )}
      {status.phase === "error" && <ErrorState error={status.error} />}

      <article className="panel">
        <h3>Banners</h3>
        {banners.phase === "loading" && <p className="help">Loading banners…</p>}
        {banners.phase === "error" && <ErrorState error={banners.error} />}
        {banners.phase === "ready" &&
          (banners.items.length === 0 ? (
            <p className="empty">No banners</p>
          ) : (
            <ul>
              {banners.items.map((b) => (
                <li key={b.ask_id}>
                  <strong>Query {b.ask_id}</strong> escalated by {b.actor} <span className="help">{b.at}</span>
                </li>
              ))}
            </ul>
          ))}
        {banners.phase === "ready" && banners.next !== undefined && (
          <div className="actions">
            <button onClick={() => void more(banners.next as string, banners.items)}>More banners</button>
          </div>
        )}
      </article>
    </div>
  );
}

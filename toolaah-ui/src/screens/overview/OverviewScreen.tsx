import { useEffect, useState } from "react";
import { formatMoney } from "../../lib";
import type { DestinationId } from "../../shell/destinations";
import { callOverview, type OverviewError, type OverviewPort } from "./call";
import { counted, deskDate } from "./format";
import type { Attention, Overview, Position } from "./parse";

type State = { phase: "loading" } | { phase: "ready"; overview: Overview } | { phase: "error"; error: OverviewError };

export type OverviewScreenProps = {
  port: OverviewPort;
  /** Switches the Shell to a destination, as the prototype's go(p). */
  go: (id: DestinationId) => void;
  /** The Shell's clock; gives the Daily desk business date. */
  now: () => Date;
};

function errorMessage(error: OverviewError): string {
  switch (error.kind) {
    case "PROBLEM":
      return `The overview could not be loaded (${error.code}).`;
    case "NETWORK":
      return "The overview could not be reached.";
    case "RESULT_SHAPE":
      return "The overview answer was not in the expected shape.";
    case "UNEXPECTED_RESPONSE":
      return `The overview gave an unexpected answer (status ${error.status}).`;
  }
}

function Card({ label, value, note }: { label: string; value: string; note: string }) {
  return (
    <article className="panel">
      <div className="eyebrow">{label}</div>
      <div className="stat">{value}</div>
      <small>{note}</small>
    </article>
  );
}

function positionCard(label: string, p: Position) {
  const u = p.unit_code;
  return (
    <Card
      label={label}
      value={`${p.remaining_nominal} ${u}`}
      note={`Sales ${p.sales_nominal}${u} · purchases ${p.purchases_nominal}${u}`}
    />
  );
}

function Row({ title, note, action, onClick }: { title: string; note: string; action: string; onClick: () => void }) {
  return (
    <div className="row">
      <div>
        <strong>{title}</strong>
        <br />
        <small>{note}</small>
      </div>
      <div>
        <button type="button" onClick={onClick}>
          {action}
        </button>
      </div>
    </div>
  );
}

function attentionRow(a: Attention, i: number, go: (id: DestinationId) => void) {
  switch (a.kind) {
    case "rate_pending":
      return (
        <Row
          key={i}
          title={`${counted(a.booking_count, "booking awaits", "bookings await")} Reference Rate`}
          note="Premium agreed; pricing still pending"
          action="Fix rates"
          onClick={() => go("reference-rate-pending")}
        />
      );
    case "delivery_ready":
      return (
        <Row
          key={i}
          title={`${a.delivery_ref} · Ready for allocation`}
          note={`${a.party_name} · ${a.detail}`}
          action="Prepare delivery"
          onClick={() => go("deliveries")}
        />
      );
    case "stock_import":
      return (
        <Row
          key={i}
          title={`${counted(a.import_count, "stock import needs", "stock imports need")} review`}
          note={a.detail}
          action="Review import"
          onClick={() => go("stock")}
        />
      );
  }
}

/** The prototype's Overview: position cards, "Needs your attention" and "Daily desk", on live reads. */
export function OverviewScreen({ port, go, now }: OverviewScreenProps) {
  const [attempt, setAttempt] = useState(0);
  const [state, setState] = useState<State>({ phase: "loading" });

  useEffect(() => {
    let cancelled = false;
    void callOverview(port).then((res) => {
      if (cancelled) return;
      setState(res.ok ? { phase: "ready", overview: res.overview } : { phase: "error", error: res.error });
    });
    return () => {
      cancelled = true;
    };
  }, [port, attempt]);

  function retry() {
    setState({ phase: "loading" });
    setAttempt((n) => n + 1);
  }

  if (state.phase === "loading") {
    return (
      <article className="panel">
        <p role="status" className="muted">
          Loading overview
        </p>
      </article>
    );
  }
  if (state.phase === "error") {
    return (
      <article className="panel">
        <div role="alert" className="notice">
          <p>{errorMessage(state.error)}</p>
          <div className="actions">
            <button type="button" className="primary" onClick={retry}>
              Retry
            </button>
          </div>
        </div>
      </article>
    );
  }

  const { gold, silver, desk, attention } = state.overview;
  const date = deskDate(now());
  return (
    <>
      <div className="grid">
        {positionCard("Gold remaining nominal", gold)}
        {positionCard("Silver remaining nominal", silver)}
        <Card
          label="Awaiting client receipt"
          value={String(desk.awaiting_receipt_count)}
          note="Selected is distinct from delivered"
        />
      </div>
      <div className="two">
        <article className="panel">
          <h2>Needs your attention</h2>
          {attention.map((a, i) => attentionRow(a, i, go))}
        </article>
        <article className="panel">
          <h2>Daily desk</h2>
          <p className="stat">
            {date.day} <small>{date.month}</small>
          </p>
          <p>{`${desk.sales_count} sales · ${desk.purchases_count} purchases`}</p>
          <p>{`Manual receipts: ${formatMoney(desk.manual_receipts_paise)}`}</p>
          <button type="button" onClick={() => go("today")}>
            Open today
          </button>
        </article>
      </div>
    </>
  );
}

export default OverviewScreen;

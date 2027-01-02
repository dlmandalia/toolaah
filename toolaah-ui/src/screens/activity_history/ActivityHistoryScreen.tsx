import type { ScreenProps } from "../../shell";
import { deliveryView } from "../deliveries/state";
import { ReadStatus, useReads } from "../desk/reads";
import { useSession } from "../desk/session";
import { parseActivityHistory, type DeliveryHistory } from "./parse";

function HistoryPanel({ h, go }: { h: DeliveryHistory; go: ScreenProps["go"] }) {
  const d = h.delivery;
  const view = deliveryView(d, useSession().flags);
  const ref = d.delivery_ref;
  return (
    <article className="panel">
      <h2>Domain activity · SCR-22</h2>
      <p>{`${ref} · ${d.party_name}`}</p>
      <p className="help">
        Audit records identify the actor and API key ID when applicable. Displayed records are illustrative; secrets
        are never included.
      </p>
      <ol className="steps">
        {h.audit.map((a, i) => (
          <li key={i}>{`${a.ref} · ${a.action} · ${a.actor} · source ${a.source} · request ${a.request_id}`}</li>
        ))}
        <li>{`${ref} · stock allocation · ${view.reserved ? `bar ${d.bar_ref} reserved` : "no active reservation"} · source UI`}</li>
        <li>{`${ref} · payment release decision · ${view.approved ? "recorded with reason" : "not recorded"}`}</li>
        <li>{`${ref} · DO / pro forma · ${view.issued ? "issued versions retained" : "not issued"}`}</li>
        <li>
          {`${ref} · goods receipt · ${view.received ? "confirmed once · weight follows actual details and treatment" : "not confirmed"}`}
        </li>
      </ol>
      <button type="button" onClick={() => go("deliveries")}>
        Open delivery record
      </button>
    </article>
  );
}

/**
 * The prototype's Activity history: Domain activity (SCR-22) per delivery of `GET /v1/pending`, with its
 * `audit` records from `GET /v1/events` and the steps worded from the session flags.
 */
export function ActivityHistoryScreen({ go }: ScreenProps) {
  const reads = useReads("pending", "events");
  if (reads.phase !== "ready") return <ReadStatus what="activity history" reads={reads} />;
  const parsed = parseActivityHistory(reads.items.pending, reads.items.events);
  if (!parsed.ok) {
    return <ReadStatus what="activity history" reads={{ phase: "error", error: parsed.error, retry: reads.retry }} />;
  }
  return (
    <>
      {parsed.value.map((h, i) => (
        <HistoryPanel key={i} h={h} go={go} />
      ))}
    </>
  );
}

export default ActivityHistoryScreen;

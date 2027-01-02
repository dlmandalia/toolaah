import { useState } from "react";
import { formatMoney } from "../../lib";
import type { ScreenProps } from "../../shell";
import { BusinessDate } from "../desk/BusinessDate";
import { businessDate, shortTime } from "../desk/format";
import { ReadStatus, useReads } from "../desk/reads";
import { parseActivities, type Activity } from "./parse";

function ActivityRow({ a }: { a: Activity }) {
  return (
    <div className="row">
      <div>
        {`${shortTime(a.at)} · ${a.title}`}
        <br />
        <small>{a.detail}</small>
      </div>
      <div>
        {"badge" in a.value ? (
          <span className={a.value.amber ? "badge amber" : "badge"}>{a.value.badge}</span>
        ) : (
          formatMoney(a.value.amount_paise)
        )}
      </div>
    </div>
  );
}

/** The prototype's Today: business date, the day's activity and "Open delivery dashboard", on `GET /v1/events`. */
export function TodayScreen({ go, now }: ScreenProps) {
  const reads = useReads("events");
  const [date, setDate] = useState(() => businessDate(now()));
  if (reads.phase !== "ready") return <ReadStatus what="activity" reads={reads} />;
  const parsed = parseActivities(reads.items.events);
  if (!parsed.ok) return <ReadStatus what="activity" reads={{ phase: "error", error: parsed.error, retry: reads.retry }} />;
  return (
    <>
      <BusinessDate now={now} value={date} onChange={setDate} />
      <article className="panel">
        <h2>Activity · selected business date</h2>
        {parsed.value
          .filter((a) => a.business_date === date)
          .map((a, i) => (
            <ActivityRow key={i} a={a} />
          ))}
      </article>
      <button type="button" onClick={() => go("deliveries")}>
        Open delivery dashboard
      </button>
    </>
  );
}

export default TodayScreen;

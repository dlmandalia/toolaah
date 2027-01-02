import type { FormEvent } from "react";
import { useToast } from "../../components";
import { formatMoney } from "../../lib";
import type { ScreenProps } from "../../shell";
import { businessDate, shortDate, shortTime } from "../desk/format";
import { ReadStatus, useReads } from "../desk/reads";
import { parseReceivedDue, type MoneyEntry } from "./parse";

/** The form's amount, remaining and as-of defaults: fixed defaults that name no record (as the prototype). */
const AMOUNT = "1200000";
const REMAINING = "1638000";
const AS_OF = "2026-11-07T13:15";

const LABEL = { remaining: "Manual remaining", customer_receipt: "Customer receipt", supplier_payment: "Supplier payment" };

/** `7 Nov · 13:15` in Asia/Kolkata. */
function when(at: string): string {
  return `${shortDate(businessDate(new Date(at)))} · ${shortTime(at)}`;
}

/** A history line; a remaining amount leads with its time in bold, as the prototype. */
function Entry({ e }: { e: MoneyEntry }) {
  const text = `${LABEL[e.entry_type]} ${formatMoney(e.amount_paise)}`;
  return e.entry_type === "remaining" ? (
    <p>
      <strong>{when(e.at)}</strong>
      <br />
      {text}
    </p>
  ) : (
    <p>
      {when(e.at)}
      <br />
      {text}
    </p>
  );
}

/**
 * The prototype's Received & Due: Manual entry (SCR-16) and Recorded history. Payments are outside v1, so the
 * form only shows the prototype's toast; no entry is created or sent.
 */
export function ReceivedDueScreen(_: ScreenProps) {
  const reads = useReads("status", "events");
  const toast = useToast();
  if (reads.phase !== "ready") return <ReadStatus what="received and due entries" reads={reads} />;
  const parsed = parseReceivedDue(reads.items.status, reads.items.events);
  if (!parsed.ok) {
    return <ReadStatus what="received and due entries" reads={{ phase: "error", error: parsed.error, retry: reads.retry }} />;
  }
  const { legal_names, entries } = parsed.value;
  const booking = entries.find((e) => e.booking_ref !== null)?.booking_ref ?? "";

  function submit(e: FormEvent) {
    e.preventDefault();
    toast("Illustrative manual entry saved. Overall money balance is not calculated.");
  }

  return (
    <div className="two">
      <article className="panel">
        <h2>Manual entry · SCR-16</h2>
        <form onSubmit={submit}>
          <label>
            Legal company
            <select>
              {legal_names.map((name, i) => (
                <option key={i}>{name}</option>
              ))}
            </select>
          </label>
          <div className="formgrid">
            <label>
              Entry type
              <select>
                <option>Customer receipt</option>
                <option>Supplier payment</option>
              </select>
            </label>
            <label>
              Amount INR
              <input type="number" defaultValue={AMOUNT} min="0.01" required />
            </label>
            <label>
              Independent remaining amount INR
              <input type="number" defaultValue={REMAINING} min="0" required />
            </label>
            <label>
              As of
              <input type="datetime-local" defaultValue={AS_OF} required />
            </label>
          </div>
          <label>
            Booking references (optional)
            <input defaultValue={booking} />
          </label>
          <button className="primary">Save manual entry</button>
        </form>
      </article>
      <article className="panel">
        <h2>Recorded history</h2>
        {entries.map((e, i) => (
          <Entry key={i} e={e} />
        ))}
        <p className="notice">Amount left is independently supplied. Do not subtract receipts from it a second time.</p>
        <p>Future source: Tally · not connected</p>
      </article>
    </div>
  );
}

export default ReceivedDueScreen;

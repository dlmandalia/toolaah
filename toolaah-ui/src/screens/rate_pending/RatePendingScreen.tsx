import { useRef, type FormEvent } from "react";
import { useToast } from "../../components";
import { formatMoney } from "../../lib";
import type { ScreenProps } from "../../shell";
import { bound } from "../desk/format";
import { ReadStatus, useReads } from "../desk/reads";
import { parseRatePending, type RatePendingBooking } from "./parse";

const METAL = { gold: "Gold", silver: "Silver" } as const;

/** A quantity to three decimals without float noise: `29.999000000000002` -> `29.999`. */
const qty = (n: number) => String(Math.round(n * 1000) / 1000);

/** The fixing preview toast text (the prototype's "Preview and fix" handler) for fixing `fix` of `b`. */
export function fixingPreview(b: RatePendingBooking, fix: number): string {
  const total = Number(b.unfixed_nominal);
  const u = b.unit_code;
  return `Demo fixing preview: ${qty(fix)}${u} fixed + ${qty(total - fix)}${u} pending = original ${qty(total)}${u}. No duplicate position.`;
}

function PendingBooking({ b }: { b: RatePendingBooking }) {
  const toast = useToast();
  const quantity = useRef<HTMLInputElement>(null);

  function submit(e: FormEvent) {
    e.preventDefault();
    toast(fixingPreview(b, Number(quantity.current?.value)));
  }

  return (
    <article className="panel">
      <h2>{`${b.booking_ref} · ${b.party_name}`}</h2>
      <p>
        {`${METAL[b.commodity_code]} · ${b.unfixed_nominal}${b.unit_code} unfixed · agreed premium ${formatMoney(b.premium_paise)}/${b.rate_basis}`}
      </p>
      <form onSubmit={submit}>
        <div className="formgrid">
          <label>
            {`Confirmed Reference Rate ₹/${b.rate_basis}`}
            <input
              type="number"
              defaultValue={String(Number(b.last_reference_rate_paise) / 100)}
              min="0.01"
              step="0.01"
              required
            />
          </label>
          <label>
            {`Quantity to fix ${b.unit_code}`}
            <input
              ref={quantity}
              type="number"
              defaultValue="30"
              min="0.001"
              max={bound(b.unfixed_nominal)}
              step="0.001"
              required
            />
          </label>
        </div>
        <p className="notice">
          Partial fixing creates linked booking portions. No document issue for the remaining pending portion.
        </p>
        <button className="primary">Preview and fix</button>
      </form>
    </article>
  );
}

/** The prototype's Reference Rate Pending: one fixing form per pending booking, on `GET /v1/pending`. */
export function RatePendingScreen(_: ScreenProps) {
  const reads = useReads("pending");
  if (reads.phase !== "ready") return <ReadStatus what="rate-pending bookings" reads={reads} />;
  const parsed = parseRatePending(reads.items.pending);
  if (!parsed.ok) {
    return <ReadStatus what="rate-pending bookings" reads={{ phase: "error", error: parsed.error, retry: reads.retry }} />;
  }
  return (
    <>
      {parsed.value.map((b, i) => (
        <PendingBooking key={i} b={b} />
      ))}
    </>
  );
}

export default RatePendingScreen;

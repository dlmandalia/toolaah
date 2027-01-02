import { useState, type FormEvent } from "react";
import type { DialogControls } from "../../components";
import { DateInput } from "../desk/BusinessDate";
import { DialogFrame, type DialogUi } from "../desk/DialogFrame";
import { ReadStatus, useReads } from "../desk/reads";
import { parseBookingParties, type BookingParty } from "./parse";

export const BOOKING_TITLE = "New booking · SCR-07";

function BookingForm({ parties, ui }: { parties: BookingParty[]; ui: DialogUi }) {
  const [nickname, setNickname] = useState(parties[0]?.nickname ?? "");
  const legal = parties.find((p) => p.nickname === nickname)?.legal_names ?? [];

  function submit(e: FormEvent) {
    e.preventDefault();
    ui.close();
    ui.toast("Illustrative booking saved. Production will validate and create planned units.");
  }

  return (
    <form onSubmit={submit}>
      <div className="formgrid">
        <label>
          Nickname
          <select value={nickname} onChange={(e) => setNickname(e.target.value)}>
            {parties.map((p) => (
              <option key={p.nickname}>{p.nickname}</option>
            ))}
          </select>
        </label>
        <label>
          Legal company
          <select key={nickname}>
            {legal.map((n) => (
              <option key={n}>{n}</option>
            ))}
          </select>
        </label>
        <label>
          Direction
          <select>
            <option>SALE</option>
            <option>PURCHASE</option>
          </select>
        </label>
        <label>
          Metal
          <select>
            <option>Silver · ₹/kg</option>
            <option>Gold · ₹/10g</option>
          </select>
        </label>
        <label>
          Nominal quantity (kg)
          <input type="number" min="0.001" step="0.001" defaultValue="120" required />
        </label>
        <label>
          Product
          <select>
            <option>Silver peti · 30kg nominal</option>
            <option>Gold 100g bar</option>
          </select>
        </label>
        <label>
          Pricing method
          <select>
            <option>Reference Rate + premium</option>
            <option>Outright GST-inclusive rate</option>
          </select>
        </label>
        <label>
          Premium / discount (₹ per basis)
          <input type="number" defaultValue="600" required />
        </label>
        <label>
          Confirmed Reference Rate (optional)
          <input type="number" min="0" placeholder="Leave blank if pending" />
        </label>
        <label>
          Booking date
          <DateInput now={ui.now} required />
        </label>
        <label className="wide">
          Reference or note
          <textarea rows={2} />
        </label>
      </div>
      <p className="notice">
        120kg silver = 4 nominal petis. Planned units do not reserve physical bars. Pending Reference Rate blocks
        document issue.
      </p>
      <button className="primary" type="submit">
        Save illustrative booking
      </button>
    </form>
  );
}

/** The booking dialog body: the form once `GET /v1/status` has answered. */
export function BookingDialog(ui: DialogUi) {
  const reads = useReads("status");
  const parsed = reads.phase === "ready" ? parseBookingParties(reads.items.status) : null;
  let body;
  if (reads.phase !== "ready") body = <ReadStatus what="booking form" reads={reads} />;
  else if (parsed && !parsed.ok) body = <ReadStatus what="booking form" reads={{ phase: "error", error: parsed.error, retry: reads.retry }} />;
  else body = <BookingForm parties={parsed?.ok ? parsed.value : []} ui={ui} />;
  return (
    <DialogFrame title={BOOKING_TITLE} close={ui.close}>
      {body}
    </DialogFrame>
  );
}

/** Opens the booking dialog in `dialog#modal`, as the prototype's booking(). */
export function openBooking({ dialog, toast, now }: { dialog: DialogControls; toast: (text: string) => void; now: () => Date }) {
  dialog.open(<BookingDialog close={dialog.close} toast={toast} now={now} />);
}

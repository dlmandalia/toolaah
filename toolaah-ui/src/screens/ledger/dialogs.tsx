import type { FormEvent } from "react";
import { DateInput } from "../desk/BusinessDate";
import { DialogFrame, type DialogUi } from "../desk/DialogFrame";
import { bound, shortDate } from "../desk/format";
import type { LedgerBooking, WeightAccount } from "./parse";

/** The prototype's goldSelect(): select part of a gold booking for delivery preparation (SCR-08). */
export function GoldSelectDialog({ booking, ui }: { booking: LedgerBooking; ui: DialogUi }) {
  function submit(e: FormEvent) {
    e.preventDefault();
    ui.toast("Demo: gold selected for preparation. Receipt remains unconfirmed.");
    ui.close();
  }
  return (
    <DialogFrame title="Gold delivery selection · SCR-08" close={ui.close}>
      <form onSubmit={submit}>
        <label>
          Nominal quantity kg
          <input
            type="number"
            defaultValue="0.2"
            min="0.1"
            max={bound(booking.available_nominal)}
            step="0.1"
            required
          />
        </label>
        <label>
          Business date
          <DateInput now={ui.now} required />
        </label>
        <label>
          Note
          <input />
        </label>
        <p>{`${booking.planned_unit} planned units; no automatic allocation or delivery completion.`}</p>
        <button className="primary">Save illustrative selection</button>
      </form>
    </DialogFrame>
  );
}

function owes(side: WeightAccount["account_side"]): string {
  return side === "CUSTOMER" ? "customer owes us" : "supplier owes us";
}

/** The prototype's weightHistory(): a weight account's posted history and the carried-weight preview (SCR-15). */
export function WeightHistoryDialog({ account, ui }: { account: WeightAccount; ui: DialogUi }) {
  return (
    <DialogFrame title="Weight history · SCR-15" close={ui.close}>
      <p>
        <strong>{`${account.party_name} · ${account.account_side}`}</strong>
      </p>
      <p>{`Posted opening balance: ${owes(account.account_side)} ${account.balance_nominal}${account.unit_code}.`}</p>
      <ol className="steps">
        {account.history.map((h, i) => (
          <li key={i}>{`${shortDate(h.date)} · ${h.detail}`}</li>
        ))}
      </ol>
      <label>
        Apply to future trade
        <input type="text" placeholder="Booking reference" />
      </label>
      <label>
        Quantity kg
        <input type="number" min="0.001" max={bound(account.balance_nominal)} step="0.001" />
      </label>
      <button
        type="button"
        onClick={() => ui.toast("Demo preview only. Business eligibility policy must be agreed before live application.")}
      >
        Preview application
      </button>
    </DialogFrame>
  );
}

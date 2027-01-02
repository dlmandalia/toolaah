import { useRef, useState, type FormEvent } from "react";
import { useDialog } from "../../components";
import { abs, add, cmp, dec, fixed, paiseDec, plain, sub, ZERO, type Dec } from "../desk/decimal";
import { DialogFrame, type DialogUi } from "../desk/DialogFrame";
import { useSession } from "../desk/session";
import type { Delivery } from "./parse";
import { modeDefault, settleProjection, type SettleBasis, type SettleMode } from "./settle";
import { deliveryView } from "./state";

/** A decimal string the parser has already checked. */
const read = (s: string): Dec => dec(s) ?? ZERO;

/** The projection basis of a delivery: actual minus nominal weight, the opening balance and the debtor. */
export function settleBasis(d: Delivery): SettleBasis {
  return {
    difference: sub(read(d.actual_weight), read(d.nominal_weight)),
    opening: read(d.opening_weight),
    debtor: d.account_side === "CUSTOMER" ? "customer" : "supplier",
    unit: d.unit_code,
  };
}

/** The booking's Reference Rate plus premium in rupees: the default adjustment rate. */
function netRupees(d: Delivery): string {
  return plain(add(paiseDec(d.reference_rate_paise), paiseDec(d.premium_paise)));
}

/** The prototype's settle(): the Settle weight difference dialog (SCR-14) with its live projection. */
export function SettleDialog({ delivery: d, ui }: { delivery: Delivery; ui: DialogUi }) {
  const session = useSession();
  const view = deliveryView(d, session.flags);
  const basis = settleBasis(d);
  const u = d.unit_code;
  const [mode, setMode] = useState<SettleMode>("part");
  const [priced, setPriced] = useState(() => modeDefault("part", basis).priced);
  const [rate, setRate] = useState(() => netRupees(d));
  const pricedRef = useRef<HTMLInputElement>(null);
  const rateRef = useRef<HTMLInputElement>(null);
  const debtor = basis.debtor[0].toUpperCase() + basis.debtor.slice(1);
  const sign = cmp(basis.difference, ZERO) > 0 ? "+" : "";

  function changeMode(m: SettleMode) {
    setMode(m);
    setPriced(modeDefault(m, basis).priced);
  }

  function save() {
    const q = dec(priced);
    const r = dec(rate);
    const valid =
      (pricedRef.current?.checkValidity() ?? false) &&
      (rateRef.current?.checkValidity() ?? false) &&
      q !== null &&
      r !== null &&
      (cmp(q, ZERO) === 0 || cmp(r, ZERO) > 0);
    if (!valid) return;
    session.set({ weightTreatmentChosen: true });
    ui.toast(
      view.received
        ? "Illustrative late treatment saved; no repeat nominal completion."
        : "Draft treatment saved; no confirmed weight posting.",
    );
    ui.close();
  }

  return (
    <DialogFrame title="Settle weight difference · SCR-14" close={ui.close}>
      <p>{`${d.party_name} · ${d.account_side} · ${d.delivery_ref}`}</p>
      <div className="grid">
        <p>
          Nominal
          <br />
          <strong>{`${d.nominal_weight}${u}`}</strong>
        </p>
        <p>
          Actual
          <br />
          <strong>{`${d.actual_weight}${u}`}</strong>
        </p>
        <p>
          Difference
          <br />
          <strong>{`${sign}${fixed(basis.difference, 3)}${u}`}</strong>
        </p>
      </div>
      <p className="notice">
        {`${debtor} received ${fixed(abs(basis.difference), 3)}${u} extra and owes us this weight, unless priced.`}
      </p>
      <label>
        Settlement
        <select id="mode" value={mode} onChange={(e) => changeMode(e.target.value as SettleMode)}>
          <option value="part">Price part, carry rest</option>
          <option value="all">Price all</option>
          <option value="carry">Carry all</option>
        </select>
      </label>
      <div className="formgrid">
        <label>
          {`Priced quantity ${u}`}
          <input
            id="priced"
            ref={pricedRef}
            type="number"
            value={priced}
            min="0"
            max={plain(basis.difference)}
            step="0.001"
            disabled={mode !== "part"}
            onChange={(e) => setPriced(e.target.value)}
          />
        </label>
        <label>
          {`Adjustment rate ₹/${d.rate_basis}`}
          <input id="rate" ref={rateRef} type="number" value={rate} min="0" onChange={(e) => setRate(e.target.value)} />
        </label>
      </div>
      <div id="projection" className="inline">
        {settleProjection(priced, rate, basis)}
      </div>
      <p className="help">
        {`Opening account: ${basis.debtor} owes us ${d.opening_weight}${u}. This is a draft projection. Treatment may remain Not chosen at receipt. Post once only after receipt, actual weight and a valid treatment are all known; later selection never repeats nominal completion.`}
      </p>
      <button type="button" className="primary" onClick={save}>
        Save draft settlement
      </button>
    </DialogFrame>
  );
}

/** The prototype's paymentReview('shortfall'): the release decision dialog (SCR-17). Nothing is sent. */
export function ShortfallDialog({ delivery: d, ui }: { delivery: Delivery; ui: DialogUi }) {
  const session = useSession();
  const reason = useRef<HTMLTextAreaElement>(null);

  function submit(e: FormEvent) {
    e.preventDefault();
    if (!reason.current?.value.trim()) return;
    session.set({ approved: true });
    ui.toast("Illustrative dealer decision recorded with reason and timestamp.");
    ui.close();
  }

  return (
    <DialogFrame title="Release despite known shortfall · SCR-17" close={ui.close}>
      <form onSubmit={submit}>
        <p>{`${d.delivery_ref} · ${d.party_name}`}</p>
        <p>
          Known shortfall remains visible after the release decision. Unknown payment is a warning and needs no
          separate approval.
        </p>
        <label>
          Dealer decision reason
          <textarea id="decisionReason" ref={reason} required />
        </label>
        <button className="primary">Record explicit decision</button>
        <p className="help">The same decision is available through the authorized API.</p>
      </form>
    </DialogFrame>
  );
}

/** The prototype's docs(): the Documents dialog (SCR-18). Issue only sets the session's `issued`. */
export function DocumentsDialog({ delivery: d, ui }: { delivery: Delivery; ui: DialogUi }) {
  const session = useSession();
  const dialog = useDialog();
  const view = deliveryView(d, session.flags);

  function issue() {
    session.set({ issued: true });
    ui.toast("Demo DO and pro forma issued. Allocation is now frozen.");
    ui.close();
  }

  function cancel() {
    if (view.received) {
      ui.toast("Confirmed receipt cannot be cancelled here. Use an audited correction and linked reversal.");
      return;
    }
    dialog.open(<CancelDialog delivery={d} ui={ui} />);
  }

  return (
    <DialogFrame title="Documents · SCR-18" close={ui.close}>
      <p>
        <strong>{`${d.delivery_ref} · ${d.party_name} · ${d.logistics_name}`}</strong>
      </p>
      <ol className="steps">
        <li>
          {"Reference Rate fixed "}
          <span className="badge">Ready</span>
        </li>
        <li>
          {"Physical allocation "}
          <span className={view.reserved ? "badge" : "badge amber"}>{view.reserved ? "Reserved" : "Required"}</span>
        </li>
        <li>
          {"Known payment shortfall "}
          <span className={view.approved ? "badge" : "badge amber"}>
            {view.approved ? "Approval recorded" : "Approval required"}
          </span>
        </li>
        <li>
          {"Silver weight treatment "}
          <span className="badge amber">{view.treatmentChosen ? "Chosen in demo" : "Not chosen · warning"}</span>
        </li>
        <li>DO → Pro forma → external Tally invoice → signed bill attachment</li>
      </ol>
      <button type="button" className="primary" disabled={!view.reserved || !view.approved} onClick={issue}>
        Issue demo DO &amp; pro forma
      </button>
      <p className="help">
        Production issues DO then pro forma as separately recoverable steps. Not chosen is a warning; unsettled
        monetary adjustments remain clearly incomplete. No PDF is generated here.
      </p>
      <label>
        Signed Tally bill (demonstration only)
        <input type="file" accept=".pdf,.jpg,.jpeg,.png" />
      </label>
      <button type="button" disabled={view.received} onClick={cancel}>
        {view.received ? "Confirmed receipt · audited correction required" : "Cancellation process"}
      </button>
    </DialogFrame>
  );
}

/** The prototype's cancelDocs(): Cancel documents (SCR-19). A recorded cancellation only clears `issued`. */
export function CancelDialog({ delivery: d, ui }: { delivery: Delivery; ui: DialogUi }) {
  const session = useSession();
  const view = deliveryView(d, session.flags);
  const reason = useRef<HTMLTextAreaElement>(null);
  const accountant = useRef<HTMLInputElement>(null);

  function record() {
    if (view.received) {
      ui.toast("Confirmed receipt protects stock and documents.");
      return;
    }
    if (!reason.current?.value.trim()) {
      ui.toast("Provide a cancellation reason.");
      return;
    }
    if (accountant.current?.checked) {
      session.set({ issued: false });
      ui.toast("Demo cancellation recorded. Replacement may be prepared.");
      ui.close();
    } else {
      ui.toast("Accountant cancellation confirmation is required in this example.");
    }
  }

  return (
    <DialogFrame title="Cancel documents · SCR-19" close={ui.close}>
      <p>Issued versions remain in history. Affected bars stay frozen until required cancellation steps complete.</p>
      <label>
        Reason
        <textarea id="cancelReason" ref={reason} required />
      </label>
      <label>
        <input id="accountant" ref={accountant} type="checkbox" style={{ width: "auto" }} />
        {" Accountant confirms cancellation of existing Tally invoice"}
      </label>
      <button type="button" onClick={record}>
        Record cancellation
      </button>
    </DialogFrame>
  );
}

/** The prototype's receipt() dialog: Confirm goods received (SCR-20). Confirm only sets `received`. */
export function ReceiptDialog({ delivery: d, ui }: { delivery: Delivery; ui: DialogUi }) {
  const session = useSession();
  const view = deliveryView(d, session.flags);
  const bar = useRef<HTMLInputElement>(null);
  const ref = useRef<HTMLInputElement>(null);
  const u = d.unit_code;

  function confirm() {
    if (ref.current?.value && bar.current?.checked) {
      session.set({ received: true });
      ui.toast(
        view.treatmentChosen
          ? "Demo nominal receipt confirmed once; reviewed weight treatment is ready."
          : "Demo nominal receipt confirmed once; weight treatment remains Not chosen.",
      );
      ui.close();
    } else {
      ui.toast("Choose a received bar and provide a matched confirmation reference.");
    }
  }

  return (
    <DialogFrame title="Confirm goods received · SCR-20" close={ui.close}>
      <p>{`${d.delivery_ref} · ${d.party_name}`}</p>
      <label>
        <input type="checkbox" id="barReceived" ref={bar} style={{ width: "auto" }} defaultChecked />
        {` Bar ${d.bar_ref} · ${d.actual_weight}${u} actual / ${d.nominal_weight}${u} nominal`}
      </label>
      <label>
        Explicit client confirmation reference
        <input id="receiptRef" ref={ref} placeholder="Client confirmation reference" required />
      </label>
      <p className="help">
        Record an explicit goods-received statement through the UI or authenticated API. Partial receipt affects
        only checked bars. Production also supports confirmed nominal receipt while bar details are pending, followed
        by reconciliation without counting receipt twice; this demo illustrates the bar-linked path only.
      </p>
      <button type="button" className="primary" disabled={!view.issued} onClick={confirm}>
        Confirm selected received bars
      </button>
    </DialogFrame>
  );
}

import { useRef, useState, type FormEvent } from "react";
import { abs, add, cmp, dec, fixed, paiseDec, plain, sub, ZERO, type Dec } from "../desk/decimal";
import { DialogFrame, type DialogUi } from "../desk/DialogFrame";
import type { Delivery } from "./parse";
import { modeDefault, settleProjection, type SettleBasis, type SettleMode } from "./settle";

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
    ui.toast(
      d.receipt_confirmed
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
  const reason = useRef<HTMLTextAreaElement>(null);

  function submit(e: FormEvent) {
    e.preventDefault();
    if (!reason.current?.value.trim()) return;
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

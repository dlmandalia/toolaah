import { useState } from "react";
import { useDialog, useToast } from "../../components";
import type { ScreenProps } from "../../shell";
import { fixed } from "../desk/decimal";
import { DialogFrame, type DialogUi } from "../desk/DialogFrame";
import { ReadStatus, useReads } from "../desk/reads";
import { useSession } from "../desk/session";
import type { SettleMode } from "../deliveries/settle";
import { parseStock, type StockBar, type SupplierReceipt } from "./parse";
import { supplierBasis, supplierModeDefault, supplierPreview } from "./supplier";

const METAL = { gold: "Gold", silver: "Silver" } as const;

/** The paste box and its line, fixed form defaults that name no record (as the prototype). */
const PASTE_ROWS = "000481, SILVER, 30.441, BK-P-310\nG00019, GOLD, 0.100, BK-P-309";
/** The supplier adjustment rate default (₹), as the prototype. */
const SUPPLIER_RATE = "94600";

/** The reserve button of an available bar: the prototype's toggle of `reserved`, frozen once issued or received. */
function ReserveButton({ reserveFor }: { reserveFor: string }) {
  const { flags, set } = useSession();
  const toast = useToast();
  const frozen = flags.issued || flags.received;

  function toggle() {
    if (frozen) {
      toast("Issued or received bars cannot be released here.");
      return;
    }
    set({ reserved: !flags.reserved });
    toast(flags.reserved ? "Demo reservation released." : `Demo bar reserved exclusively to ${reserveFor}.`);
  }

  return (
    <button type="button" disabled={frozen} onClick={toggle}>
      {flags.reserved ? "Release reservation" : `Reserve for ${reserveFor}`}
    </button>
  );
}

function BarRow({ bar }: { bar: StockBar }) {
  const s = bar.state;
  return (
    <div className="row">
      <div>
        <strong>{`${bar.bar_ref} · ${METAL[bar.commodity_code]}`}</strong>
        <br />
        <small>
          {s.available
            ? `${bar.actual_weight}${bar.unit_code} · ${s.purity} purity · ${s.logistics_name}`
            : `${bar.actual_weight}${bar.unit_code} · ${s.detail}`}
        </small>
      </div>
      <div>{s.available ? <ReserveButton reserveFor={s.reserve_for} /> : <span className="badge amber">{s.badge}</span>}</div>
    </div>
  );
}

/** The prototype's supplierReceipt(): Supplier receipt (SCR-13) with its live settlement preview. Nothing is sent. */
export function SupplierReceiptDialog({ receipt: r, ui }: { receipt: SupplierReceipt; ui: DialogUi }) {
  const basis = supplierBasis(r);
  const [mode, setMode] = useState<SettleMode>("carry");
  const [priced, setPriced] = useState(() => supplierModeDefault("carry", basis).priced);
  const [rate, setRate] = useState(SUPPLIER_RATE);
  const debtor = basis.debtor[0].toUpperCase() + basis.debtor.slice(1);
  const u = r.unit_code;

  function changeMode(m: SettleMode) {
    setMode(m);
    setPriced(supplierModeDefault(m, basis).priced);
  }

  return (
    <DialogFrame title="Supplier receipt · SCR-13" close={ui.close}>
      <p>{`${r.party_name} · ${r.account_side} · ${r.booking_ref}`}</p>
      <p>{`Nominal ${r.nominal_weight}${u} · actual received ${r.actual_weight}${u}`}</p>
      <p className="notice">
        {`${debtor} owes us ${fixed(basis.difference, 3)}${u} if carried. This is separate from customer balances.`}
      </p>
      <label>
        Receipt reference
        <input placeholder="Supplier receipt / source message" />
      </label>
      <label>
        Settlement
        <select id="supplierMode" value={mode} onChange={(e) => changeMode(e.target.value as SettleMode)}>
          <option value="carry">Carry all</option>
          <option value="all">Price all</option>
          <option value="part">Price part, carry rest</option>
        </select>
      </label>
      <div className="formgrid">
        <label>
          {`Priced ${u}`}
          <input
            id="supplierQty"
            type="number"
            min="0"
            max={supplierModeDefault("all", basis).priced}
            step="0.001"
            value={priced}
            disabled={mode !== "part"}
            onChange={(e) => setPriced(e.target.value)}
          />
        </label>
        <label>
          {`Adjustment rate ₹/${r.rate_basis}`}
          <input
            id="supplierRate"
            type="number"
            min="0.01"
            step="0.01"
            value={rate}
            onChange={(e) => setRate(e.target.value)}
          />
        </label>
      </div>
      <div id="supplierProjection" className="inline" role="status">
        {supplierPreview(priced, rate, basis)}
      </div>
      <p className="help">Draft preview only. This demo does not confirm stock or post weight movements.</p>
      {/* The preview above is already live, so this re-review changes nothing, as in the prototype. */}
      <button type="button">Review supplier settlement</button>
    </DialogFrame>
  );
}

/**
 * The prototype's Stock: Available stock (SCR-11) on the `stock_bar` items of `GET /v1/status`, and Stock
 * import review (SCR-12) with the Supplier receipt dialog on the `supplier_receipt` items of `GET /v1/pending`.
 */
export function StockScreen({ now }: ScreenProps) {
  const reads = useReads("status", "pending");
  const dialog = useDialog();
  const toast = useToast();
  if (reads.phase !== "ready") return <ReadStatus what="stock" reads={reads} />;
  const parsed = parseStock(reads.items.status, reads.items.pending);
  if (!parsed.ok) return <ReadStatus what="stock" reads={{ phase: "error", error: parsed.error, retry: reads.retry }} />;
  const { bars, receipts } = parsed.value;
  const ui: DialogUi = { close: dialog.close, toast, now };
  const logistics = [...new Set(bars.flatMap((b) => (b.state.available ? [b.state.logistics_name] : [])))];

  function supplierReceipt() {
    if (receipts.length > 0) dialog.open(<SupplierReceiptDialog receipt={receipts[0]} ui={ui} />);
  }

  return (
    <div className="two">
      <article className="panel">
        <h2>Available stock · SCR-11</h2>
        {bars.map((b, i) => (
          <BarRow key={i} bar={b} />
        ))}
        <p className="help">
          Issued allocations are frozen. Production must resolve simultaneous API/UI allocation in one server
          transaction.
        </p>
      </article>
      <article className="panel">
        <h2>Stock import review · SCR-12</h2>
        <label>
          Original packing list
          <input type="file" accept=".pdf,.xlsx,.csv,.jpg,.png" />
        </label>
        <label>
          Logistics company
          <select>
            {logistics.map((name) => (
              <option key={name}>{name}</option>
            ))}
          </select>
        </label>
        <label>
          Paste bar rows
          <textarea rows={3} defaultValue={PASTE_ROWS} />
        </label>
        <p>2 lines · mixed metals · each line linked to a purchase</p>
        <button
          type="button"
          onClick={() =>
            toast("Demo review: confirm supplier, purchase links, duplicate identifiers and availability before committing.")
          }
        >
          Review pasted rows
        </button>
        <button type="button" onClick={supplierReceipt}>
          Supplier receipt
        </button>
        <p className="help">
          Purchase portions: original 100kg → request 50kg today → supplier packing list and DO → logistics receipt.
          The other 50kg stays unrequested. Files alone do not confirm receipt.
        </p>
      </article>
    </div>
  );
}

export default StockScreen;

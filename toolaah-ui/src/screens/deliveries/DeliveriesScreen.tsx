import { useDialog, useToast } from "../../components";
import { formatMoney } from "../../lib";
import type { ScreenProps } from "../../shell";
import { BusinessDate } from "../desk/BusinessDate";
import type { DialogUi } from "../desk/DialogFrame";
import { shortDateTime } from "../desk/format";
import { ReadStatus, useReads } from "../desk/reads";
import { SettleDialog, ShortfallDialog } from "./dialogs";
import { parseDeliveries, type Delivery } from "./parse";

function DeliveryPanel({ d, go, ui }: { d: Delivery; go: ScreenProps["go"]; ui: DialogUi }) {
  const dialog = useDialog();
  const u = d.unit_code;
  return (
    <article className="panel">
      <div className="row">
        <div>
          <h2>{d.party_name}</h2>
          <small>{`${d.delivery_ref} · ${d.logistics_name} · SCR-10`}</small>
        </div>
        <span className={d.receipt_confirmed ? "badge" : "badge amber"}>
          {d.receipt_confirmed ? "Receipt confirmed" : "Awaiting client receipt"}
        </span>
      </div>
      <div className="grid">
        <p>
          Selected nominal
          <br />
          <strong>{`${d.selected_nominal}${u} / ${d.selected_units}`}</strong>
        </p>
        <p>
          Allocated actual
          <br />
          <strong>{d.allocated_actual === null ? "Not allocated" : `${d.allocated_actual}${u}`}</strong>
        </p>
        <p>
          Confirmed nominal
          <br />
          <strong>{`${d.confirmed_nominal}${u}`}</strong>
        </p>
      </div>
      <p>
        {`${d.booking_ref} · Reference Rate ${formatMoney(d.reference_rate_paise)}/${d.rate_basis} + ${formatMoney(d.premium_paise)} premium`}
      </p>
      <div className="notice">
        {`Manual amount left ${formatMoney(d.amount_left_paise)} · as of ${shortDateTime(d.amount_as_of)}. Known shortfall: ${d.shortfall_decision_recorded ? "dealer decision recorded" : "explicit release decision required"}.`}
      </div>
      <div className="actions">
        <button type="button" onClick={() => go("stock")}>
          Allocate bars
        </button>
        <button type="button" onClick={() => dialog.open(<SettleDialog delivery={d} ui={ui} />)}>
          Settle weight
        </button>
        <button type="button" onClick={() => dialog.open(<ShortfallDialog delivery={d} ui={ui} />)}>
          Record shortfall release decision
        </button>
        <button type="button">Documents</button>
        <button type="button" onClick={() => go("activity-history")}>
          Activity history
        </button>
        <button type="button" className="primary">
          Confirm receipt
        </button>
      </div>
      <p className="help">
        Missing payment information remains UNKNOWN with a visible warning. Only a known shortfall requires a dealer
        release decision. These decisions are also supported through the authenticated API. Document preparation
        never confirms physical receipt.
      </p>
    </article>
  );
}

/**
 * The prototype's Deliveries content on `GET /v1/pending`. Rendered for the Settle weight and shortfall
 * dialogs (CR-221); its Documents and Confirm receipt dialogs are #1021's.
 */
export function DeliveriesScreen({ go, now }: ScreenProps) {
  const reads = useReads("pending");
  const dialog = useDialog();
  const toast = useToast();
  if (reads.phase !== "ready") return <ReadStatus what="deliveries" reads={reads} />;
  const parsed = parseDeliveries(reads.items.pending);
  if (!parsed.ok) {
    return <ReadStatus what="deliveries" reads={{ phase: "error", error: parsed.error, retry: reads.retry }} />;
  }
  const ui: DialogUi = { close: dialog.close, toast, now };
  return (
    <>
      <BusinessDate now={now} />
      {parsed.value.map((d, i) => (
        <DeliveryPanel key={i} d={d} go={go} ui={ui} />
      ))}
    </>
  );
}

export default DeliveriesScreen;

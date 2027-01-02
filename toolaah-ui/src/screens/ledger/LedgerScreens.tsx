import { useState, type FormEvent, type ReactElement } from "react";
import { useDialog, useToast } from "../../components";
import { formatMoney } from "../../lib";
import type { ScreenProps } from "../../shell";
import { openBooking } from "../booking/BookingDialog";
import { BusinessDate } from "../desk/BusinessDate";
import type { DialogUi } from "../desk/DialogFrame";
import { bound, countWord, shortDate } from "../desk/format";
import { ReadStatus, useReads } from "../desk/reads";
import { GoldSelectDialog, WeightHistoryDialog } from "./dialogs";
import { netRatePaise, parseLedger, type Ledger, type LedgerBooking, type WeightAccount } from "./parse";

/** The ledger from `GET /v1/status`, or the loading / error panel. */
function useLedger(): { ledger: Ledger } | { status: ReactElement } {
  const reads = useReads("status");
  if (reads.phase !== "ready") return { status: <ReadStatus what="ledger" reads={reads} /> };
  const parsed = parseLedger(reads.items.status);
  if (!parsed.ok) {
    return { status: <ReadStatus what="ledger" reads={{ phase: "error", error: parsed.error, retry: reads.retry }} /> };
  }
  return { ledger: parsed.value };
}

function useDialogUi(now: () => Date) {
  const dialog = useDialog();
  const toast = useToast();
  const ui: DialogUi = { close: dialog.close, toast, now };
  return { dialog, toast, ui };
}

const perBasis = (paise: string, basis: string) => `${formatMoney(paise)}/${basis}`;

function GoldSale({ b, onEdit, onSelect }: { b: LedgerBooking; onEdit: () => void; onSelect: () => void }) {
  const u = b.unit_code;
  return (
    <article className="panel">
      <h2>Gold sales · customer-wise</h2>
      <p>{`${b.party_name} · ${b.booking_ref}`}</p>
      <div className="grid">
        <p>
          Booked nominal
          <br />
          <strong>{`${b.booked_nominal}${u}`}</strong>
        </p>
        <p>
          Selected / confirmed
          <br />
          <strong>{`${b.selected_nominal} / ${b.confirmed_nominal}${u}`}</strong>
        </p>
        <p>
          Available to select
          <br />
          <strong>{`${b.available_nominal}${u}`}</strong>
        </p>
      </div>
      <p>
        {`Reference Rate ${perBasis(b.reference_rate_paise, b.rate_basis)} · premium ${perBasis(b.premium_paise, b.rate_basis)} · net ${perBasis(netRatePaise(b), b.rate_basis)}`}
      </p>
      <p>
        {`${countWord(b.planned_units)} planned ${b.planned_unit} units. Physical bar numbers and actual weights belong in delivery details.`}
      </p>
      <div className="actions">
        <button type="button" onClick={onEdit}>
          Edit / create gold booking
        </button>
        <button type="button" onClick={onSelect}>
          Select delivery
        </button>
      </div>
    </article>
  );
}

function GoldPurchase({ b, go }: { b: LedgerBooking; go: ScreenProps["go"] }) {
  const u = b.unit_code;
  return (
    <article className="panel">
      <h2>Gold purchases · supplier-wise</h2>
      <p>
        {`${b.party_name} · ${b.booking_ref} · nominal ${b.booked_nominal}${u} · confirmed received ${b.confirmed_nominal}${u}`}
      </p>
      <p>{`Net ${perBasis(netRatePaise(b), b.rate_basis)} · ${b.receipt_status}`}</p>
      <button type="button" onClick={() => go("stock")}>
        Review incoming stock
      </button>
    </article>
  );
}

/** The prototype's ledger('Gold'): gold sales and purchases on `GET /v1/status`. */
export function GoldLedgerScreen({ go, now }: ScreenProps) {
  const read = useLedger();
  const { dialog, toast, ui } = useDialogUi(now);
  if ("status" in read) return read.status;
  const gold = read.ledger.bookings.filter((b) => b.commodity_code === "gold");
  return (
    <>
      {gold.map((b, i) =>
        b.direction === "SALE" ? (
          <GoldSale
            key={i}
            b={b}
            onEdit={() => openBooking({ dialog, toast, now })}
            onSelect={() => dialog.open(<GoldSelectDialog booking={b} ui={ui} />)}
          />
        ) : (
          <GoldPurchase key={i} b={b} go={go} />
        ),
      )}
    </>
  );
}

function Stat({ label, value }: { label: string; value: string }) {
  return (
    <p>
      <small>{label}</small>
      <br />
      <strong>{value}</strong>
    </p>
  );
}

function SilverBooking({
  b,
  index,
  hidden,
  go,
  now,
  onEdit,
}: {
  b: LedgerBooking;
  index: number;
  hidden: boolean;
  go: ScreenProps["go"];
  now: () => Date;
  onEdit: () => void;
}) {
  const toast = useToast();
  const [selecting, setSelecting] = useState(false);
  const u = b.unit_code;
  const suffix = index === 0 ? "" : `-${index + 1}`;

  function submit(e: FormEvent) {
    e.preventDefault();
    toast("Demo selection saved; confirmed delivered quantity remains unchanged.");
  }

  return (
    <article className="panel" id={`ledgerRows${suffix}`} hidden={hidden}>
      <h2>{b.party_name}</h2>
      <p className="muted">{`Nickname: ${b.nickname} · Silver · ${b.direction}`}</p>
      <div className="row">
        <div>
          <strong>{b.booking_ref}</strong>
          <br />
          {`${shortDate(b.booking_date)} · Reference Rate ${perBasis(b.reference_rate_paise, b.rate_basis)} + premium ${formatMoney(b.premium_paise)}`}
        </div>
        <div>
          <span className={b.pricing_amber ? "badge amber" : "badge"}>{b.pricing_status}</span>
        </div>
      </div>
      <div className="grid">
        <Stat label="Booked nominal" value={`${b.booked_nominal} ${u}`} />
        <Stat label="Selected / confirmed" value={`${b.selected_nominal} / ${b.confirmed_nominal} ${u}`} />
        <Stat label="Available to select" value={`${b.available_nominal} ${u}`} />
      </div>
      <div className="actions">
        <button type="button" onClick={onEdit}>
          Edit booking
        </button>
        <button type="button" className="primary" onClick={() => setSelecting((s) => !s)}>
          Select delivery
        </button>
        <button type="button" onClick={() => go("deliveries")}>
          Delivery details
        </button>
      </div>
      <form id={`selectDelivery${suffix}`} className={selecting ? "inline" : "inline hidden"} onSubmit={submit}>
        <h3>Delivery selection · SCR-08</h3>
        <div className="formgrid">
          <BusinessDate now={now} />
          <label>
            Nominal kg
            <input type="number" defaultValue="30" min="0.001" max={bound(b.available_nominal)} step="0.001" required />
          </label>
          <label className="wide">
            Reference or note
            <input placeholder="Optional" />
          </label>
        </div>
        <p>Selected for preparation only. Receipt confirmation completes delivery.</p>
        <button type="submit" className="primary">
          Save selection
        </button>
      </form>
    </article>
  );
}

function accountNote(a: WeightAccount): string {
  return a.account_side === "CUSTOMER"
    ? `Customer owes us · ${a.party_name}`
    : `${a.party_name} owes us · separate account`;
}

function AccountCard({ a }: { a: WeightAccount }) {
  return (
    <article className="panel">
      <div className="eyebrow">{`${a.account_side} weight account`}</div>
      <div className="stat">{`${a.balance_nominal} ${a.unit_code}`}</div>
      <small>{accountNote(a)}</small>
    </article>
  );
}

type DirectionFilter = "both" | "SALE" | "PURCHASE";

function matches(b: LedgerBooking, search: string, direction: DirectionFilter): boolean {
  const q = search.toLowerCase();
  const named = b.party_name.toLowerCase().includes(q) || b.nickname.toLowerCase().includes(q);
  return named && (direction === "both" || b.direction === direction);
}

/** The prototype's ledger('Silver'): silver bookings by party, weight accounts and history, on `GET /v1/status`. */
export function SilverLedgerScreen({ go, now }: ScreenProps) {
  const read = useLedger();
  const { dialog, toast, ui } = useDialogUi(now);
  const [search, setSearch] = useState("");
  const [direction, setDirection] = useState<DirectionFilter>("both");
  if ("status" in read) return read.status;
  const silver = read.ledger.bookings.filter((b) => b.commodity_code === "silver");
  const accounts = read.ledger.accounts.filter((a) => a.commodity_code === "silver");
  const history = accounts[0];
  return (
    <>
      <div className="actions">
        <label>
          Search company
          <input
            type="search"
            placeholder="Legal company or nickname"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
        </label>
        <label>
          Direction
          <select value={direction} onChange={(e) => setDirection(e.target.value as DirectionFilter)}>
            <option value="both">Sales and purchases</option>
            <option value="SALE">Sales</option>
            <option value="PURCHASE">Purchases</option>
          </select>
        </label>
      </div>
      {silver.map((b, i) => (
        <SilverBooking
          key={i}
          b={b}
          index={i}
          hidden={!matches(b, search, direction)}
          go={go}
          now={now}
          onEdit={() => openBooking({ dialog, toast, now })}
        />
      ))}
      {history && (
        <>
          <div className="grid">
            {accounts.map((a, i) => (
              <AccountCard key={i} a={a} />
            ))}
          </div>
          <button type="button" onClick={() => dialog.open(<WeightHistoryDialog account={history} ui={ui} />)}>
            Weight history & apply carried weight
          </button>
        </>
      )}
    </>
  );
}

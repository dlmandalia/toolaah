import { useId, useRef, useState, type FormEvent } from "react";
import type { Problem, Trade, TradeCreate, TradePatch } from "../../api/gen";
import "./booking_editor.css";
import { fromScaled, sameScaled, toScaled, type Scaled } from "./decimal";
import { problemMessage, REJECTED_MESSAGE } from "./problems";
import type { BookingEditorProps, Commodity, Party, SaveExtras, SaveRequest, SaveResult } from "./types";

type Method = "reference" | "outright";
type FieldKey = "party" | "gst" | "side" | "commodity" | "qty" | "method" | "premium" | "rate" | "bookingDate";
type Errors = Partial<Record<FieldKey, string>>;

type FormState = {
  party: string;
  gst: string;
  side: string;
  commodity: string;
  qty: string;
  method: Method;
  premium: string;
  rate: string;
  bookingDate: string;
  note: string;
};

type Banner = { kind: "success" | "info" | "error"; text: string } | null;

type Built =
  | { ok: true; create: TradeCreate; patch: TradePatch; extras: SaveExtras }
  | { ok: false; errors: Errors };

const NOTICE_REST = "Planned units do not reserve physical bars. Pending Reference Rate blocks document issue.";

// problem+json fields[].path (contract names) -> form field.
const PATH_FIELD: Record<string, FieldKey> = {
  counterparty_id: "party",
  side: "side",
  commodity_id: "commodity",
  qty: "qty",
  pricing_type: "method",
  premium_paise: "premium",
  mcx_paise: "rate",
  gst_incl_price_paise: "rate",
};

function findParty(parties: Party[], id: string) {
  return parties.find((p) => String(p.id) === id);
}

function findCommodity(commodities: Commodity[], id: string) {
  return commodities.find((c) => String(c.id) === id);
}

/** FR-105: a party with exactly one GST company has it picked for the user. */
function autoGst(party: Party | undefined): string {
  return party && party.gstCompanies.length === 1 ? String(party.gstCompanies[0].id) : "";
}

function rateField(method: Method): "mcx_paise" | "gst_incl_price_paise" {
  return method === "outright" ? "gst_incl_price_paise" : "mcx_paise";
}

function formFromTrade(trade: Trade, kept: Pick<FormState, "gst" | "bookingDate" | "note">): FormState {
  const method: Method = trade.pricing_type === "OUTRIGHT" ? "outright" : "reference";
  const rate = trade[rateField(method)];
  return {
    ...kept,
    party: String(trade.counterparty_id),
    side: trade.side,
    commodity: String(trade.commodity_id),
    qty: fromScaled(trade.qty.value, 4),
    method,
    premium: trade.premium_paise === undefined ? "" : fromScaled(trade.premium_paise, 2),
    rate: rate === undefined ? "" : fromScaled(rate, 2),
  };
}

function initialForm(props: BookingEditorProps): FormState {
  if (props.mode.kind === "edit") {
    const trade = props.mode.trade;
    const gst = autoGst(findParty(props.parties, String(trade.counterparty_id)));
    return formFromTrade(trade, { gst, bookingDate: props.businessDate, note: "" });
  }
  return {
    party: "",
    gst: "",
    side: "",
    commodity: "",
    qty: "",
    method: "reference",
    premium: "",
    rate: "",
    bookingDate: props.businessDate,
    note: "",
  };
}

function scaledError(error: Extract<Scaled, { ok: false }>["error"], scale: number): string {
  if (error === "scale") return `Use at most ${scale} decimal places.`;
  if (error === "range") return "This number is too large.";
  return "Enter a number.";
}

/** Parses a money input. null means empty or invalid (the error is recorded). */
function amount(
  text: string,
  stored: string | undefined,
  errors: Errors,
  key: "premium" | "rate",
  allowNegative: boolean,
): bigint | null {
  if (text.trim() === "") {
    // TradePatch cannot null a field (assumption 8): refuse rather than drop it silently.
    if (stored !== undefined) errors[key] = "A saved amount cannot be cleared here.";
    return null;
  }
  const parsed = toScaled(text, 2);
  if (!parsed.ok) {
    errors[key] = scaledError(parsed.error, 2);
    return null;
  }
  if (!allowNegative && parsed.value < 0n) {
    errors[key] = "The rate cannot be negative.";
    return null;
  }
  return parsed.value;
}

function build(form: FormState, trade: Trade | null, parties: Party[], commodities: Commodity[]): Built {
  const errors: Errors = {};
  const party = findParty(parties, form.party);
  const gst = party?.gstCompanies.find((g) => String(g.id) === form.gst);
  const commodity = findCommodity(commodities, form.commodity);
  const side = form.side === "buy" || form.side === "sell" ? form.side : null;
  if (!party) errors.party = "Choose a nickname.";
  if (party && !gst) errors.gst = "Choose the legal company for this booking.";
  if (!side) errors.side = "Choose a direction.";
  if (!commodity) errors.commodity = "Choose a metal.";
  if (!form.bookingDate) errors.bookingDate = "Enter the booking date.";

  let qty: bigint | null = null;
  if (form.qty.trim() === "") {
    errors.qty = "Enter the nominal quantity.";
  } else {
    const parsed = toScaled(form.qty, 4);
    if (!parsed.ok) errors.qty = scaledError(parsed.error, 4);
    else if (parsed.value <= 0n) errors.qty = "Quantity must be greater than 0.";
    else qty = parsed.value;
  }

  const premium = amount(form.premium, trade?.premium_paise, errors, "premium", true);
  const rf = rateField(form.method);
  let rate: bigint | null = null;
  if (form.method === "outright" && form.rate.trim() === "") {
    errors.rate = "Enter the GST-inclusive rate for an outright booking.";
  } else {
    rate = amount(form.rate, trade?.[rf], errors, "rate", false);
  }

  if (Object.keys(errors).length > 0 || !party || !gst || !commodity || !side || qty === null) {
    return { ok: false, errors };
  }

  const pricing_type = form.method === "outright" ? "OUTRIGHT" : rate === null ? "UNFIXED_MCX_LATER" : "FIXED_MCX";
  const qtyBody = { value: qty.toString(), unit_code: commodity.base_unit };
  const create: TradeCreate = {
    side,
    pricing_type,
    trade_type: "standard",
    counterparty_id: party.id,
    commodity_id: commodity.id,
    qty: qtyBody,
  };
  if (premium !== null) create.premium_paise = premium.toString();
  if (rate !== null) create[rf] = rate.toString();

  // FR-30: the patch carries only contract fields that differ from the loaded trade.
  const patch: TradePatch = {};
  if (trade) {
    if (trade.side !== side) patch.side = side;
    if (trade.pricing_type !== pricing_type) patch.pricing_type = pricing_type;
    if (trade.counterparty_id !== party.id) patch.counterparty_id = party.id;
    if (trade.commodity_id !== commodity.id) patch.commodity_id = commodity.id;
    if (trade.qty.unit_code !== qtyBody.unit_code || BigInt(trade.qty.value) !== qty) patch.qty = qtyBody;
    if (premium !== null && !sameScaled(trade.premium_paise, premium)) patch.premium_paise = premium.toString();
    if (rate !== null && !sameScaled(trade[rf], rate)) patch[rf] = rate.toString();
  }

  const extras: SaveExtras = { gstCompanyId: gst.id, bookingDate: form.bookingDate, note: form.note };
  return { ok: true, create, patch, extras };
}

function sameExtras(a: SaveExtras, b: SaveExtras | null): boolean {
  return b !== null && a.gstCompanyId === b.gstCompanyId && a.bookingDate === b.bookingDate && a.note === b.note;
}

function problemErrors(problem: Problem): { errors: Errors; unmapped: string[] } {
  const errors: Errors = {};
  const unmapped: string[] = [];
  for (const f of problem.fields ?? []) {
    const key = PATH_FIELD[f.path.replace(/^[/$.]+/, "").split(/[./[]/)[0]];
    if (key) errors[key] = `Rejected by the server (${f.rule}).`;
    else unmapped.push(`${f.path}: ${f.rule}`);
  }
  return { errors, unmapped };
}

function noticeLead(form: FormState, commodity: Commodity | undefined): string {
  if (!commodity?.packageQty) return "";
  const parsed = toScaled(form.qty, 4);
  if (!parsed.ok || parsed.value <= 0n) return "";
  const pkg = BigInt(commodity.packageQty);
  const whole = parsed.value / pkg;
  const rest = parsed.value % pkg;
  const noun = commodity.packageName.split(" ").pop()?.toLowerCase() ?? "";
  const restText = rest > 0n ? ` + ${fromScaled(rest.toString(), 4)}${commodity.base_unit}` : "";
  return `${fromScaled(parsed.value.toString(), 4)}${commodity.base_unit} ${commodity.name.toLowerCase()} = ${whole} nominal ${noun}${whole === 1n ? "" : "s"}${restText}. `;
}

function productLabel(c: Commodity): string {
  return c.packageQty ? `${c.packageName} · ${fromScaled(c.packageQty, 4)}${c.base_unit} nominal` : c.packageName;
}

export function BookingEditor(props: BookingEditorProps) {
  const { parties, commodities, save } = props;
  const uid = useId();
  const [trade, setTrade] = useState<Trade | null>(props.mode.kind === "edit" ? props.mode.trade : null);
  const [form, setForm] = useState<FormState>(() => initialForm(props));
  const [savedExtras, setSavedExtras] = useState<SaveExtras | null>(() => {
    if (props.mode.kind !== "edit") return null;
    const built = build(form, props.mode.trade, parties, commodities);
    return built.ok ? built.extras : null;
  });
  const [errors, setErrors] = useState<Errors>({});
  const [banner, setBanner] = useState<Banner>(null);
  const [saving, setSaving] = useState(false);
  const pending = useRef(false);

  const party = findParty(parties, form.party);
  const commodity = findCommodity(commodities, form.commodity);

  const set = (key: keyof FormState) => (value: string) => setForm((f) => ({ ...f, [key]: value }));
  const onParty = (value: string) =>
    setForm((f) => {
      const next = findParty(parties, value);
      const keep = next?.gstCompanies.some((g) => String(g.id) === f.gst) ?? false;
      return { ...f, party: value, gst: keep ? f.gst : autoGst(next) };
    });

  const errorId = (key: FieldKey) => `${uid}-${key}-error`;
  const aria = (key: FieldKey) =>
    errors[key] ? { "aria-invalid": true, "aria-describedby": errorId(key) } : { "aria-invalid": false };
  const fieldError = (key: FieldKey) =>
    errors[key] ? (
      <span className="field-error" id={errorId(key)}>
        {errors[key]}
      </span>
    ) : null;

  async function onSubmit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    if (pending.current) return;
    const built = build(form, trade, parties, commodities);
    if (!built.ok) {
      setErrors(built.errors);
      setBanner(null);
      return;
    }
    setErrors({});
    let req: SaveRequest;
    if (trade) {
      if (Object.keys(built.patch).length === 0 && sameExtras(built.extras, savedExtras)) {
        setBanner({ kind: "info", text: "No changes to save." });
        return;
      }
      req = { kind: "patch", id: trade.id, ifMatch: trade.version, body: built.patch, extras: built.extras };
    } else {
      req = { kind: "create", body: built.create, extras: built.extras };
    }

    pending.current = true;
    setSaving(true);
    setBanner(null);
    let result: SaveResult | null;
    try {
      result = await save(req);
    } catch {
      result = null;
    }
    pending.current = false;
    setSaving(false);

    if (result?.ok === true) {
      const saved = result.trade;
      setTrade(saved);
      setSavedExtras(req.extras);
      setForm((f) => formFromTrade(saved, { gst: f.gst, bookingDate: f.bookingDate, note: f.note }));
      setBanner({ kind: "success", text: "Booking saved." });
    } else if (result?.ok === false && result.problem) {
      const mapped = problemErrors(result.problem);
      setErrors(mapped.errors);
      const extra = mapped.unmapped.length > 0 ? ` (${mapped.unmapped.join("; ")})` : "";
      setBanner({ kind: "error", text: problemMessage(result.problem) + extra });
    } else {
      setBanner({ kind: "error", text: REJECTED_MESSAGE });
    }
  }

  return (
    <section className="booking-editor">
      <h2>{trade ? "Edit booking · SCR-07" : "New booking · SCR-07"}</h2>
      {trade ? (
        <p className="muted">
          {trade.ref} · version {trade.version}
        </p>
      ) : null}
      <form noValidate onSubmit={onSubmit}>
        <div className="formgrid">
          <label>
            Nickname
            <select value={form.party} onChange={(e) => onParty(e.target.value)} {...aria("party")}>
              <option value="">Choose…</option>
              {parties.map((p) => (
                <option key={p.id} value={String(p.id)}>
                  {p.display_name}
                </option>
              ))}
            </select>
            {fieldError("party")}
          </label>
          <label>
            Legal company
            <select value={form.gst} onChange={(e) => set("gst")(e.target.value)} {...aria("gst")}>
              <option value="">Choose…</option>
              {(party?.gstCompanies ?? []).map((g) => (
                <option key={g.id} value={String(g.id)}>
                  {g.name}
                </option>
              ))}
            </select>
            {fieldError("gst")}
          </label>
          <label>
            Direction
            <select value={form.side} onChange={(e) => set("side")(e.target.value)} {...aria("side")}>
              <option value="">Choose…</option>
              <option value="sell">SALE</option>
              <option value="buy">PURCHASE</option>
            </select>
            {fieldError("side")}
          </label>
          <label>
            Metal
            <select value={form.commodity} onChange={(e) => set("commodity")(e.target.value)} {...aria("commodity")}>
              <option value="">Choose…</option>
              {commodities.map((c) => (
                <option key={c.id} value={String(c.id)}>
                  {`${c.name} · ${c.priceBasis}`}
                </option>
              ))}
            </select>
            {fieldError("commodity")}
          </label>
          <label>
            {`Nominal quantity${commodity ? ` (${commodity.base_unit})` : ""}`}
            <input
              type="number"
              min="0"
              step="0.0001"
              value={form.qty}
              onChange={(e) => set("qty")(e.target.value)}
              {...aria("qty")}
            />
            {fieldError("qty")}
          </label>
          <label>
            Product
            <select value={form.commodity} onChange={(e) => set("commodity")(e.target.value)}>
              <option value="">Choose…</option>
              {commodities.map((c) => (
                <option key={c.id} value={String(c.id)}>
                  {productLabel(c)}
                </option>
              ))}
            </select>
          </label>
          <label>
            Pricing method
            <select value={form.method} onChange={(e) => set("method")(e.target.value)} {...aria("method")}>
              <option value="reference">Reference Rate + premium</option>
              <option value="outright">Outright GST-inclusive rate</option>
            </select>
            {fieldError("method")}
          </label>
          <label>
            Premium / discount (₹ per basis)
            <input
              type="number"
              step="0.01"
              value={form.premium}
              onChange={(e) => set("premium")(e.target.value)}
              {...aria("premium")}
            />
            {fieldError("premium")}
          </label>
          <label>
            Confirmed Reference Rate (optional)
            <input
              type="number"
              min="0"
              step="0.01"
              placeholder="Leave blank if pending"
              value={form.rate}
              onChange={(e) => set("rate")(e.target.value)}
              {...aria("rate")}
            />
            {fieldError("rate")}
          </label>
          <label>
            Booking date
            <input
              type="date"
              value={form.bookingDate}
              onChange={(e) => set("bookingDate")(e.target.value)}
              {...aria("bookingDate")}
            />
            {fieldError("bookingDate")}
          </label>
          <label className="wide">
            Reference or note
            <textarea rows={2} value={form.note} onChange={(e) => set("note")(e.target.value)} />
          </label>
        </div>
        <p className="notice">
          {noticeLead(form, commodity)}
          {NOTICE_REST}
        </p>
        <button className="primary" type="submit" disabled={saving}>
          Save booking
        </button>
        {banner ? (
          <p className={`banner ${banner.kind}`} role={banner.kind === "error" ? "alert" : "status"}>
            {banner.text}
          </p>
        ) : null}
      </form>
    </section>
  );
}

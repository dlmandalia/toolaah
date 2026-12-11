import type { Problem, Trade, TradeCreate, TradePatch } from "../../api/gen";

export type GstCompany = { id: number; name: string };

export type Party = {
  id: number;
  /** Nickname shown in the Nickname select. */
  display_name: string;
  gstCompanies: GstCompany[];
};

export type Commodity = {
  id: number;
  name: string;
  base_unit: string;
  /** Price-basis label, e.g. "₹/kg". */
  priceBasis: string;
  /** Package description, e.g. "Silver peti" or "Gold 100g bar". */
  packageName: string;
  /** Package size as a string i64 at 1e-4 of `base_unit`, or null when sold loose. */
  packageQty: string | null;
};

/** Values the contract has no field for; they travel beside the body (M00 CR later). */
export type SaveExtras = {
  gstCompanyId: number;
  bookingDate: string;
  note: string;
};

export type SaveRequest =
  | { kind: "create"; body: TradeCreate; extras: SaveExtras }
  | { kind: "patch"; id: number; ifMatch: number; body: TradePatch; extras: SaveExtras };

export type SaveResult = { ok: true; trade: Trade } | { ok: false; problem: Problem };

export type SaveFn = (req: SaveRequest) => Promise<SaveResult>;

export type BookingEditorProps = {
  mode: { kind: "create" } | { kind: "edit"; trade: Trade };
  parties: Party[];
  commodities: Commodity[];
  /** ISO date used as the default Booking date. */
  businessDate: string;
  save: SaveFn;
};

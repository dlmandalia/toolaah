# ADR-010: One trade entity; side = buy | sell; counterparties are one party table
Status: accepted (Dipen 00:11 IST via Hanuman; spot must-have 00:12; spot = pricing method only, 00:16) · ratify at G3
Date: 2026-11-27 (IST) · Stage: G2/G3 input · Decider: Dipen, recorded by Lakshmana
Supersedes: the booking-vs-purchase and client-vs-supplier split in ADR-004 and `no-excel-structure.md` §1.1-1.2 (`booking`, `purchase`, `supplier`). The ADR-004 rules stay: one row per booking, one allocation row per peti/bar, delivered/pending from a view.

## Context
Sales (Silver/Gold Booking) and purchases (Purchase Silver/Gold) use almost the same columns and logic. Evidence and types: `trade-types.md`. A client booking was once typed as a purchase and moved (serial 106, Purchase Silver r7), so the sides must be easy to correct. Dipen 00:16: **spot is only a pricing method**. Delivery, DO, part-delivery, pending and allotment are identical to a normal trade. The delivery date is told to the supplier the same way it is told to a client.

## Decision
- **Side naming (Dipen's view):** `buy` = we buy from a supplier; `sell` = we sell to a client. WA intent `sale_booking` = `side=sell`; `purchase` = `side=buy`.
- **One `trade` table:** `trade_id`, `side`, `trade_type` / flow (NORMAL, INCOMPLETE, …), `pricing_type` (FIXED_MCX, UNFIXED_MCX_LATER, OUTRIGHT, SPOT_USD), `counterparty_id`, `commodity_id`, `qty` (base unit, never split), optional `qty_packages`, rate fields for that `pricing_type`, `promised_date`, `version`, status. Display refs stay per side: sell `#108`, buy `P-031`; serials are per commodity and side, never reused, VOID keeps its number.
- **Pricing vs flow are separate.** `pricing_type` only sets how the rate is computed. It never changes the delivery path. A later PRICE_FIX fills MCX on an UNFIXED_MCX_LATER trade; it is an action, not a type.
- **Status** `OPEN → PART_DELIVERED → DELIVERED` is set from the view for both sides (7 booked, 4 in = PART_DELIVERED, 3 pending, clients and suppliers alike). Price state `OPEN_UNPRICED → OPEN_PRICED` is separate (UNFIXED_MCX_LATER starts unpriced; FIXED_MCX, OUTRIGHT and SPOT_USD start priced).
- **`party`** covers clients and suppliers. A `party_role` row (party, role = client | supplier) gives the role per relationship; one party may hold both. The `supplier` table is dropped. Legal entity and excess stay as before.
- **`allocation`**, one row per bar, for both sides, whatever the `pricing_type`. Sell: bar → trade, ends RELEASED. Buy: bar received against the trade (stock-in), ends RECEIVED. `delivered`, `pending`, `unallocated` come from one view over `trade` + `allocation`.
- **DO and invoice** link by `trade_id`, whatever the side or pricing. Sell: our tax invoice (imported). Buy: the supplier invoice (imported, e.g. CB/26-27/00662). Short/extra weight (SETTLE) uses the same rule on both sides (fix at delivery-day rate, SC-8).
- **Tax by side:** `tax_profile` per trade (GST rate, withholding kind and rate). Today's sheets deduct 0.1% on both sides; the DB adds TCS on sales. Rates stay config, snapshot per trade.
- **Side correction** = reversing entry plus a new trade on the other side. The old serial stays VOID. Both sides need this path.

## SPOT_USD (pricing only, both sides, must-have)
`pricing_type=SPOT_USD` holds: `spot_usd_oz`, `spot_prem_usd_oz`, `fx_usd_inr`, `duty_inr_per_unit` (INR/kg silver, INR/10 g gold), and the commodity profile constants (silver 5000 and 155.5174; gold 32.12 and /100, set per commodity in Settings, versioned). Rate = (spot + premium) × constant × FX + duty; GST on top. All inputs are fixed at deal time, so there is no price-fix step and the trade is born `OPEN_PRICED`. FX is typed per trade; the last value is only a prefill. **No separate spot flow:** delivery, DO, part-delivery, pending and allotment are the same as a FIXED_MCX trade. Delivery date is told per trade (DEFAULT S2: default today), including to the supplier. Formula detail: `prev-factory/06-PRICING-AND-FORMULA-RULES.md` (Spot). Sheet evidence: Purchase Silver r2-4 (AMS) only; no live sell sample.

## Defaults (Dipen skipped 00:16; he may change; marked DEFAULT)
- **S1:** Purchase Silver r2-4 (dated 29-11-2026) are test rows, not migrated.
- **S2:** delivery date per trade, default today (same as a normal trade).
- **S3:** a spot sale uses the same fields as a spot buy.
- **S4 (Dipen 00:18 IST):** spot purchases carry TDS only, no TCS. TDS rate stored on party master (default 0.10%; some parties 0.05%), editable per trade. Base = duty-inclusive value (DEFAULT).

## Impact
- **Walkthrough** (`walkthrough-booking.md`): payload `intent: sale_booking` becomes `"side": "sell"` plus `pricing_type`; `POST /v1/bookings` becomes `POST /v1/trades`; tables `booking` → `trade`. A WA text with no side word defaults to `sell` for known clients; "purchase", "buy from", "AMS Order Confirmed" mean `buy`. Ambiguous side: ask, do not write.
- **PRD/BRD owners:** FR rows that name "booking" or "purchase" need `trade`; add SPOT_USD as a `pricing_type` (not a new flow); the old "Spot out of v1" default (prev-vs-new-gap row 17) is reversed. Not edited here.
- **Migration:** SB rows → `side=sell`; PS/PG rows → `side=buy`; PS r8 → INCOMPLETE; PS r2-4 skipped (DEFAULT S1).

## Consequences
One code path, one set of tests per flow, shared by every `pricing_type`. Gaps to fill with a sample from Dipen: sell SPOT_USD, sell with unknown party, OUTRIGHT buy, PRICE_FIX on a buy, stop-sell order. Rejected: a separate spot flow; a separate `purchase` table; a separate supplier table.

## Evidence / links
`trade-types.md`; live sheet tabs Purchase Silver/Gold (read-only, 00:14 IST); `/workspace/bullion/shabari/dump_Purchase_Silver.txt`; `/workspace/bullion/export/lks-bullion-chat.txt`.

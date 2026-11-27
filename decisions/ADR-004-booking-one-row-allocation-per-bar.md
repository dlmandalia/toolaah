# ADR-004: A booking is one row; allocation is one row per bar
Status: accepted
Date: 2026-11-26 (IST) · Stage: G1 (pre-BRD input; ratify at G3) · Decider: Dipen (answers via Hanuman 22:39 / 22:40 IST), recorded by Lakshmana
## Context
The sheet split partly delivered bookings into pending-portion rows. Dipen 20:55 IST confirmed: partial delivery keeps the booking as **one row** (e.g. silver #101, 7 peti), never split. Dipen 22:49: gold and silver share this rule (precious metals, one path; units in ADR-007). Guha 22:39: bars can be weight-only; delivery date = physical handover; DELIVERED = physical release; a DO for every delivery; invoice matched by rate.

## Decision
- `booking`: one row per serial with the full booked qty. **No delivered or pending columns.**
- `allocation`: **one row per peti/bar**, linked to the booking serial. States `PREVIEW → COMMITTED → BILLED → RELEASED`, or `REVERSED`.
- **DB view** (never stored, never typed): `allocated_peti`, `delivered_peti` (= `RELEASED` rows), `delivered_kg`, `pending_peti = qty − delivered`, `unallocated_peti`. Booking status `OPEN → PART_DELIVERED → DELIVERED` is **set from the view by the core, not editable**.
- Invariants checked by code and a nightly job: `allocated ≤ qty`; `delivered ≤ allocated`; no bar in two live allocations.
- Worked example (silver #101, 7 peti): take 3 → 3 alloc rows, delivered 3, pending 4, PART_DELIVERED; later 4 more → 7 rows, pending 0, DELIVERED. Excess per lot = actual − package size (silver default 30 kg, a Setting), carried on the **legal-entity + commodity** ledger, in the commodity base unit.
- Allocation: **FIFO by booking date** (serial breaks ties), then minimise the party's carried excess (exact optimiser, ≤ 100 bars). One DO per delivery; several DOs per serial.
- **Weight-only bars:** `bar_no` optional; (`lot`, `seq`) + weight identify a bar. Stock-in blocks if a bar differs from the packing list by more than **±0.001 kg**.
- Money: invoice rate = net (MCX + premium); **GST 3% + TCS 0.1% added**. Invoices are **imported**, linked by rate; never generated or edited.
- **Undo** reverses alloc rows; the booking row stays. A released lot needs an explicit `correct` by a master user (any WA-group member or UI user).

## Consequences
- Import must merge existing sheet split rows back into one booking per serial (migration step M2).
- Sheet column K subtracted 0.1% as TDS; the DB adds TCS. Migration checks totals against imported tax invoices, not sheet K.
- Rejected: `serial + portion` keys; stored delivered/pending; typed status.

## Evidence / links
- `/workspace/bullion/no-excel-structure.md` (§1.2, §1.5 worked example, §5.4)
- `/workspace/bullion/rules/delivery.md`, `/workspace/bullion/rules/withdrawal-reconciliation.md`

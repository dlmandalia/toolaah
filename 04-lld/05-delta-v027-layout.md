# LLD delta v0.27: layout, Files, pack-list, M09/M10/M18 (G4) v0.1, 27-11-26
Nila. Sources: delta v0.3 §3 + §6, T4, modules M38, Closeout. Does not edit `02-layout-w2w3.md` / `02-shared-files.md`. Ids: HLD proposed U2.00+U2.25-36; **U2.00 already owns `waves/W2/**`** (filed, 175-issue pack), so the integrator slot is **U2.37**. W2 **23 -> 37** active (23 + U2.25-38; U2.23 still held). W3 +3 = U3.22-24. Issues 175+17 = **192** (T6). Same boundary rules as `02-layout-w2w3.md` §1. `check_owned_paths` will need these `owned_paths` when Lakshmana files issues; this file is the contract.

## 1 Pack-list ask (M20 vs M24)
**M20 opens** the pack-list ask, and only when M16 has emitted a pack-list part (sale is DUE). **M24 never opens** a pack-list ask; it only routes inbound answers to M20, except `settle_prem`, which U2.29 routes **only** to M38 confirm (F12; M20 must not mark that ask ANSWERED). FUTURE / empty-date HOLD (SC-15, B9): M09 `is_due` / `due_state` DUE|FUTURE|HOLD; empty date = hold + ask (B9); M12 skips FUTURE (G13: `trade_delivery_v` pending>0, no new promised_date index); M16 omits the pack-list part; M20 does not open the ask. Units as booked (silver kg, gold g). `peti_count = ceil(kg/30)` **silver only**, recomputed after a cut; gold has no peti (U2.31).

## 2 M09 / M10 / M18
- **M09 (U2.30):** `cut_qty` (set-based qty-down, <= 32 alloc rows, blocked below `delivered_peti`), `is_due`, empty-date hold, Trade DTO optional `due_state`. Called from M38 confirm, not a second money txn.
- **M10 (U2.31):** `peti_count` silver only; recompute on new kg after a cut; gold: no peti.
- **M18 (U2.30 `cut_fence`):** no new public API. Handover / extra-short (G2, G12) **does not write the trade row** (`delivered_peti` / `delivered_qty` come from `trade_delivery_v` over allocation states; version is rechecked only). Therefore **`trade FOR SHARE` applies**. If a later change writes trade (qty/version), take `FOR NO KEY UPDATE` from the start (no SHARE upgrade). Then `allocation FOR UPDATE ORDER BY id` -> recheck `trade.version` + `delivered_peti` + row state in the same statement (2005 RELEASED_LOCKED). "In flight" = waiting on the trade lock; no flag. U3.23 covers handover-vs-cut. (G10: HLD still says M18 is read-only; Vishwakarma aligns HLD, no LLD change.)

## 3 W2 units (additions). Each also owns `evidence/<id>/**`.
|id|unit|mod|Files|merge after|
|---|---|---|---|---|
|U2.37|integrator (HLD U2.00 remap)|M00/M38|`crates/toolaah-notes/Cargo.toml`, `crates/toolaah-notes/src/lib.rs`, `contracts/sql/0200_note.sql`, `contracts/sql/0201_do_number.sql`, `contracts/ports/m38_notes.rs`, `contracts/events/note.yaml`. Takeovers: §5. W1 crates: no lib.rs edit (generated registry; feature units add a new src/<feat>/mod.rs only). root workspace, hot-paths, errors, core-v1 ref = M00 CR-027 batch, not Files here|W1 closed|
|U2.25|pure `calc` + goldens|M38|`crates/toolaah-notes/src/calc.rs`, `crates/toolaah-notes/tests/calc.rs`|U2.37|
|U2.26|`NoteService` series, `-Rn`, cancel-burn; B1 CLOSED (D-631): real `resolve_issuer`, no fixture|M38|`crates/toolaah-notes/src/note.rs`, `crates/toolaah-notes/tests/note.rs`|U2.37|
|U2.27|`SettleService` confirm, events, outbox, lock-order test|M38|`crates/toolaah-notes/src/settle.rs`, `crates/toolaah-notes/tests/settle.rs`, `crates/toolaah-notes/tests/lock_order.rs` (confirm, C-2 new-ask, edit/cancel)|U2.25, U2.26, U2.30-32|
|U2.28|notes/settlement/qty-cut routes|M25|`crates/toolaah-core-bin/src/wire/notes.rs`, `crates/toolaah-core-bin/tests/wire_notes.rs`, `contracts/openapi/paths/notes.yaml`|U2.01, U2.27|
|U2.29|route `qty_cut`; resume `settle_prem` only via M38|M24|`crates/toolaah-wa-flow/src/qty_cut/**`, `crates/toolaah-wa-flow/tests/qty_cut/**`|U2.27|
|U2.30|`cut_qty`, `is_due`, empty-date hold; M18 cut fence|M09,M18|`crates/toolaah-trade/src/cut_qty/**`, `crates/toolaah-trade/tests/cut_qty/**`; `crates/toolaah-delivery/src/cut_fence/**`, `crates/toolaah-delivery/tests/cut_fence/**`|U2.37|
|U2.31|`peti_count` silver only|M10|`crates/toolaah-stock/src/peti/**`, `crates/toolaah-stock/tests/peti/**`|U2.37|
|U2.32|FUTURE gate|M12|`crates/toolaah-alloc/src/future_gate/**`, `crates/toolaah-alloc/tests/future_gate/**`|U2.37|
|U2.33|no pack-list part; no pack-list ask|M16,M20|`crates/toolaah-do/src/future_pack/**`, `crates/toolaah-do/tests/future_pack/**`; `crates/toolaah-asks/src/pack_list_gate/**`, `crates/toolaah-asks/tests/pack_list_gate/**`|U2.30, U2.37|
|U2.34|free-text `qty_cut` intent + golden (no fixed words; M30: no new prompt)|M23|`crates/toolaah-wa-parse/src/qty_cut/**`, `crates/toolaah-wa-parse/tests/qty_cut/**`|U2.37|
|U2.35|minimal typst CN/DN PDF (post-COMMIT)|M15|`crates/toolaah-render/src/note_pdf/**`, `crates/toolaah-render/tests/note_pdf/**`|U2.37|
|U2.36|notes list/view|M32|`toolaah-ui/src/screens/notes/**`, `toolaah-ui/tests/notes/**`|U2.10, U2.28|
|U2.38|M16 DO `-Rn` edit (FR-99; Lakshmana 18:54)|M16|`crates/toolaah-do/src/do_number/**`, `crates/toolaah-do/tests/do_number/**`|U2.37 (`0201_do_number.sql`)|

U2.17 remains the only unit that may touch `toolaah-alloc-engine/Cargo.toml`. **G8:** U2.37 owns `contracts/sql/0201_do_number.sql`; **U2.38** is the M16 consumer (DO `-Rn`, FR-99). M38 `[[bench]]` is pre-declared in U2.37 `Cargo.toml`; the bench body is U3.24.

## 4 W3 additions
|id|unit|mod|Files|
|---|---|---|---|
|U3.22|e2e SC-15/16/17, hidden FR-124..128|M36|`tests/e2e/notes/**`, `evidence/U3.22/**`. Defect block **D-60x** (**accepted**, pending Indrajit G4-delta)|
|U3.23|F9 race suite + model-check outputs|M38|`crates/toolaah-notes/tests/race/**`, `ops/model-check-notes/**` (**sole** model-check owner for this delta; own workspace; pin stateright **0.31.0**, vendored `Cargo.lock`; G7). Cases include G1 C-2 order, G2 handover-vs-cut, G11 two edits on one vN -> 1 winner, G11-R single edit succeeds (no 23505). `evidence/U3.23/**`. Defect **D-61x** (**accepted**, pending Indrajit G4-delta)|
|U3.24|F3 / C-1 bench at G-VPS limits + G7|M35|`ops/bench/settle/**`, `crates/toolaah-notes/benches/settle.rs`, `evidence/U3.24/**`. Defect **D-62x** (**accepted**, pending Indrajit G4-delta)|

G7 add-on (plus C1-C6 / G-VPS): U3.24 at RTT p99 40, fsync p99 10, direct: head hold p99 <= 60, txn p99 <= 150, 32-reversal worst case; F17 burst (20 saves + 1 re-allot + 2 settles) UI save p99 <= 500 unchanged. >= 10 interleaved reps, `latency_gate.py`. Outage: BEGIN -> 3001, 0 writes; in-flight COMMIT -> 3006 HELD, retry yields exactly one settlement/note.

## 5 Merge and check_owned_paths
Order: W1 closed -> M00 CR-027 (workspace member, hot-paths, errors 2009/2010, `core-v1.yaml` `$ref`) -> U2.37 -> U2.25/26/30/31/32/33/34/35/38 (disjoint) -> U2.27 -> U2.28/29/36 -> U3.22-24. No takeover of the U2.19 model-check tree, U2.18 bench common, U2.10/11 UI api, or U2.04 trades wire (qty-cut lives in wire/notes.rs). Cross-wave takeovers (Lakshmana 18:47: both OK). **Amend in place, do not recreate.**
|path|from|lands first|owning W2 job|rule|
|---|---|---|---|---|
|`crates/toolaah-notes/src/lib.rs`|U0.9 (merged)|W0 scaffold / CR-027 stub|**U2.37**|amend in place, do not recreate|
|`contracts/ports/m38_notes.rs`|U0.7|lands in W0 first|**U2.37**|amend in place, do not recreate|

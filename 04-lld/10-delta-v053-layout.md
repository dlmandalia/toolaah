# LLD W2/W3 delta v0.53: layout, units, owned paths v0.2, 03-12-26
Nila. Part of `10-delta-v053-*`. Baseline: W2 **52** active (23 + U2.25-53; U2.23 held), W3 +U3.22-30, issues **213**. This delta: W2 **+2** (U2.54-55) → **54 active**; W3 **+1** (U3.31); issues 213+3 = **INDEX 216** (CR-034 does not increment INDEX). `tasks.md` T054-T055, T131, **not fed until G4-delta v0.53 PASS**. HLD §6 / Lakshmana 18:34 said '1 task'; HLD §3 proposes **three units** — **this LLD follows the HLD units** and notes the mismatch. No new table.

No W0/W1 `lib.rs` edits; new `src/<feat>/**` only. Every unit also owns `evidence/<id>/**`. `GET /pending` and `crates/toolaah-read/src/views/**` (U1.65) are untouched. View + immutability trigger: **0209** `CREATE OR REPLACE` (data.md §1).

**Takeovers:** none. U2.54 does not take `src/views/**`, `0202_party_contact.sql`, or `crates/toolaah-delivery/src/extra_short/**`.

**CR-034** (U1.41, **approved**, per Lakshmana ruling, relayed, **18:41**): no existing short-close row in U1.41 extra_short schema (data.md §1 search), so the stamp path is required. No meta `owned_paths` (U1.41 already owns `extra_short/**`). Hook in that tree: same txn as the short-close credit, after `trade FOR UPDATE`, `WHERE closed_short_at IS NULL`. U2.54 does **not** own a `closed_short_stamp/` crate path.

## Units
|id|title|mod|owned_paths|tests|budget|depends_on|
|---|---|---|---|---|---|---|
|U2.54|M26+M25+M05 query, route, JID lookup, 0209 view|M26|`contracts/sql/0209_trade_delivery_closed_short.sql`, `contracts/openapi/paths/pending_delivery.yaml`, `crates/toolaah-read/src/pending_delivery/**`, `crates/toolaah-read/tests/pending_delivery/**`, `crates/toolaah-party/src/jid_lookup/**`, `crates/toolaah-party/tests/jid_lookup/**`, `crates/toolaah-core-bin/src/wire/pending_delivery.rs`, `crates/toolaah-core-bin/tests/wire_pending_delivery.rs`|predicate + GROUPING n1; `incomplete_qty=SUM(pending)` (m1); param $party_id; 400 2026 on HTTP date/party params only; WA grammar → help not 400 (m3); JID 0/`lks_group`/1/2+ (2027+FR-2) + **R11b**; dest_jid in same RR txn (m2); timeout or semaphore >2 s → 3007 no partial; additive view + FR-17 + R4; lint no FOR SHARE/UPDATE on this path|budgets §1 M26/M05/M25|W1, U1.65, U2.40, U1.41, **CR-034**|
|U2.55|M32+M22 render|M32|`toolaah-ui/src/screens/pending_delivery/**`, `toolaah-ui/tests/pending_delivery/**`, `crates/toolaah-notify/src/pending_delivery/**`, `crates/toolaah-notify/tests/pending_delivery/**`|per-party buy/sell, working, INCOMPLETE flag, 'No date' last (n1), no date control; dashboard all parties; WA body uses the filtered snapshot; help text for non-grammar|budgets §1 M32/M22|U2.54|
|U3.31|M26+M36 e2e, 5-yr benches, locks, EXPLAIN|M36|`tests/e2e/pending_delivery/**`, `ops/bench/pending_delivery/**`, `crates/toolaah-read/tests/pending_delivery_g7/**`|PRD fixture; short-closed excluded; FR-17 all rows incl. `short_closed_qty`; R4 reader regression; grand==SUM under concurrent writes (RR); GROUPING No-date (n1); HTTP 400 on date params; WA help not 400; A JID cannot read B; R11b; timeout + acquire-miss 3007 (n2); `pg_locks` as data.md §5; EXPLAIN both plans; p50/p95/p99 all-party **and** party-filtered (n3); **burst20 concurrent with** `bench_supersede_txn` / `bench_escalate_txn` (M2, write p99 and head-hold stay in gate); CR-034 stamp same-txn + idempotent + trigger; p95<=1 s else ADR|benches G7; e2e < 2 min|U2.54, U2.55, CR-034|

## G7 (HLD §2 + G3 n1–n3 + R1)
1. 5-yr p50/p95/p99; p95 <= 1 s or ADR (m5), all-party **and** party-filtered (n3); non-queued p95 <= 1 s under M2.
2. Identity under concurrent writes (RR); short-closed excluded; FR-17 with `short_closed_qty` on all rows; R4 readers.
3. EXPLAIN captured (both plans).
4. `pg_locks` as data.md §5 (no row locks; AccessShare expected).
5. JID A cannot read B; HTTP 400 on date params; 2027 paths; R11b; WA help not 400.
6. GROUPING 'No date' does not merge (n1). Timeout or acquire > 2 s → 503 3007, no partial (n2).
7. `bench_pending_delivery_burst20` **concurrent** with v0.48 write benches; write p99 and head-hold p99 stay in those gates (M2).
8. CR-034: stamp in the short-close txn, idempotent, trigger immutable.
9. Exit (G5, not G4): Dipen's first-hand confirm of FR-157 meaning (HLD; gates.md 18:33).

## Self-check (before Indrajit G4)
Read-only txn takes no row locks · RR snapshot identity + all-row FR-17 · 2 s timeout/acquire > p99, p95 1 s, 3007 never partial · JID authz not bypassable; R11b; dest_jid in same txn · WA grammar, free text → help · view additive, R4, short_closed_qty · EXPLAIN recorded · HTTP 400 on date params · codes only in `00-error-codes-2.md` · burst20 vs write gates · each file < 8 KB.

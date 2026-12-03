# LLD W2/W3 delta v0.53: pending-delivery report data + query v0.2, 03-12-26
Nila. Source: HLD v0.3, PRD reports **v0.55** FR-157. Rulings, per Lakshmana ruling, relayed, gates.md **18:34** / **18:35** (G3 PASS) / **18:41** (M1 = **CR-034** approved; M2 accepted). Indrajit G3 n1–n3; G4 R1 M1–M2, m1–m3 (this v0.2). Siblings: `10-delta-v053-{api,budgets,layout}.md`. No new table, no stored OPEN|PART_DELIVERED|DELIVERED column (ADR-004).

## 1 FR-56 source + view — `contracts/sql/0209_trade_delivery_closed_short.sql`
**Prefer existing short-close row (Lakshmana 18:41).** Searched U1.41 `extra_short` (port-against-mocks, no SQL), `00-contracts-db-domain.md` (no short-close table; `excess_entry` is FR-86/87), `00-contracts-db-ledger.md`, `contracts/sql`, event kinds: **no short-close row exists**. Therefore the close source is **`trade.closed_short_at timestamptz NULL`**, not a stored status. **CR-034** (U1.41, approved 18:41): in the **same txn** as the existing short-close credit, after its `trade FOR UPDATE` (F8 trade slot; no new lock; not SHARE — this path writes trade), `UPDATE trade SET closed_short_at = clock_timestamp() WHERE id = $id AND closed_short_at IS NULL` (idempotent). Trigger `trg_trade_closed_short_immut` (0209, U2.54): once `closed_short_at` is set, it is immutable (UPDATE/clear rejected, `P0001`).

View is `CREATE OR REPLACE`, **additive** columns + formula (no drop/rename; U2.54 owns 0209 only, not U1.65 `010[0-4]_*.sql` / `src/views/**`):
- `closed_short boolean` = `trade.closed_short_at IS NOT NULL`
- `short_closed_qty` = `CASE WHEN closed_short THEN qty - delivered_qty ELSE 0 END`
- `pending` = `qty - delivered_qty - short_closed_qty` (0 when closed_short)
- `status` still derived from pending (short-closed → DELIVERED)
Non-short-closed rows keep the same pending and status as today. All rows: `delivered_qty + pending + short_closed_qty = qty` (FR-17).

**Backfill:** no existing credit record to migrate; 0209 backfill is a **0-row no-op**. If a short-credit row is later added to the schema before 0209 runs, backfill `closed_short_at` from that record `WHERE closed_short_at IS NULL`.

**R4 — every `pending`/`status` reader (before → after):**
|reader|before|after|
|---|---|---|
|`trade_delivery_v` itself (domain §3)|`pending = qty - delivered`; status from pending|formula above; +`closed_short`, +`short_closed_qty`; non-short rows unchanged|
|M12 / U2.32 due-scan `pending > 0 AND status IN ('OPEN','PART_DELIVERED')` + due predicate|a leftover short remainder could appear as PART_DELIVERED|`pending=0`, status DELIVERED, excluded (correct)|
|`GET /pending`, `v_pending` (U1.65)|if it uses view pending, leftover listed as pending|those rows leave the list (`pending=0`); route unchanged|
|`v_trade_position`, `v_dashboard_party_period` (U1.65)|same if they use view pending|`pending=0` on short-closed; must not recompute `qty-delivered`|
|M18 / U2.30 `cut_fence`|reads `delivered_peti`/`delivered_qty`; handover `FOR SHARE`, no trade write|`delivered_*` unchanged; short-close path is CR-034 (`FOR UPDATE` + stamp)|
|M09 `cut_qty`|blocked below `delivered_peti`|unchanged (not pending)|
|M38 settle / DN (05-/09-delta)|stored refs, `delivered_peti` / amounts; not view pending|unchanged|

## 2 Predicate (verbatim HLD v0.3)
Effective filter: `NOT void AND NOT closed_short AND pending > 0`.

Predicate: `trade.void` is false and view `closed_short` is false and view `pending > 0`: any undelivered non-void trade that is not FR-56 short-closed, including INCOMPLETE, empty `promised_date`, and FUTURE dates (not the M12 `promised_date <= today_ist` due-scan). Out: VOID; `DELIVERED` (`pending = 0`); FR-56 short-closed (Lakshmana 18:34: pending 0, excluded — closed = nothing left to deliver).

A trade closed short under FR-56 (`closed_short`, e.g. booked 7, delivered 6.8) is absent from every date/'No date' row and from that section's booked, delivered, pending, and working line.

## 3 GROUPING SETS (verbatim HLD v0.3) + n1 + m1
One statement: `GROUPING SETS` of `(party_id, promised_date, commodity_id, side)`, `(party_id, commodity_id, side)`, `(party_id, side)`, `(side)` so date rows, section working/totals, and grand-per-side are one scan and grand=sum is structural (`promised_date` NULL is the 'No date' set). `party_id` = `trade.counterparty_id`. Optional param: `counterparty_id = $party_id` (parameterised; omitted for staff/dashboard; never from query params).

**n1:** Select `GROUPING(promised_date) AS g_date` (and `g_party`, `g_commodity`). **'No date' row = `g_date=0 AND promised_date IS NULL`**. Rollup / working / grand = `g_date=1`. Same for `party_id` / `commodity_id`. Omit 'No date' when pending is 0. Date/'No date' rows carry `incomplete_qty` = **`SUM(pending)` where `trade_type='INCOMPLETE'`**, not `SUM(qty)` (m1). Do not add across commodities or units (ADR-007). Buy and sell are never netted.

## 4 Invariant (same RR snapshot)
Over **predicate rows** only: `SUM(qty) - SUM(delivered_qty) = SUM(pending)`. That pending equals dated rows + 'No date'. Grand per side equals the sum of that side's party-section pendings. Over **all** view rows: `SUM(qty) - SUM(delivered_qty) - SUM(short_closed_qty) = SUM(pending)` (FR-17, M1). PRD v0.55 fixture (A sell 100−35=65, dates + No date 5, A buy 30 apart, B in its section, A asks only A) unchanged. G7: 'No date' 5 must not merge into the section total (n1).

## 5 Read txn (m3/m4 + n2 + M2)
One `SET TRANSACTION READ ONLY, ISOLATION LEVEL REPEATABLE READ` txn on C1 holds actor lookup (`party_contact` + `dest_jid` class, **no row locks**, m2) and the GROUPING SETS query. No `FOR SHARE`/`FOR UPDATE`. No net I/O. No `ledger_head`. `SET LOCAL statement_timeout = '2s'`. M26 report **semaphore = 2**; acquire **≤ 2 s** else **503 3007** (in-process, not `pg_advisory_lock`). Timeout or queue miss: abort, **never partial totals**; WA retry text; FR-2 (n2).

**Locks:** no row-lock clause. U3.31 `pg_locks` as `toolaah_app`: no row-level / write locks. Relation `AccessShareLock` from SELECT is expected. Semaphore is not a DB lock.

## 6 Index (m5 + n3)
No new index unless U3.31 5-yr p95 > 1 s (NFR-2). Until then, W0 `trade(commodity_id, side, price_state) WHERE NOT void`. **n3:** also bench `counterparty_id = $1` (W0 index does not cover it). Either path p95 > 1 s → ADR (stored open flag + partial index, include `counterparty_id` if the party path missed).

## 7 Tests (U3.31 as `toolaah_app`)
R1 short-closed (7 booked, 6.8 delivered) absent from report booked/delivered/pending/working/'No date' · R2 predicate identity + **all-row FR-17** incl. `short_closed_qty`, under concurrent deliveries · R3 GROUPING 'No date' 5 not merged · **R4** each reader in §1 before/after · R5 no FOR SHARE/UPDATE on this path · R6 `pg_locks` as §5 · R7 HTTP any date param → 400 2026, 0 query · R8 HTTP `party_id` of B → 400 2026, A cannot read B · R9 JID A (one party) returns only A · R10 JID 2+ parties → 2027, no data, FR-2 · R11 zero JID hits: outside `lks_group` → 2027+FR-2; inside `lks_group` (class read in the same RR txn) → all parties · **R11b** exactly one party hit, even in `lks_group` → **own party only** · R12 timeout or semaphore wait > 2 s → 503 3007, no partial · R13 EXPLAIN both plans · R14 CR-034 stamp same-txn, idempotent `WHERE IS NULL`, trigger rejects a rewrite · R15 WA free text / unknown command → help, not 400.

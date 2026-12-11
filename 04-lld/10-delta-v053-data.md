# LLD W2/W3 delta v0.53: pending-delivery report data + query v0.5, 03-12-26
Nila. Source: HLD **v0.4**, PRD reports **v0.56** FR-157..159. Rulings, per Lakshmana ruling, relayed, gates.md **18:34** / **18:41** (CR-034) / **18:48** (2028) / **23:27** (stamp on settle only; FR-158/159). Vishwakarma 23:30; Indrajit G3 HLD v0.4 **PASS 23:30** (carries **p1, p2**, G7 adds). Write path: `10-delta-v053-txn.md`. Siblings: `{api,budgets,layout,txn}.md`. No new table, no stored OPEN|PART_DELIVERED|DELIVERED (ADR-004).

## 1 View — `contracts/sql/0209_trade_delivery_closed_short.sql`
`closed_short` = settled shorts only (FR-159; Lakshmana 23:27). Source **`trade.closed_short_at`** + **`trade.short_closed_qty bigint not null default 0`**, not a stored status. **CR-034** stamps **only** in the FR-159 settle txn (same txn as the M38 FR-127 note). **Do not** stamp on the initial short, nor on FR-158 carry. Until a pick, and after carry, the trade stays open and remains in this report (`pending = qty - delivered_qty`). 2028 applies **only after** that stamp; delivery/allocation on awaiting or carry is still allowed (txn.md).

`CREATE OR REPLACE` is **additive** (U2.54 owns 0209 only, not U1.65 `010[0-4]_*.sql` / `src/views/**`):
- `closed_short boolean` = `trade.closed_short_at IS NOT NULL`
- `short_closed_qty` = `trade.short_closed_qty` (0 unless settled; settle UPDATE writes the pending re-read in that txn, p1)
- `pending` = `GREATEST(qty - delivered_qty - short_closed_qty, 0)` (HLD v0.4; 0 when settled or over-delivered)
- `status` still derived from pending (settled / extra → DELIVERED)
- `short_awaiting_decision` = exists an **OPEN** `ask` kind `carry_settle` for this trade (p2; durable; no stored flag column). Set in the final-short delivery txn; cleared in the pick txn. Carry rows need no special flag (ordinary PART_DELIVERED pending).

**Extra kg (FR-55).** Over-delivery never makes pending < 0. Extra is not a pending row and is not shown as negative pending; over-delivered trades (`pending = 0`) are out, like other fully delivered trades. Extra is billed at the delivery-day rate on the same tax invoice, no new booking.

**Backfill:** no prior settle records; 0209 backfill is a **0-row no-op**. **m4:** `CHECK ((closed_short_at IS NULL) = (short_closed_qty = 0))` on trade (settle step 3 sets both). **CR-038** / 0213 may clear auto-stamps (txn.md §8); 0209 itself stays a no-op backfill.

**R4 — `pending`/`status` readers (before → after):**
|reader|before|after|
|---|---|---|
|`trade_delivery_v`|`pending = qty - delivered`|GREATEST clamp + `short_closed_qty` + `closed_short` + awaiting flag; non-short, non-extra rows unchanged|
|M12 / U2.32 due-scan `pending > 0` + OPEN/PART + due|leftover short could look PART|awaiting + carry stay in if due (`pending>0`); settled and extra `pending=0`, excluded|
|`GET /pending`, `v_pending` (U1.65)|view pending|awaiting + carry still listed; settled + extra leave the list; route unchanged|
|`v_trade_position`, `v_dashboard_party_period`|view pending|same; must not recompute `qty-delivered` (extra would go negative)|
|M18 / U2.30 `cut_fence`|`delivered_*`; handover FOR SHARE|`delivered_*` unchanged; awaiting/carry delivery still allowed; after settle, 2028 (txn.md)|
|M09 `cut_qty`|blocked below `delivered_peti`|unchanged (not pending)|
|M38 settle / DN (05-/09-delta)|stored refs, not view pending|unchanged; FR-159 note is U2.57 (txn.md)|

## 2 Predicate (verbatim HLD v0.4)
Effective filter: `NOT void AND NOT closed_short AND pending > 0`.

Predicate: `trade.void` is false and view `closed_short` is false and view `pending > 0`: any undelivered non-void trade that is not FR-159 settled, including INCOMPLETE, empty `promised_date`, FUTURE dates (not the M12 `promised_date <= today_ist` due-scan), **FR-56 short awaiting a carry/settle pick**, and **FR-158 carry** (PART_DELIVERED, short kg still pending). Out: VOID; `DELIVERED` and over-delivered (`pending = 0`); FR-159 settled shorts (`closed_short`).

A trade settled under FR-159 (`closed_short`, e.g. booked 7, delivered 6.8) is absent from every date/'No date' row and from that section's booked, delivered, pending, and working line.

## 3 GROUPING SETS (verbatim HLD v0.4) + n1 + m1 + working line
One statement: `GROUPING SETS` of `(party_id, promised_date, commodity_id, side)`, `(party_id, commodity_id, side)`, `(party_id, side)`, `(side)` so date rows, section working/totals, and grand-per-side are one scan and grand=sum is structural (`promised_date` NULL is the 'No date' set). `party_id` = `trade.counterparty_id`. Optional param: `counterparty_id = $party_id` (parameterised; omitted for staff/dashboard; never from query params).

**n1:** `'No date' row = g_date=0 AND promised_date IS NULL`. Rollup = `g_date=1`. Same for party/commodity. Omit 'No date' when pending is 0. `incomplete_qty` = **`SUM(pending)` where `trade_type='INCOMPLETE'`**, not `SUM(qty)` (m1). Do not add across commodities or units (ADR-007). Buy and sell are never netted.

**Working line** (HLD v0.4): booked − delivered = pending, with delivered for the identity = `LEAST(actual delivered, booked)` so extra cannot break it.

## 4 Invariant (verbatim HLD, same RR snapshot)
Over predicate rows only (settled shorts and over-delivered trades excluded, so they do not appear in booked, delivered, pending, or the working line): `SUM(qty) - SUM(delivered_qty) = SUM(pending)`. That pending equals dated rows + 'No date'. Grand per side equals the sum of that side's party-section pendings. On predicate rows `short_closed_qty=0` and `pending>0`, so `LEAST` is a no-op (G3 p). Over **all** view rows: `SUM(pending) = SUM(GREATEST(qty - delivered_qty - short_closed_qty, 0))` (GREATEST clamp). Non-extra rows: `delivered_qty + pending + short_closed_qty = qty` (FR-17). PRD v0.56 fixture: A sell 100−35=65 (dates + No date 5), A buy 30 apart, B in its section, A asks only A; **extra 0.2 kg → pending 0 not −0.2**.

## 5 Read txn (n2 + M2 + m2)
One `SET TRANSACTION READ ONLY, ISOLATION LEVEL REPEATABLE READ` txn on C1 holds actor lookup (`party_contact` + `dest_jid` class, **no row locks**) and the GROUPING SETS query. No `FOR SHARE`/`FOR UPDATE`. No net I/O. No `ledger_head`. `SET LOCAL statement_timeout = '2s'`. M26 report **semaphore = 2**; acquire **≤ 2 s** else **503 3007** (in-process, not `pg_advisory_lock`). Timeout or queue miss: abort, **never partial totals**; WA retry text; FR-2. `pg_locks` as `toolaah_app`: no row/write locks; relation AccessShare from SELECT is expected.

## 6 Index (n3)
No new index unless U3.31 5-yr p95 > 1 s. Until then, W0 `trade(commodity_id, side, price_state) WHERE NOT void`. Also bench `counterparty_id = $1`. Either path p95 > 1 s → ADR (stored open flag + partial index, include `counterparty_id` if the party path missed).

## 7 Tests (U3.31 as `toolaah_app`)
R1 FR-159 settled (7 / 6.8) absent from booked/delivered/pending/working/'No date' · **R1b** FR-158 carry same 7/6.8 appears pending **0.2**, PART_DELIVERED · **R1c** FR-56 open ask appears pending and **`short_awaiting_decision`** · **R1d** extra 7 / 7.2 → view pending **0 not −0.2**, absent from report rows · R2 predicate identity + all-row GREATEST identity, under concurrent deliveries · R3 GROUPING 'No date' 5 not merged · **R4** each reader in §1 · R5 no FOR SHARE/UPDATE on this read path · R6 `pg_locks` as §5 · R7 HTTP date param → 400 2026 · R8 HTTP party of B → 400 2026 · R9–R11 / **R11b** actor (api.md) · R12 timeout or semaphore > 2 s → 503 3007, no partial · R13 EXPLAIN both plans · R15 WA free text → help, not 400. Write-path G7 (double settle, fill-then-settle, carry-then-delivery): txn.md, U2.56/U2.57, also run from U3.31.

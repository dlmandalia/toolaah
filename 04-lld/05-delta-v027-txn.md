# LLD delta v0.27: settle txn, lock order, C-1/C-2, claim table (G4) v0.1, 27-11-26
Nila. Sources: delta v0.3 §2.1-2.4, ADR-020 §5-6, ADR-017 F8 (CONFIRMED), Closeout C-1/C-2, ADR-018 F15. Sister files: `05-delta-v027-notes.md`, `-layout.md`, `-budgets.md`. This file is the settle-path claim table (HLD: 00-claim-state = §2.2); W0 `00-claim-state.md` is not edited.

## 1 Lock order (canonical ADR-017 F8 / ADR-020 §6)
`msg_claim -> trade -> receipt -> bar -> allocation -> excess_entry -> doc -> doc_version -> series -> settlement -> note -> note_number -> ask -> outbox -> party -> setting -> ledger_head` (v0.32 slots; this path only inserts outbox, no row lock).
Same-table rows `ORDER BY id`. New names add no reversed pair vs the W0 list. CI lint/test (U2.27 `crates/toolaah-notes/tests/lock_order.rs`) uses this list. W0 copies in db-ledger / budgets-common stay; this file + ADR-017 win for v0.27 paths. Settle/note: `lock_timeout` 1 s/statement, `ledger_head` wait 2 s, pool acquire 1 s; timeout -> rollback (no number) -> 3004 BUSY, same-key retry (F5).

## 2 Confirm steps (one txn; fence first)
Work before BEGIN (F10): parse/intent, `price()` / calc pure in a sync scope. No AI, PDF, network, blob, or M08 in the settle txn. PDF, LKS post (`mentions=[X]`), DO `-Rn` / re-allot are post-COMMIT outbox (F10, F14).
1. Fence: `msg_claim FOR UPDATE` + `attempt_id` of the **answer** claim (not the cut-message claim).
2. `trade FOR UPDATE`.
3. Already-settled (R2-1): `SELECT 1 FROM settlement WHERE ask_id=$a` (or ask <> OPEN) -> rollback, **200 stored, no new ask**. Only then F6: `trade.version` + cuttable qty (>= `delivered_peti`, after alloc lock). Mismatch -> rollback, **new ask**, no number; **C-2** (below).
4. `allocation FOR UPDATE` + set-based qty-down, one UPDATE, <= 32 rows (F3).
5. Plain SELECT of Settings seed (no row lock) **before** this step (G5). Then `series` upsert+lock (`issuer_id` from D-631: booking/invoice issuer, else Settings `default_issuer`; **FY from Clock `today_ist`**, not DB `now()`, G15; notes §4).
6. `settlement` insert (`ask_id NOT NULL UNIQUE`; `cut_msg_id` data only).
7. `note` + `note_number` if amt ≠ 0 (insert **ISSUED**).
8. Ask CAS: `UPDATE ask SET state='ANSWERED' WHERE id=$a AND state='OPEN'` (0 rows -> 2010, rollback).
9. `setting FOR UPDATE` **only if this txn writes** a setting (e.g. first-of-FY seed write); else no setting lock (G5). `msg_claim` DONE (already locked; no new lock) **before head**.
10. Head, **C-1**: 2 RTs (below), then COMMIT (`synchronous_commit=on`, never cancel). Ack at COMMIT return. Note number is **never acked or posted before VPS flush** (F15, model-check).

**Edit/cancel (F4, G6, G11), own txn, same F8 order, no `series.next_no`:** (1) fence: `msg_claim FOR UPDATE` + attempt_id (Idempotency-Key); (2) read note unlocked; (3) `settlement FOR SHARE` (same id, no money rewrite); (4) `note FOR UPDATE` + If-Match (mismatch 2001); **under the lock recheck `status='ISSUED'`** (else 2001) (G11); (5) under the note lock, `rev = max(rev)+1` (edit only); (6) **G11-R edit:** UPDATE old vN -> SUPERSEDED (+version) FIRST, then INSERT new ISSUED `-Rn` + `note_number` (partial UNIQUE is not deferrable; insert-first would 23505). **G11-C cancel:** UPDATE vN -> SUPERSEDED (+version) FIRST, then INSERT CANCELLED reversal with `supersedes_note_id=vN` (takes no `note_number`), then BURN existing `n` (all revs -> BURNED, never reused). Edit-after-cancel or a 2nd cancel on the same vN: recheck fails, 2001. (7) claim DONE before head; (8) head = same C-1 2 RTs; (9) COMMIT. Direction change = cancel + new note. Steps + budget: budgets §1b (same statement count; sum still 72 / head 55). Lint: U2.27 `lock_order.rs`.

## 3 C-1 head step = 2 RTs (carried minor)
Delta prose "one CTE, this path uses 1" is insufficient: hashes need `prev_hash` first. **Real path, still inside the 3-RT / 5 ms cap:**
- RT1: `ledger_head` `SELECT ... FOR UPDATE` returning `prev_hash`.
- App chains event hashes (pure, < 1 ms).
- RT2: one CTE = event INSERT (unnest) + head UPDATE + outbox.
Max statements under `ledger_head` = 3 RTs; this path uses 2. Under-head work p99 <= 5 ms. COMMIT wait p99 <= 50 ms (G-VPS 40+10). Head hold p99 <= 60 ms (NFR-18). **U3.24 measures both RTs and the hold** (`05-delta-v027-budgets.md`).

## 4 C-2 F6 new ask CASes old ask OPEN->EXPIRED
On F6 mismatch (version or cuttable qty): rollback the settle (no number). The **new-ask txn** (own short txn, FR-5, **fenced**, G1) is, in F8 order (no ask->series inversion):
1. `msg_claim FOR UPDATE` + `attempt_id` (same answer claim).
2. `series` (Q / `q_no` row) `FOR UPDATE`.
3. CAS: `UPDATE ask SET state='EXPIRED' WHERE id=$old AND state='OPEN'` (0 rows -> **2010 ASK_CAS_FAILED**, rollback, no new ask).
4. Insert the new `settle_prem` ask (`q_no` from the locked series).
Answers to an EXPIRED ask: 0 writes (table below). Model-check and U2.27 `lock_order.rs` include this order (U3.23). Broken variant that leaves the old ask OPEN, or that locks ask before series, must fail.

## 5 State x event (settle; fence = answer claim)
Invariant: at most one settlement and one note number per ask; no number taken until the fence has passed.
|event|OPEN + claim live|OPEN + claim expired|ANSWERED / DONE|EXPIRED|number?|
|---|---|---|---|---|---|
|first answer|fence; CAS ask; settle+note if amt≠0; 200|take-over first|200 stored, 0 writes|0 writes|y iff OPEN and amt≠0|
|2nd member (new msg_id)|after trade lock: settlement for `ask_id` or ask not OPEN -> rollback, **200 stored, no new ask**; only then F6. In-flight 1st waits on trade, then same|same|**200 stored, no new ask**|0 writes|n|
|replay same key|NFR-17: 202/200 first result, no re-run|take-over only if still OPEN|200 stored|0 writes|n (or already once)|
|UI-started cut, group answer|same as first; bind `ask_id`|same as first|200 stored|0 writes|y iff OPEN, amt≠0|
|take-over after lease|CAS attempt+1; old cannot commit; at most one settle|-|if already ANSWERED: 200 stored|0 writes|at most once|
|task_deadline before BEGIN|cancel; ask stays OPEN; 0 writes|-|-|-|n|
|3001 QUORUM_LOST (HTTP 503) at BEGIN|0 writes; ask OPEN; retry same key|same|-|-|n|
|COMMIT -> 3006 HELD|bridge retry same key; exactly one settlement/note|-|200 stored|-|once|
|crash after claim, before COMMIT|sweeper/take-over re-runs; one settle|-|stored|-|once|
|ask expiry|ask -> EXPIRED; 0 settle|-|-|later answer ignored|n|
|claim FAILED|0 settle; ask stays OPEN; 0 writes|-|-|-|n|
|task_deadline after BEGIN, before COMMIT|rollback; no number; ask stays OPEN|-|-|-|n|
|lock_timeout|rollback; 3004 BUSY; no number; same-key retry|-|-|-|n|
|F6 mismatch|rollback; CAS old OPEN->EXPIRED (C-2); **new ask**; no number|-|-|-|n|
|C-2 CAS fail (2010)|no new ask; 0 writes|-|-|-|n|
|settle_dup_key conflict|rollback; hold + ask (2009); no number|-|-|-|n|

## 6 Model-check (F1, F9, F15, C-1/C-2, R2-1, G1, G2)
**Sole owner: U3.23** (`ops/model-check-notes/**`, own workspace; pin stateright **0.31.0**, vendored `Cargo.lock`, same as U2.19; G7). U2.19 does not own these cases. Cases: table above + 2nd answer after 1st COMMIT -> no new ask; N parallel on one series (1..N, no gap/dup); abort after number taken (next reuses n); take-over (old cannot commit); replay + 2nd member (1 settlement); UI-cut double submit; 3006 then retry (1 note); 31-Mar/1-Apr IST (Clock `today_ist`, G15); edit `-Rn` vs new issue; C-2 CAS in G1 order (fence -> series(Q) -> CAS -> insert); G2 handover-vs-cut (`trade FOR SHARE` waits on a live settle); **G11 two concurrent edits on one vN -> 1 winner** (loser 2001); **G11-R single edit succeeds (no 23505)**; note number never acked before VPS flush (ADR-018 F15). **Broken variants** (app counter / no ask CAS / C-2 leaves old OPEN / ask locked before series / G11 no `status='ISSUED'` recheck and no partial unique -> two ISSUED revs found) must fail; attach both outputs.

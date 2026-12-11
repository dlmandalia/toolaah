# LLD W2/W3 delta v0.53: carry/settle write path v0.5, 03-12-26
Nila. HLD v053 v0.4 + v057 **v0.6**, PRD v0.58. Lakshmana 23:27/23:35–23:42/23:45 (relayed). Indrajit G4 R1 M1–M5, m1–m8; CR-038 (23:42). No new table.

## 1 CR-034 + CR-038
**CR-034** approved 18:41, scope 23:27: stamp `closed_short_at` + `short_closed_qty` **only** in the FR-159 settle txn, same txn as the M38 FR-127 note. Not on initial short, not on FR-158 carry. 2028 only after that stamp. **CR-038** approved 23:42: #406/job 237 already MERGED 19:48 (PR #408, sha 6844430; 8eb8b6e, a69f9b1) auto-stamped on FR-56 (`mod.rs:280`). Revert that call; stamp only via CR-034. Data-fix + revert test: §8.

## 2 Settle / carry txn (M1 — exact order, do not re-sequence)
**Settle (WA pick; UI pick drops step 0):**
0 `msg_claim FOR UPDATE` + attempt_id fence · 1 `SELECT trade FOR UPDATE` · 2 unlocked `SELECT ask` (state, payload) + `SELECT pending, rates FROM trade_delivery_v`; ask<>OPEN or pending<=0 → ROLLBACK 2030 · 3 `UPDATE trade SET closed_short_at=clock_timestamp(), short_closed_qty=$p, version=version+1 WHERE id=$t AND closed_short_at IS NULL`; 0 rows → ROLLBACK 2030 · 4 (only if amt≠0) `series` upsert + `FOR UPDATE` (ADR-020 §1) · 5 (only if amt≠0 and step 3 =1 row) INSERT note ISSUED + note_number from the locked series · 6 `UPDATE ask SET state='ANSWERED', answer=$a, answered_by=$s WHERE id=$k AND state='OPEN'`; **0 rows → ROLLBACK 2030** (undoes 3,5) · 7 `msg_claim` DONE · 8 `ledger_head` CTE (RT1 prev_hash, RT2 events [SHORT_PRICE_DIFF, note events] + head + outbox rows for M22/PDF) · COMMIT.

**Carry:** 0 fence · 1 trade X · 2 re-read, refuse as above · 3 ask CAS (0 rows → ROLLBACK 2030) · 4 claim DONE · 5 head CTE with SHORT_CARRY_FWD · COMMIT.

Checked: trade→series→note→note_number→ask→head ascending in F8 (ADR-017 :16). Immutability trigger permits NULL→ts and 0→p only in one statement (step 3). **m4:** `CHECK ((closed_short_at IS NULL) = (short_closed_qty = 0))` on trade. No 2028 trigger on trade UPDATE. Do not add `FOR UPDATE` on ask. Event trigger (SHORT_PRICE_DIFF needs rate) is satisfied by `after.rate_paise` from step 2. Rollback at 6 leaves state A.

**m3:** same Idempotency-Key / `msg_claim` already DONE → NFR-17 **200** stored; a **different** key on an already-answered ask → **2030**, 0 writes. Test both. (ADR-020 §5 vs a fresh 2030.)

**m8:** short-settle note has **no** settlement row; `note.settlement_id` is **nullable** here. Link to the trade is `event.object_id` (and note payload / existing FR-127 fields). G11 partial `UNIQUE (settlement_id) WHERE status='ISSUED'` does not stop a 2nd note when `settlement_id` is NULL; the only guard is stamp UPDATE=1 (step 3). Raw-SQL second note is **not** DB-enforced.

## 3 Ask insert, expiry, stale close (M2, m2)
0210 extends ask `kind` CHECK with `carry_settle`. Unique OPEN index: `((payload->>'trade_id')) WHERE kind='carry_settle' AND state='OPEN'`. INSERT `ON CONFLICT ((payload->>'trade_id')) WHERE kind='carry_settle' AND state='OPEN' DO NOTHING`; M22 post only if 1 row inserted. `q_no` = `Q-` || next from locked `series` (kind ASK) at the F8 **series** slot, after trade (and any allocation writes), before INSERT ask.

**M2:** `carry_settle` **never expires**. Every ask-expiry statement (C-2 re-ask CAS, any sweeper) gets `AND kind <> 'carry_settle'`. G7: sweeper over an old OPEN `carry_settle` leaves it OPEN. Unique index and step-6 CAS unaffected.

A delivery that leaves `pending<=0` must, at the ask slot, `UPDATE ask SET state='EXPIRED' WHERE kind='carry_settle' AND payload->>'trade_id'=$t AND state='OPEN'` — the **sole** allowed EXPIRED writer for this kind (M2 exempts only non-filling cases).

## 4 FR-55 extra-billing txn (M3 — exact order, do not re-sequence)
0 fence · 1 `SELECT trade FOR UPDATE` as the **first and only** trade lock (delivery txn: unlocked pre-read of delivered+new>qty chooses X, else S; after locking re-read; if S was taken and extra is now needed → ROLLBACK, retry once in X, **never upgrade**) · 2 receipt/bar/allocation writes · 3 doc, doc_version, invoice line (F8 doc→invoice) · 4 ask/outbox as existing · 5 head CTE with EXTRA_BILLED event whose `after = {kind, rate_paise, invoice_id, invoice_line_id}`.

**q2** is **not** an FK (`event.after` is jsonb). Enforced by the 0212 BEFORE INSERT trigger on event `WHEN (NEW.action='extra_short_settlement')`: for EXTRA_BILLED, `EXISTS (SELECT 1 FROM invoice_line WHERE id=(after->>'invoice_line_id')::bigint AND rate_paise=(after->>'rate_paise')::bigint AND trade_id=NEW.object_id)` (plain read, no lock; the line is in this txn). Trigger fires only for this action. Writer already holding X satisfies M5. CR-037.

## 5 2028 guard (M5)
Trigger body = plain `IF EXISTS (SELECT 1 FROM trade WHERE id=NEW.trade_id AND closed_short_at IS NOT NULL) THEN RAISE 2028`; **plus** rule: every txn that writes receipt/bar/allocation/delivery-state for trade T holds `trade FOR SHARE` (or X) **before** its first such write. A writer already holding **FOR UPDATE** (M3, M1, 0213 n>0) satisfies this. **M5 binds when U1.23 `CommitStore::save` lands:** that path must take trade S (or X) before the first allocation write; CI lock lint (U3.30 `lock_order.rs`) + raw-SQL as `toolaah_app` (insert allocation on a stamped trade → 2028). Inspected main 1192a19: no `FOR SHARE`/`FOR UPDATE` SQL in `commit/` yet (store seam). Also in CR-036.

## 6 FR-162 event (HLD v0.6; m1)
One FR-2 event per settlement, `action='extra_short_settlement'`, latest = max `seq`. **m1:** partial index `CREATE INDEX ... ON event (object_id, seq DESC) WHERE object_type='trade' AND action='extra_short_settlement'`; the read repeats both constants in WHERE. No full 4-col index. Optional denorm not used. **q1:** SHORT_PRICE_DIFF only if step 3 =1; SHORT_CARRY_FWD only if carry CAS=1. Later short after carry **appends** (23:35). **r2:** appends under trade X so max seq is latest. Kinds/CHECKs as 11-delta data.md.

## 7 Units / G7 write
U2.56/U2.57 as layout. G7: M1 CAS-0 rollback leaves 0 stamp/note/event; M2 sweeper leaves carry_settle OPEN; M3 two concurrent extras no 40P01, rate==line; M5 raw-SQL 2028; double settle → 1 note+1 event; carry then later short appends; CR-038 revert test (§8).

## 8 CR-038 + 0213 (U2.56 owns 0213)
CR-038 (U1.41) is the Rust revert + revert test only; `0213` is a **U2.56** dep (same contracts owner as 0212). n=0 verified on main 1192a19 (Indrajit R2). Count n = stamped trades with no SHORT_PRICE_DIFF event; **n=0 → ASSERT 0**, stop. **n>0, exact order in one txn (R-1, do not re-sequence):** (a) app writers stopped (DISABLE TRIGGER takes SHARE ROW EXCLUSIVE on trade) · (b) `ALTER TABLE trade DISABLE TRIGGER trg_trade_closed_short_immut` · (c) `SELECT id FROM trade WHERE <n-predicate> ORDER BY id FOR UPDATE` · (d) `UPDATE trade SET closed_short_at=NULL, short_closed_qty=0, version=version+1 WHERE id IN (...)` (CHECK m4 holds) · (e) `series` ASK lock, `INSERT ask ... ON CONFLICT ... DO NOTHING` · (f) one `ledger_head` CTE (RT1/RT2) appending all `auto_closed_short_reverted` events + head + M22 outbox rows for the asks · (g) `ALTER TABLE trade ENABLE TRIGGER ...` · COMMIT. F8 ascending (trade → series → ask → outbox → head); the 0212 trigger is not hit; rollback restores the trigger (transactional DDL). Not a GUC bypass. `toolaah_app` cannot DISABLE/ENABLE. Idempotent rerun asserts 0. **Tests (U2.56):** seeded n>0 fixture + hash-chain verify after. **Revert test (CR-038 / U1.41):** initial short final → no stamp, ask OPEN, delivery allowed (no 2028).

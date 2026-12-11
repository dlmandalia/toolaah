# LLD delta v0.42: booking_post state x event for G4 model (R3-3) v0.4, 28-11-26 — G4 PASS (Indrajit R3)
Nila. Part of `08-delta-v042-*`. Source: `03-hld-delta-v042b.md` v0.3 (authoritative cells; HLD v0.4). Encoding for U3.28 (`ops/model-check-booking/**`) and trigger T3 (`08-delta-v042-data.md` §2). NEW non-durable **accepted** (O3, gates.md 18:45).

## 1 R3-3 gaps closed
- **R3-3a DROPPED:** terminal; `uq_bp_dup WHERE state <> 'DROPPED'`; T3 forbids updates out; drop retires live outbox + alerts. Late device ack = audit only, no post (L2 NFR-17).
- **R3-3b ACKED exits:** (1) ask answered "same" -> re-validate F6 + `dup_key` -> CAS POSTED + trade, or stay ACKED + new ask (C-2); (2) "distinct" -> `dup_seq+1` (only T3 exception) then (1); (3) ask expired or F6 changed again -> stay ACKED, new hold+ask; never silent post, auto-drop, or resend; (4) clerk mark-sent from ACKED = path (1) with human-ack (FR-148, O2); (5) clerk drop from ACKED = **409 2014**. Path runs in `txn/ask_answer.rs` (L3).
- **R3-3c NEW not durable (O3):** intent inserts `SENDING` + outbox in one COMMIT; `NEW` is not in the state CHECK; crash mid-COMMIT = no row; same-key retry is a fresh intent (`idem_key` unique). Outbox generic `NEW` is the SENDING-unhanded case (R2-9).

## 2 Edge set (T3 allow-list; else `toolaah:bp_edge`)
|from \ to|SENDING|ACKED|SEND_UNKNOWN|POSTED|HELD_UNPOSTED|DROPPED|
|---|---|---|---|---|---|---|
|(insert)|intent|-|-|-|-|-|
|SENDING|retry (`auto_attempts+1`, <=3)|device ack + F6 conflict|lease expiry / `/unknown`|device ack CAS|3rd fail; **classify-fail (L4)**|-|
|ACKED|-|new ask (`version+1`)|-|ask answered / clerk mark-sent|-|- (409)|
|SEND_UNKNOWN|clerk resend (`auto_attempts=0`, `manual_resends+1`)|late ack / human-ack + F6 conflict|-|late device ack / human-ack CAS|-|clerk drop|
|HELD_UNPOSTED|clerk resend (same)|late ack / human-ack + F6 conflict|-|late device ack / human-ack CAS|-|clerk drop|
|POSTED|-|-|-|-|-|-|
|DROPPED|-|-|-|-|-|-|
Every edge: `version=OLD.version+1`, one FR-2, CAS `WHERE id=? AND state IN (<from>) AND version=?`. Resend while SENDING/ACKED -> 409 2014; after POSTED/DROPPED -> no-op 200 (NFR-17), never a 2nd msg. **Re-ack after POSTED/DROPPED (L2):** after the row lock, NFR-17 / audit and return; must not reach T3. **Late ack after lease expiry (R2-1):** SEND_UNKNOWN -> POSTED (or ACKED on F6 conflict) in one txn with outbox UNKNOWN->DONE; U3.27/U3.28 case "lease expiry, then ack → 1 entry". 3001 at BEGIN / 3006 on COMMIT: 0 writes or first result (v042b :19-20).

## 3 Model (U3.28) — state, actions, properties
State: `bp{state, auto, manual, seq, ver, ack_kind}`, outbox `{attempt, state, claim_until}`, `trades`, `group_msgs`, bridge log, `alerts`, `gowa_presend_class`. Actions = every v042b row plus **re-ack after POSTED/DROPPED**, **stale `/fail`/`/unknown`**, **classify-fail at handoff**, **late ack on an UNKNOWN row (R2-1)**. Properties: P1 `trades(bp)<=1`; P2 `trade => ack_kind in {device,clerk}` (FR-143); P3 clerk => seen && acked_by (FR-148); P4 no outbox of this kind returns to NEW or DEAD; P5 `auto<=3`; P6 <=1 live outbox per `idem_key`; P7 no auto send from SEND_UNKNOWN; P8 SEND_UNKNOWN and HELD_UNPOSTED raise a non-WA alert; P9 auto group msgs <=1 (manual resend may add); P10 DROPPED never posts; P11 trade_day = intent trade_day; **P12** a DELETE of a live booking outbox is rejected (L1); **P13** re-ack after POSTED does not change state; **P14** lease expiry then ack → exactly 1 entry (R2-1, T2 UNKNOWN->DONE only with parent POSTED/ACKED). Liveness (bridge up): SENDING leaves within 40 s; confirm->HELD_UNPOSTED <= 10 s (L10); confirm->SEND_UNKNOWN <= unhanded wait + 10 s lease + 1 s sweeper.
Broken variants (must fail): v042b :34 list, plus R3-3 (`uq_bp_dup` without DROPPED exclusion; ACKED drop allowed; durable NEW), plus L1 DELETE+reinsert, L2 re-ack -> ACKED/2017, L3 ask locked before booking_post, L4 classify-fail leaves SENDING, L5 Settings write adds a fail class, L8 F6-conflict leaves outbox CLAIMED, L9 23505 -> 500, R2-1 UNKNOWN->DONE with parent still SENDING.

## 4 Review trace
R2-1 `/fail` 2018 + recheck: api §1, txn §4 · R2-2 clerk CAS+FR-2: txn §5 · R2-3 auto_attempts+manual_resends: data §1, T3 · R2-4 linked ack, token audit: api §1, txn §3 · R2-5 never NEW: T2, T7, txn §4 · R2-6 two-phase log: budgets §3, CR-031 · R2-7 outbox after trade: txn §1/§3 · R2-8 dup: `uq_bp_dup`, T5 · R2-9 banners: txn §4 · R2-10 classify-fail + allowlist FOR SHARE: txn §4 L4, T6 · R2-12 intent+outbox one txn: txn §2 · R2-13 + L1-L13 broken: §3 · R3-2/FR-148 human-ack (18:33 + 18:45 O2, PRD v0.47): txn §5 · R3-3: §1 · R3-4/L5: data §1, api §1 · C-R3-1: data §2-3 (R18-R25) · C-R3-2: txn §1. **G4 R3 residuals:** T2 pick (b) deferred constraint + R23 two statements (C-R3-T2); lint linearized paths (C-R3-lint); T3 missing-row reject. **G4 R2:** R2-1 T2 UNKNOWN->DONE + R23, data :T2 / txn §3; R2-2 threat model data §4 + R24/R25 + `tgenabled='O'`; R2-3 T7 parent POSTED/DROPPED; R2-4 `clock_timestamp` + `lease_remaining_ms` + FK `ack_outbox_id` + monotonic `attempt_seq`; R2-5 named G7 tests layout §Units / §5; R2-6 SAVEPOINT + path-aware lint, txn §1/§3.

## 5 Final G7 conditions (1-11 + C-R3-T2 + C-R3-lint)
1. U3.28 P1-P14 + broken variants fail; actions include re-ack after POSTED/DROPPED, stale `/fail`/`/unknown`, classify-fail, **late ack on UNKNOWN (R2-1)**.
2. Fault suite (U3.27/U3.28/U2.49): GOWA accept then ack lost; `kill -9` / `taskkill /F` at 3 points; core crash mid/after ack-post; 3001 at BEGIN; 3006 on intent / ack-post / resend COMMIT; `/fail` 3004 retry.
3. `booking_races` ×100: resend vs late ack, resend vs sweeper, ack vs sweeper, mark-sent vs device ack, **resend-while-SENDING 409**, dup confirm in each state; **lease expiry then ack → 1 entry**.
4. Generic sweeper and **bridge re-fetch** never requeue a booking row (U2.49); raw-SQL R1-R25 as `toolaah_app` rejected (R23 **two statements** per C-R3-T2; R24 TRUNCATE; R25 DISABLE TRIGGER); `pg_trigger.tgenabled='O'`.
5. Manual resend after 3 auto fails works; `auto_attempts` never > 3; `manual_resends` increments.
6. pg_locks per txn (intent, ack, retry/hold, expiry, resend, mark-sent, drop, ask-answer, classify-fail, allowlist); lock lint (a)-(d) **path-aware** (R3-2 / C-R3-lint: linearized prefix+arm+suffix); no-net-IO + runtime no-socket.
7. Benches: `bench_ack_post_txn` p99 ≤ 85 (cap 150), head ≤ 60; **`bench_intent_txn`** on t4→t5 (head 5+50); `bench_confirm_to_held` p99 ≤ 10 s; `bench_burst20_booking`; lock-wait tail under allowlist-removal FOR SHARE.
8. Alerts: SENDING-unhanded > 60 s (U2.47 scan + U2.48 banner), SEND_UNKNOWN, HELD_UNPOSTED (non-WA, same txn); digest + age.
9. Env guards (build matrix, startup refusals, no route/creds, TEST COPY sheet, DRY_REPLY unchanged); send_log via CR-031 (every booking send fsyncs ATTEMPTING).
10. **Exit criterion:** G5 fills `gowa_presend_class` + Dipen confirm at demo (FR-143/145/147/148, human-ack; until then FR-145 auto-retry dormant except `local_log`).
11. S111 `ack_at < posted_at` (or clerk-confirmed); **👍 after post, outside NFR-1** (U3.27).
Carries: C1-C6, G-VPS, C-N1, C-V14, N5, **C-R3-T2** (T2 mechanism (b) + R23 two-statement order), **C-R3-lint** (R3-2 linearized paths).

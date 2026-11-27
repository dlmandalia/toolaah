# LLD W0: WA claim state x event table and timeout order (M03, M24, M29, M31) v0.4, 27-11-26
Nila. Fixes G4 F1, F2, F9, F19, N1, R2-1 (`indrajit-g4-lld.md` R2 PASS). Source: G3 R2b + Lakshmana 27 Nov. HLD lease-text alignment is Vishwakarma's job. Wire: `00-contracts-api.md` §2. Tables: `00-contracts-db-ledger.md` §1.

## 1 Two deadlines, one clock (F2, F9; ruling #2, #9)
- `reply_deadline` (per path, from t0): code 6 s; cloud 8 s; local = cloud window end + 12 s (t0 + 17.85 s typical cap); file 15 s. It drives AI budgets and the p95 targets.
- `task_deadline` of attempt 1 = **t0 + 57.85 s** (= 60 s max reply - 2.15 s reserve). On **take-over** (attempt n+1): `task_deadline = take-over time + 57.85 s` (R2-1). Core cancels **at** that instant, aborts providers, kills CLI groups.
- `lease_until` = that attempt's task_deadline + 5 s (**t0 + 62.85 s** for attempt 1; take-over time + 62.85 s later).
- Cloud window = 8000 - 2150 - (t3 - t0) = 5.45 s when t3 = t0 + 0.4 s (t2->t3 hop 100 ms). Chain (PRD v0.22 FR-13): gpt-6-luna -> Claude Haiku -> local Qwen -> ask group. Caps: s1 <= 3 s, s2 = rest of cloud window >= 1 s. Local = min(12 s, task_deadline - now - 2.15 s). The 202 request has its own 300 ms budget.
- Clock rule (F9, ruling #9): bridge sends **relative** `X-Elapsed-Ms` (since its t0) and `X-Budget-Ms`; core makes `t0_core = Instant::now() - elapsed` at t2 (monotonic) and checks every deadline on `Instant`. DB-side times (`lease_until`, holding `due_at`) are written as `now() + (limit - elapsed)` using the DB `now()` at claim time. No absolute wall time crosses hosts. Alarm if bridge/core/DB skew > 200 ms (chrony on all hosts).

## 2 Timeout order (strictly increasing, from t0; F1)
1 bridge->core HTTP 5 s/try (202 is fast) < 2 claim commit + 202 <= t0+0.6 s < 3 cloud window ends t0+5.85 s < 4 local step ends <= t0+17.85 s < 5 holding reply t0+45 s (FR-11) < 6 **task_deadline = cancel t0+57.85 s** < 7 max reply t0+60 s (NFR-1) < 8 **lease_until = t0+62.85 s** < 9 sweeper every 10 s (<= t0+72.85 s) < 10 bridge retry window 10 min. Invariant: 6 < 7 < 8, so an expired lease means the old task is dead or fenced.
Bridge give-up (10) > lease (8). Holding row `due_at` = DB now() + (45 s - elapsed).

## 3 State x event (core `msg_claim`; F1)
Fence = `attempt_id` (int; 1 at claim, +1 per take-over), checked in the write txn and sent in every `/v1/extract`; ai-adapter keeps the highest per key, rejects lower ones and kills their providers.
|event|IN_PROGRESS, lease live|IN_PROGRESS, lease expired|DONE|ASKED|FAILED|AI may run?|
|---|---|---|---|---|---|---|
|new msg_id|n/a (insert IN_PROGRESS, attempt 1, 202)|n/a|n/a|n/a|n/a|yes (1 task)|
|dup, lease live|202 IN_PROGRESS, no re-run|-|200 stored result|200 stored `{asked, q_no}`|200 stored failure note|**NO**|
|dup after lease (bridge resend)|-|atomic take-over (below), attempt+1, re-run|200 stored|200 stored|200 stored, no re-run|yes, old fenced|
|write txn|locks row, attempt_id must match else `CLAIM_LEASE_LOST` rollback; sets DONE + result + marks holding row DONE|token mismatch -> rollback|-|-|-|-|
|ask posted|-|-|-|ASKED (answer resumes at attempt+1)|-|no|
|AI exhausted|task opens ask in own txn -> ASKED|-|-|-|-|stopped|
|task deadline|cancel handler below; sweeper FAILED note if attempts>=3|-|-|-|-|no (cancelled; old id fenced)|
|task panic|wrapper sets `lease_until=now()`, logs; sweeper re-runs, attempt+1 (<3) else FAILED + group note|-|-|-|-|via sweeper|
|core restart / crash|sweeper at startup and every 10 s|re-run at attempt+1; old id cannot commit|-|-|-|via sweeper|
|bridge restart|resend CLAIMED/SENT -> dup rules|dup rules|dup rules|dup rules|dup rules|per row|
|45 s timer|holding worker (F19) sends only if state IN_PROGRESS|-|no holding|no holding|no holding|-|
|503 QUORUM_LOST / HELD|nothing written or unknown; bridge HELD, retry 10 s same key|-|-|-|-|no|
Take-over (atomic CAS on state + lease; `attempt_id` fence kept, R2-1): `UPDATE msg_claim SET attempt_id=attempt_id+1, lease_until=now()+interval '62.85 seconds' WHERE key=$k AND state='IN_PROGRESS' AND lease_until < now() RETURNING attempt_id`; 0 rows -> treat as dup-in-lease. The re-run's `task_deadline` = take-over time + 57.85 s (lease = +5 s). A re-run is **recovery only**: its reply may pass 60 s from the original t0; the holding reply covers it. Cancel handler (checks `attempt_id`): `UPDATE msg_claim SET lease_until=now() WHERE key=$k AND state='IN_PROGRESS' AND attempt_id=$mine` (0 rows = already superseded, do not touch the new attempt). Sweeper: every 10 s on partial index `(lease_until) where state='IN_PROGRESS'`.
Holding worker (F19, N1): own txn reads the holding outbox row **unlocked** -> locks `msg_claim FOR SHARE` -> outbox `FOR UPDATE SKIP LOCKED` + recheck NEW (msg_claim **before** outbox; CR U0.13); sends the holding reply only if state = IN_PROGRESS; the DONE/ASKED txn marks the holding outbox row DONE, so reply and holding never both go out.
Bridge states: QUEUED, CLAIMED, SENT, DONE, HELD, FAILED; the bridge 45 s timer starts at fsynced t1 (survives restart; core-down case, FR-76).
Model-check adds (F1): dup after lease while the old task is live (old token cannot commit; adapter rejects it).

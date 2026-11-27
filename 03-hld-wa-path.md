# toolaah HLD part: WA path, latency budgets, claim state machine (G3) v0.7, 27-11-26
Part of `03-hld.md`. Aligned to `04-lld/00-claim-state.md` names and Lakshmana R2b (lease = task_deadline + 5 s, sweeper 10 s, CAS takeover). Fixes Indrajit G3 #1, #2, #4, #6, #12, #15 and R2 #2, N1, N2. Refs: NFR-1, NFR-17, NFR-25, FR-11, FR-76, FR-120, ADR-015, ADR-017. All numbers **PROVISIONAL** until measured in shadow.

## 1 Two deadlines and one ordered timeout table (Lakshmana #1; Indrajit R2 #2, N1; LLD `00-claim-state.md`)
The WA path is async (202 + outbox, §3), so NFR-1 is **reply latency t0 -> t7**, not HTTP request latency. t0 = GOWA webhook receipt. Deadlines are checked on the `Clock` port (bridge sends relative `X-Elapsed-Ms` and `X-Budget-Ms`; LLD §1 clock rule).
**Two deadlines, order: `reply_deadline` < `task_deadline` < NFR-1 max < `lease_until`.**
- `reply_deadline` (when the user-facing reply must go out, from t0): code 6 s; cloud 8 s; local = cloud window end + 12 s (typical cap t0 + 17.85 s); file 15 s. Drives AI budgets and the p95 targets.
- `task_deadline` = t0 + 57.85 s (= 60 s max reply - 2.15 s reserve: txn 300 + wake 50 + send 1.8 s). Core **cancels the task** here: providers aborted, CLI process groups killed.
- `lease_until` = **`task_deadline` + 5 s** (= t0 + 62.85 s), from the same clock. Replaces the fixed t0+62 s.
|path|`reply_deadline` / p95|AI window|
|---|---|---|
|code (no AI)|6 s (hop budget 2.55 s)|none|
|cloud AI|8 s|**one shared 8 s budget** for steps 1-3 = **5.45 s AI window** after the hops in §2; sub-caps below|
|local AI|cloud window end + 12 s|Qwen 12 s, **only after the cloud steps are exhausted**|
|file (photo/PDF)|15 s|same rule|
|any|max < 60 s; holding reply at 45 s (FR-11)|-|
**Sub-caps inside the shared window (Indrajit N1):** step 1 (Codex CLI) <= 3.0 s; step 2 (Claude CLI) <= 1.5 s; step 3 (OpenAI API) = the rest, **>= 1.0 s**. Window 5.45 s: after a full 3.0 s step 1, step 2 gets min(1.5, left - 1.0) = 1.45 s, so step 3 keeps >= 1.0 s. Unused time rolls on. Caps live in Settings `ai.chain.<job>`.
Per step: `deadline_ms = min(step cap, window left, e2e remaining)`; e2e remaining = `reply_deadline` - elapsed - 2.15 s reserve. Local step: `min(12 s, task_deadline - now - 2.15 s)`. Queue wait counts against `deadline_ms`.

**Timeout order (strictly increasing; all from t0; one table):**
|#|timeout|at|owner|
|---|---|---|---|
|1|bridge->core HTTP request (202 is fast)|5 s per try|M31|
|2|claim txn commit + 👀 + 202 returned|<= t2 + 0.3 s = t0 + 0.6 s|M03|
|3|cloud window ends (`reply_deadline` cloud, 5.45 s AI window)|t0 + 5.85 s|M29|
|4|local Qwen step ends (12 s, starts only after #3; `reply_deadline` local)|<= t0 + 17.85 s|M29|
|5|FR-11 holding reply Q-nnn (bridge timer from fsynced t1)|t0 + 45 s|M31|
|6|**`task_deadline`**: task cancelled, providers aborted, CLI process groups killed|t0 + 57.85 s (= 60 s - 2.15 s reserve)|M24, M29|
|7|max reply, NFR-1 (commit + wake + send reserve after #6)|t0 + 60 s|M24|
|8|`msg_claim.lease_until` = **`task_deadline` + 5 s**|t0 + 62.85 s|M03|
|9|sweeper tick (expired leases, panics)|**every 10 s**, so <= t0 + 72.85 s|M03|
|10|bridge retry window, then FAILED|10 min|M31|
Invariant: `reply_deadline` (#3/#4) < `task_deadline` (#6) < max reply (#7) < `lease_until` (#8). The task is always cancelled at `task_deadline`, before the lease can expire. Bridge give-up (#10) > lease (#8).

## 2 Per-hop budgets and clock points (#4)
|hop|clock points|cloud-AI budget|owner|
|---|---|---|---|
|GOWA webhook -> bridge queue fsync|t0 -> t1|100 ms|M31|
|bridge -> core over tailnet|t1 -> t2|200 ms|M31|
|claim txn (own short txn, sync commit, **no `ledger_head`**) + route + parse; 👀 + 202 by t2 + 300 ms|t2 -> t3|**100 ms** (Indrajit N2)|M03, M24|
|AI (all cloud steps, incl. semaphore wait)|t3 -> t4|<= **5.45 s** (50 ms moved to t2->t3)|M29|
|validate + write txn + sync commit|t4 -> t5|300 ms|M01, M02|
|outbox enqueue -> long-poll wake|t5 -> t6|50 ms|M21|
|bridge send -> GOWA ack|t6 -> t7|<= 1.8 s|M31|
Sum: 100 + 200 + 100 + 5450 + 300 + 50 + 1800 = 8,000 ms. Code path (AI hop 0): 2,550 ms. UI save: t2 -> HTTP 200 <= 300 ms (M25, M09, M01/M02). Dashboard <= 1 s (M26). M35 records t0..t7 per message in `metric_latency`.
**G7 method (F16):** M36 golden replay, paths: code, cloud AI, local AI, file, UI save, re-allot, dashboard. p50/p95 at n >= 200; **p99 at n >= 1,000** or labelled indicative. Hops from per-host monotonic stamps; e2e t0->t7 on the bridge clock. Linux and the real Windows PC.

## 3 Async WA flow (#6, #12)
- `POST /v1/wa/inbound` runs the claim txn, then returns **202** `{state, eyes}` within 300 ms. Code-path and AI-path work continues in a core task; the result (reply, 👍, ask) goes to the outbox.
- Bridge dispatches messages **in parallel**. It keeps per-chat order only for `reply_to`-dependent messages (premium reply, edit). Bridge HTTP timeout 5 s, because 202 is fast.
- Outbox wake (F11): in-process `Notify` only for a single core; the waiter calls `notified()` / `enable()` **before** the DB query, then awaits. `pg_notify` in-txn only if a second core exists. Outbox table is the source of truth; NOTIFY is wake-up only, and a backstop poll re-reads the table so a lost LISTEN/NOTIFY only delays (LLD ruling #11). Wake <= 50 ms.
- ai-adapter (N1): cloud permits **2**, local Qwen permit **1** (serial). Fail fast `busy` (no core-side queue) if wait would exceed remaining - 1.0 s, then the next chain step. CLI RSS 300-500 MB, 1.5 GB limit.

## 4 Claim state x event table (LLD `00-claim-state.md` §3; R2b)
Bridge row: `QUEUED -> CLAIMED -> SENT -> DONE`, plus `HELD`, `FAILED`. Core `msg_claim(key, state, lease_until, attempt_id, attempts, result)`: `IN_PROGRESS`, `DONE`, `ASKED`, `FAILED`. Fence = `attempt_id` (int, +1 per take-over), checked in the write txn and sent on every `/v1/extract`; ai-adapter keeps the highest per key, rejects a lower one and kills its providers. `lease_until` = `task_deadline` + 5 s. The claim txn takes no `ledger_head`.
|event|IN_PROGRESS, lease live|IN_PROGRESS, lease expired|DONE|ASKED|FAILED|AI may run?|
|---|---|---|---|---|---|---|
|new msg_id|n/a (insert IN_PROGRESS, attempt 1, `lease_until=task_deadline+5 s`, 202)|n/a|n/a|n/a|n/a|yes (1 task)|
|dup, lease live|202 IN_PROGRESS, no re-run|-|200 stored result|200 stored `{asked, q_no}`|200 stored failure note|**NO**|
|dup after lease (bridge resend)|-|**CAS take-over** (below), attempt+1, re-run|200 stored|200 stored|200 stored, no re-run|yes, old fenced|
|write txn|locks row, attempt_id must match else `CLAIM_LEASE_LOST` rollback; sets DONE + result + marks holding row DONE|token mismatch -> rollback|-|-|-|-|
|ask posted|-|-|-|ASKED (answer resumes at attempt+1)|-|no|
|AI exhausted|task opens ask in own txn -> ASKED|-|-|-|-|stopped|
|`task_deadline`|task cancelled, row set `lease_until=now()`, FAILED note by sweeper if attempts>=3|-|-|-|-|no (cancelled)|
|task panic|wrapper sets `lease_until=now()`, logs; sweeper re-runs, attempt+1 (<3) else FAILED + group note|-|-|-|-|via sweeper|
|core restart / crash|sweeper at startup and every 10 s|re-run at attempt+1; old id cannot commit|-|-|-|via sweeper|
|bridge restart|resend CLAIMED/SENT -> dup rules. **Party / non-allowlist dests (ADR-021):** no local replay; re-fetch from core and pass the handoff choke again|dup rules; party dests re-handoff|dup rules|dup rules|dup rules|per row; party dest only after new GatedRow|
|45 s timer|holding worker locks `msg_claim FOR SHARE` and sends only if state IN_PROGRESS (F19)|-|no holding|no holding|no holding|-|
|503 / 3001 QUORUM_LOST|VPS or link out, nothing written; HTTP 503; bridge HELD, retry 10 s same key|-|-|-|-|no|
|503 / 3006 HELD|in-flight COMMIT during outage; late COMMIT return never marks DONE, never acks; bridge HELD|-|-|-|-|no|
**CAS take-over** (two resends cannot both win): `UPDATE msg_claim SET attempt_id=attempt_id+1, lease_until=now()+$limit WHERE key=$k AND state='IN_PROGRESS' AND lease_until < now() RETURNING attempt_id` (`$limit` = 62.85 s = task_deadline offset + 5 s). 0 rows -> treat as dup-in-lease. Sweeper: **every 10 s** on partial index `(lease_until) where state='IN_PROGRESS'`.
Rules: never hold a txn or a pool connection across an AI call. At most one effective execution per key (CAS + fencing token). The sweeper is periodic, not only at startup. Model-check: "dup after lease while the old task is live".

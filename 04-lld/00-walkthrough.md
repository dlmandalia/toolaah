# LLD: request walkthrough and latency budget (gates.md required section) v0.3, 27-11-26
Nila. Seed `/workspace/bullion/walkthrough-booking.md`, `03-hld-wa-path.md`. Source: G4 F2, F7, F16, F17, N1 (`indrajit-g4-lld-w0w1.md`, `indrajit-g4-lld.md`), G3 R2b + Lakshmana 27 Nov. Contracts `00-contracts-api.md`, `00-contracts-db-ledger.md`, `00-claim-state.md`. Values are EXAMPLE.

## 1 WA booking "1 peti -400 Usha Jwels" (LKS Bullion)
1. t0 GOWA -> M31 (allowlist, dedupe); t1 queue fsync. 2. `POST /v1/wa/inbound` (Idempotency-Key = msg_id, `X-Elapsed-Ms`, `X-Budget-Ms`); t2 core recv.
3. M03 claim txn (no head lock; lease t0+62.85 s, attempt_id 1) -> **202** + 👀 by t2+300 ms.
4. M23 parse (t3): peti 1, premium -40000 paise, alias USHA, side sell, silver. Stuck -> M29 with cloud window 8000-2150-(t3-t0) ~5.45 s (t4).
5. Write txn: claim token -> trade (dup index) -> series -> outbox(reply, 👍) -> head + event (ledger_head) -> claim DONE -> COMMIT `on` (t5); order per `contracts/sql/lock_order.txt` (the authority). Task cancelled at t0+57.85 s at the latest.
6. Notify -> long-poll (t6) -> M31 sends + 👍, acks with t0,t1,t7 (FR-110).
Duplicates and failures: `00-claim-state.md`. Same party+qty+prem+day, new msg_id: `DUPLICATE_HELD`, ask, 0 writes (NFR-25).

## 2 UI edit premium of #108 (If-Match: 1)
`PATCH /v1/trades/108` -> save txn only: trade FOR UPDATE, v2, event(source=ui), head, outbox(`reallot`, render) -> COMMIT -> 200 (NFR-2 save commit). Then M12 re-allot after COMMIT. UI is already on `GET /v1/trades/108/events` (SSE `reallot`); it sees `reallot_state=DONE` at t_visible. If SSE is down, it falls back to polling `GET /trades/108` <= 250 ms (Lakshmana 27 Nov, A15). Docs async: chunks -> COMPLETE -> doc_version txn.

## 3 WA hop budgets, p95 (HLD `03-hld-wa-path.md` §2; p50/p99/p99.9 are LLD targets)
|hop|clock|owner|p50|p95|p99|p99.9|basis|
|---|---|---|---|---|---|---|---|
|webhook -> queue fsync|t0-t1|M31|10 ms|100 ms|200 ms|500 ms|HLD 100 ms|
|bridge -> core tailnet|t1-t2|M31|40 ms|200 ms|300 ms|600 ms|HLD 200 ms; RTT p99 <= 50 ms|
|claim txn + route + parse|t2-t3|M03/M24/M23|30 ms|**100 ms**|200 ms|400 ms|HLD t2->t3 100 ms (G3 R2b); 202 <= 300 ms|
|AI, cloud steps|t3-t4|M29|2.5 s|5.45 s|5.45 s cap|5.45 s cap|8000-2150-(t3-t0); s1 3 s, s2 rest >= 1 s|
|validate + write txn + commit|t4-t5|M01/M02|50 ms|300 ms|350 ms|600 ms|HLD 300 ms; flush only|
|outbox wake|t5-t6|M21|2 ms|20 ms|50 ms|100 ms|in-process Notify (ruling #11)|
|send + GOWA ack|t6-t7|M31|700 ms|1.8 s|3 s|5 s|HLD 1.8 s; tails ASSUME|
Sum p95 = 100+200+100+5450+300+50+1800 = 8000 ms (cloud, NFR-1 8 s); code path 2550 ms (NFR-1 6 s). Local-only p95: cloud window end + 12 s (<= t0+17.85 s). Cloud then local: worst ~21 s, async; holding 45 s; task cancel (task_deadline) 57.85 s; lease 62.85 s; max 60 s. File path p95 15 s.
Path totals t0-t7 (p50/p95/p99/p99.9): code 1 s / 2.55 s / 4 s / 8 s; cloud 3.5 s / 8 s / 12 s / 20 s.

## 4 UI hop budgets, p95 (F7; Lakshmana 27 Nov)
|path|hops (p95)|sum p95|p50|p99|p99.9|hard|
|---|---|---|---|---|---|---|
|UI save t2-t6|route+validate 20 + pool acquire 10 + txn incl. flush 200 + response 10|**240 ms** (cap 300; rechecked 07:51: commit wait = RTT 40 + fsync 10 = 50 ms = M01 flush RTT p99; hop still 240; head hold p99 = 10+50 = 60, NFR-18)|80 ms|300 ms|800 ms|1.5 s|
|Re-allot after commit|outbox pickup 50 + snapshot 50 + solve 300 + alloc txn 250 + **SSE fan-out 30**|**~680 ms** (HLD rounds to ~700; cap 1.5 s)|200 ms|1.3 s|3 s|3 s|
|Dashboard|SQL view + page + response|1 s (cap)|300 ms|1.5 s|2.5 s|3 s|
Re-allot worst case: solve at its 1 s cap = 1.4 s; a re-solve needs time left, else 409 at 1.5 s. SSE fan-out (t_alloc_commit -> write) p50 5 / p95 30 / p99 50 / p99.9 200 ms (M26; contract in api §4). G7 points: t_commit, t_pickup, t_solve0/1, t_alloc_commit, t_visible (db-ledger §2).
Method: `00-bench-hooks.md`. ASSUME: tails are LLD targets (PRD tails TBD-G4); UI save gate p99 during a 10 MB upload <= 300 ms (ADR-016).

# LLD W0: API contracts (M00, units U0.1-U0.3, U0.6) v0.3, 27-11-26
Nila. Sources: `03-hld-modules.md` §1, `03-hld-wa-path.md`, ADR-003/010/012/015/016/017/018; G4 reviews `_reviews/indrajit-g4-lld-w0w1.md` + `indrajit-g4-lld.md` (F-ids); G3 R2b + Lakshmana 27 Nov (rulings win). Errors `00-error-codes.md`; claim states `00-claim-state.md`. Files `contracts/openapi/core-v1.yaml` + `paths/*.yaml`.

## 1 Common
- Base `/v1`, JSON; money = string i64 paise; qty = string i64 at 1e-4 + `unit_code`. No floats on the wire.
- Write headers: `Idempotency-Key` (all POST/PATCH), `If-Match` (PATCH, else 428), `X-Source`, `X-Actor`, `X-Msg-Id`, `X-Parse`. Response `ETag: <version>`.
- **Clocks (F9; ruling: monotonic + DB now())**: bridge sends relative `X-Elapsed-Ms` (since its t0) and `X-Budget-Ms`, never an absolute time. Core sets `t0_core = Instant::now() - elapsed` at t2; all core deadlines use `Instant`; `lease_until`/holding `due_at` are written as DB `now() + (limit - elapsed)`. Skew alarm > 200 ms (chrony).
- **Server deadlines (F7)**: claim+202 budget 300 ms; UI save target p95 300 ms, hard 1.5 s; re-allot hard 3 s; reads hard 3 s (ASSUME). 504 `DEADLINE` before BEGIN only; never after BEGIN (see ledger §3).
- Edge stack (F10): `LoadShed -> ConcurrencyLimit(64) -> Timeout(route class)`; full -> 503 `BUSY` + `retry_after_ms`, no unbounded queue.
- Body 512 KB; files 10 MB streamed. Replay: same key + DONE -> 200 stored first body, `Idempotent-Replay: true` (NFR-17); in lease -> 202 `IN_PROGRESS`.

## 2 WA path: claim -> 202 -> outbox (G3 #2, #6; F1)
`POST /v1/wa/inbound {msg_id, chat_jid, sender, ts, text?, media_ref?, reply_to_msg_id?, edited}` + `X-Elapsed-Ms`, `X-Budget-Ms`.
1. Own short txn (no `ledger_head`): insert/lookup `msg_claim` per `00-claim-state.md` (lease t0+62.85 s = task_deadline + 5 s, `attempt_id`). 202 `{state, eyes}` + 👀 only on a deal message (FR-61), <= t2 + 300 ms.
2. Core task (outside any txn/connection): parse -> AI -> write txn (checks `attempt_id`) -> outbox rows. Task cancelled at **task_deadline t0+57.85 s**.
3. Wake (F11, ruling): in-process `tokio::sync::Notify` only in v1 (one core). Long-poll creates `notified()`, calls `enable()`, then queries, then awaits; no poll interval. `pg_notify` only if a 2nd core exists.
- `GET /v1/wa/outbox?cursor&wait_ms<=25000` (holds no DB connection while waiting, F12) -> `{items:[{id, chat_jid, kind: reply|react|file|holding, reply_to, text?, emoji?, doc_ref?, claim_key?}], next_cursor}`. `POST /v1/wa/outbox/{id}/ack {gowa_msg_id, sent_at, t0, t1, t7}`; at-least-once, dedupe on outbox id.
- Bridge: HTTP 5 s/try, parallel dispatch, per-chat order only for `reply_to` deps.

## 3 AI call (core -> ai-adapter; ADR-015; G3 R2b)
`POST /v1/extract {job, prompt_ver, schema_ver, input, ctx, chain[{provider, cap_ms|null}], claim_key, attempt_id, cloud_window_ms, local_deadline_ms}` -> `{status: ok|exhausted, json, provider, model, latency_ms, queue_ms, attempts[{provider, outcome: ok|timeout|limit|error|invalid|skipped|busy|fenced, ms}]}`.
- **Cloud window** (F2; ruling #3/#5): `cloud_window_ms = 8000 - 2150 - (t3 - t0)` (~5.45 s; reserve 2.15 s = txn 300 + wake 50 + send 1.8 s). No 600 ms reserve.
- **Per-position caps** (F6; ruling 27 Nov, PRD v0.22): chain gpt-6-luna -> Claude Haiku -> local Qwen -> ask group; s1 <= 3.0 s; s2 = the rest of the cloud window, >= 1.0 s; a step is skipped (`skipped`) if left < 1.0 s. Unused time rolls on. 5.45 s is the window, not a step cap. Settings `ai.chain.<job>` = ordered `[{provider, cap_ms}]`, last `null`; validated: fixed caps + 1.0 s <= window; adapter enforces.
- **Local** (F2): `local_deadline_ms = min(12 s, task_deadline - now - 2.15 s)`, only after cloud steps are exhausted; typical end <= t0+17.85 s; then `exhausted` -> core opens ask (FR-120).
- **Permits** (N1; ruling #9): cloud `Semaphore(2)`, local `Semaphore(1)` (Qwen serial) in ai-adapter. Core keeps no waiters: it fails fast, treating `busy` as that step done, if the wait would exceed `left - 1.0 s`. Wait counts in `queue_ms`.
- **Fence**: adapter keeps the highest `attempt_id` per `claim_key`; lower id -> `fenced`, providers killed.

## 4 Resource endpoints (HLD list; DTOs in `toolaah-ports`)
|path|method|body|resp|errors|
|---|---|---|---|---|
|/trades|POST|side, pricing_type, trade_type, counterparty_id, commodity_id, qty, rate fields, promised_date?|201 Trade{id, ref, version}|1001,1002,2002,3001|
|/trades/{id}|PATCH|partial; If-Match|200 Trade (save commit)|2001,2005,1006|
|/trades/{id}|GET|-|Trade + `reallot_state` PENDING\|DONE; ETag bumps on DONE (F7); **poll fallback**|1003|
|/trades/{id}/events|GET SSE|`Accept: text/event-stream`; `Last-Event-ID`|see below|1003|
|/trades/{id}/fix\|cancel\|side-fix\|premium|POST|action; If-Match|200|2001,1001|
|/allotments/impact|GET|trade_id, patch|impact preview|1003|
|/allotments/run\|manual|POST|date, party, peti / xlsx|202 job or 200 plan|2003,2004|
|/receipts, /bars/{id}, /bars/{id}/same-distinct|POST/PATCH|bars[]|200|2004,2003|
|/dos, /dos/{id}/approve|POST|trade ids, vault_id|201 DO (`POST /dos` may add optional `warning` {name, invoice_net_paise, allotted_paise?}: non-blocking; `name` is `invoice_amount_mismatch` (CR-087) or `rate_missing` (CR-107, `allotted_paise` absent); the DO view carries the same `warning`, computed on read)|2006,2007|
|/docs/{id}/v/{n}/file|GET|-|bytes + `ETag: sha256`|1003|
|/deliveries, /recon/eod, /asks/{id}/answer|POST|per HLD|200|1001|
|/parties..., /settings, /vaults, /issuers, /templates|per HLD|versioned|200|2001|
|/dashboard, /status, /pending, /events|GET|filters, cursor|page <= 200|-|
|/healthz, /readyz|GET|-|200 / 503 (quorum, fenced)|3001|
UI save = 200 after COMMIT (no AI/solver in the txn). Re-allot after COMMIT (M12). **Signal (Lakshmana 27 Nov, A15):** SSE push is primary; `GET /trades/{id}` poll (<= 250 ms) is the fallback if SSE is down or no event in 2 s.
**SSE contract:** `GET /v1/trades/{id}/events`, `Content-Type: text/event-stream`. Holds no DB connection (F12). Event name `reallot`; `id: <trade_id>:<seq>` (seq = alloc-commit event seq); `data: {"trade_id", "reallot_state": PENDING\|DONE, "version"}`; `retry: 2000`. Heartbeat comment `: ping` every 15 s. Reconnect: browser `EventSource` sends `Last-Event-ID`; server replays ids > that (at-least-once). After M12 COMMIT, in-process Notify fans out to SSE writers (t_alloc_commit -> write = t_visible). Fan-out budget: p50 5 / p95 30 / p99 50 / p99.9 200 ms (same class as outbox wake; walkthrough §4, M26).
ASSUME: wire fields `X-Elapsed-Ms`, `X-Budget-Ms`, `cloud_window_ms`, `local_deadline_ms`, `attempt_id`, `reallot_state`; SSE cap 32 streams.

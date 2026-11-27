# toolaah HLD part: NFR traceability (G3) v0.9, 27-11-26
Part of `03-hld.md`. All 21 NFRs of PRD v0.32: 18 in `02-prd.md` + 3 in `02-prd-channels.md`. C = component (03-hld.md §2), M = module (03-hld-modules.md).
|NFR|rule (short)|C|M|design answer|ADR|
|---|---|---|---|---|---|
|NFR-1|WA reply p95<=6 s (file 15, cloud 8, local 12), max<60 s|C5,C2,C3,C4|M23,M24,M29,M31,M21,M35,M36|reply latency t0->t7; 202 + outbox; one shared 8 s cloud window (sub-caps 3.0/1.5/rest >= 1.0 s, AI window 5.45 s), Qwen 12 s after; per-hop budgets + G7 method (03-hld-wa-path §1-2); all PROVISIONAL until shadow; ungated group dests add no gate DB read (ADR-021)|015,017,021|
|NFR-2|UI save p95<=300 ms, dashboard p95<=1 s|C2,C1|M25,M26,M09,M12,M32,M35,M36,M38|save hop 20+10+200+10=240 ms p95 (cap 300); qty-cut settle txn (M38) head hold p99 <= 60 ms at G-VPS limits (delta §2.3, 3 RTs under head), bench U3.24; re-allot after COMMIT p95 about 680 ms (LLD hop sum; cap 1.5 s, hard 3 s); UI gets `reallot_state` via SSE `GET /v1/trades/{id}/events`, GET `/v1/trades/{id}` poll as fallback; paced 64 KB blobs; confirm + send-gate are post-COMMIT outbox (not on the save path, ADR-021); G7: standby RTT p99<=40 ms, VPS fsync p99<=10 ms, direct path (no DERP)|017,018,008|
|NFR-4|same tests Linux + Windows (WSL2)|all|M33,M36|same Compose + images; CI on Linux + self-hosted Windows|008,013|
|NFR-5|core native Rust, no managed rt; Node WA edge only|C2,C3,C5|M37,M38,M29,M31|Rust core + ai-adapter; Node only in wa-bridge (+ Claude CLI subprocess); dep audit in CI|013|
|NFR-6|secrets out of images/git; DB off-internet; no loose files|C1,C2,C3|M33,M29,M30,M14|Compose secrets; postgres localhost + tailnet only; media in DB/object store with retention; photos/PDFs may go to AI (FR-63); no Aadhaar|014,015,016|
|NFR-7|host + AI cost per call report; no cap|C2,C3|M35,M29|attempt log with provider, latency, tokens; monthly report|015|
|NFR-8|acked event durable in 2 locations|C1,C1s|M01,M02,M34|`synchronous_commit=on` to `FIRST 1 (vps)` (`db.sync_mode = vps`, reserved `any1`/`any2`); VPS or link down => 503 / 3001 `QUORUM_LOST`; in-flight COMMIT => 503 / 3006 HELD; never async; ack at COMMIT return (M2); `flush_lsn` gate only UNKNOWN/startup; unclean-restart LSN fence; model-check|006,008,018|
|NFR-10|RTO 30 min, manual promote|C1s|M34|fence + promote script, runbook, monthly drill|006|
|NFR-11|one Compose file|all|M33|`deploy/compose.yaml` with profiles|008|
|NFR-13|secrets in mounted files, never images/env|all|M33,M04|`/run/secrets/*`; no `environment:`; pg-init reads file|014|
|NFR-15|named volumes only|C1,C3,C4,C5|M33|pgdata, walarchive, models, ai-cli-home, waqueue|008|
|NFR-16|races on bar/number/serial: exactly one wins|C2,C1|M12,M14,M09,M38,M21|row locks; partial unique index; locked `series` row (CN and DN own series, `note_number` unique; race test U3.23); party-send gate decision is exclusive at the M21 handoff (`FOR SHARE` vs close `FOR UPDATE`, U3.26)|017,020,021|
|NFR-17|repeat msg_id/idempotency key: drop, first result|C5,C2|M31,M03,M38,M21|bridge dedupe; `msg_claim` lease=`task_deadline`+5 s + attempt_id fencing; CAS take-over after expiry; sweeper every 10 s; dup in lease = 202, no re-run; DONE = stored first result (03-hld-wa-path §1, §4); settle confirm replay = stored result (`ask` ANSWERED, `settlement uq(trade_id, cut_msg_id)`); party-confirm outbox is idempotent on the same trade+complete|003,017,020,021|
|NFR-18|crash mid-write: no partial state|C2,C1|M01,M02,M14,M21,M03,M34,M38|one txn per write (settle = trade cut + number + settlement + note + event + outbox in one txn); blobs as paced <= 64 KB chunk txns + complete marker + GC; claim sweeper re-run with new attempt_id; outbox re-run; bridge replay; `HELD_GATED` party sends stay held across crash (ADR-021). VPS/link down => 503 / 3001 `QUORUM_LOST`; in-flight COMMIT => 503 / 3006 HELD. **Pre-build gate:** same-city direct VPS RTT p99<=40 ms, fsync p99<=10 ms under load, no DERP|016,017,008|
|NFR-19|core RSS <= 1 GB|C2|M37,M35|1 GB container limit; default tokio blocking pool + two Semaphore(1) (solver; render+parse); M28 child `--ingest`; 10 MB upload cap; streaming|013|
|NFR-20|images pinned by digest|all|M33|`image@sha256`; CI rejects tags|008|
|NFR-21|healthcheck every container|all|M33|per-service checks (deploy §1)|008|
|NFR-22|primary DB on Dipen's PC; one Linux sync standby on the VPS; no new Oracle VM|C1,C1s|M33,M34|`db.sync_mode = vps` (`FIRST 1 (vps)`; reserved `any1`/`any2`); Linux PG only; VPS/link down => 503 / 3001 `QUORUM_LOST`; in-flight COMMIT => 503 / 3006 HELD; deploy §3, ADR-008|002,006,008|
|NFR-23|config in files or DB Settings, not env|C2,C3,C5|M04,M33|`site.toml` via `--config`; DB settings|014|
|NFR-24|2nd allocation of a bar rejected|C2,C1|M12|partial unique index `allocation(bar_id)` live states|004,017|
|NFR-25|same party+qty+prem+day new msg_id: hold, ask, no write|C2|M03,M09,M20,M24,M38|unique index `trade(dup_key)`; conflict = hold + ask (FR-5); in model-check; qty-cut analogue proposed (delta T5)|003,017,020|
Count: 21/21 mapped. G3 check: `rg -o "^\|NFR-[0-9]+" 03-hld-nfr.md` = 21 rows.

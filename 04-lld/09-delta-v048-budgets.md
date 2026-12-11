# LLD W2/W3 delta v0.48: invoice + query_escalate budgets, Linux+Windows v0.3, 29-11-26
Nila. Part of `09-delta-v048-*`. Indrajit G4 R1 **M5**. p99 from `03-hld-delta-v048.md` v0.6 / ADR-029: supersede and escalate **p99 ≤ 85 ms**; **cap 150 is the p99 hard gate** (HLD / G7 fail line). p50 / p99.9 **ASSUME, indicative, not a gate** — a p99.9 of 200 ms is not permission to exceed 150 at p99. COMMIT wait p99 ≤ 50 ms (G-VPS). Rows marked **incl. COMMIT** have inclusive p99 ≥ 50 + work. No net I/O in any supersede / escalate / first-CURRENT / prompt / dest_jid / handoff txn. NFR-1/2 unchanged. Named benches in U3.30, evidence under `evidence/U3.30/` and `ops/bench/invoice_query/`. Linux+Windows: Win p99 for fsync paths is 2× Linux (same as v0.42 M31).

## 1 Component rows
|component|scope|p50|p99 (incl. COMMIT unless noted)|p99.9 (indicative)|mem|
|---|---|---|---|---|---|
|M14 ingest RECEIVED|trade FOR SHARE (opt) + invoice INSERT + head, incl. COMMIT|15 ms|**60 ms**|120 ms|2 MB (in M14)|
|M14 first-CURRENT|invoice FOR UPDATE + CAS + SAVEPOINT + head, incl. COMMIT|20 ms|70 ms (head <= 60; cap 150)|150 ms|2 MB|
|M14+M38+M09 supersede txn|both invoice FOR UPDATE + CAS immediately + bind_prompt FOR SHARE + settlement FOR SHARE + note ADJUST + invoice_adjust + notify + sheet-mirror outbox + head, incl. COMMIT|40 ms|**85 ms** (head hold <= 60; **cap 150 p99**)|200 ms indicative|4 MB|
|M25 confirm HTTP|in -> out incl. supersede txn + bind-token check|50 ms|110 ms|230 ms|in M25|
|M14 FR-156 prompt|invoice FOR SHARE, no CAS, + bind_prompt INSERT + outbox + head, incl. COMMIT|15 ms|**60 ms**|120 ms|1 MB|
|M20+M21 escalate txn|ask FOR UPDATE + banner INSERT + outbox INSERT + head, incl. COMMIT|20 ms|**85 ms** (head hold <= 60; **cap 150 p99**)|200 ms indicative|2 MB|
|M25 escalate HTTP|in -> out incl. escalate txn|25 ms|100 ms|220 ms|in M25|
|M21 `/ack` (this kind)|late ack UNKNOWN->DONE, no send, incl. COMMIT|15 ms|**60 ms**|120 ms|in M21|
|M21 retry txn|ask FOR UPDATE then outbox, attempts < 3, incl. COMMIT|15 ms|60 ms|120 ms|in M21|
|M21 hold txn (3rd pre-send fail)|CAS HELD, banner already present, incl. COMMIT|15 ms|60 ms|120 ms|in M21|
|M21 expiry sweeper|per row, recheck + UNKNOWN, never NEW; **cadence <= 1 s**, incl. COMMIT|3 ms|**65 ms** incl.|**100 ms** incl.|in M21|
|M21 query_escalate handoff|N1 unlocked read; lock NEW; `dest_jid FOR SHARE`; one UPDATE CLAIM+stamp of `allowlist_version` + lease `clock_timestamp()+10 s` (R2-1)|—|10 s cap (lease, not a txn p99)|—|0|
|M04 dest_jid write|live outbox/booking_post FOR SHARE + dest_jid bump + FR-2 + head, incl. COMMIT|15 ms|**60 ms**|120 ms|1 MB|
|M25 banners / dest-jid GET|read, <= 500 rows (no write COMMIT budget)|5 ms|30 ms|80 ms|2 MB|
|M32 SSE escalate / supersede banner|fan-out, 32-stream cap|5 ms|50 ms|200 ms|in M32|
|M31 send_log ATTEMPTING (this kind, CR-033)|append + fdatasync before GOWA (no PG COMMIT)|2 ms|10 ms (Win 20)|30 ms (Win 60)|+2 MB (shared index cap 1,000)|
|M31 send_log ACCEPTED|append + fdatasync before ack POST (no PG COMMIT)|2 ms|10 ms (Win 20)|30 ms (Win 60)|same|
|burst 20 supersede + 20 escalate|G7-7, G-VPS|—|each p99 still ≤ 85 / **cap 150 p99**|indicative|—|

Wake t5->t6 stays <= 50 ms. Head hold is the invoice / ask / head row time only (5+50). **Named benches (U3.30), inclusive COMMIT:** `bench_supersede_txn` (G-VPS, p99 <= 85 / cap 150, head <= 60), `bench_escalate_txn` (same), `bench_first_current`, `bench_burst20_invoice_query`. 3001 at BEGIN: 0 writes, retry same key. 3006/UNKNOWN on COMMIT: first result on same-key retry (banner already durable via T9).

## 2 Allocation
No per-request heap in txn fns beyond the request arena (F13). Invoice payload jsonb borrowed (`&RawValue`). Banner/dest list reuses a `Vec` cap 500. Paise `i64`, deltas computed in `i128`, no floats (NFR-16). Bind token is a stored key, not a session blob.

## 3 Bridge two-phase log (this kind)
Same ATTEMPTING/ACCEPTED contract as ADR-027 / U2.49. Call site is W1 `outbox_send` (U1.85): **CR-033** (approved, gates.md 09:05) adds a `query_escalate` branch so this kind also fsyncs ATTEMPTING before GOWA and ACCEPTED before `/ack`. Generic re-fetch / sweeper remains **disabled** for this kind (T7; table §2). ATTEMPTING-only on restart -> `/unknown` (terminal UNKNOWN, never resend). ACCEPTED -> re-POST ack (DONE, no second send). `/fail` only via `gowa_presend_class` (M4).

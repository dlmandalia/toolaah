# LLD delta v0.42: booking_post budgets, bridge log, Linux+Windows v0.4, 28-11-26 — G4 PASS (Indrajit R3)
Nila. Part of `08-delta-v042-*`. p99 from `03-hld-delta-v042.md` v0.4 and `01-budgets-*`. p50 / p99.9 **ASSUME** unless noted. COMMIT wait <= 50 ms (G-VPS). Intent is on the NFR-2 save path; everything else is after t7. NFR-1/2 unchanged. Named benches (L6) in U3.28, evidence under `evidence/U3.28/` and `ops/bench/booking_post/`.

## 1 Component rows
|component|scope|p50|p99|p99.9|mem|
|---|---|---|---|---|---|
|M09+M21 intent|+2 inserts inside M09 save|+0.5 ms|+2 ms (in M09 200 ms)|+5 ms|in M09 16 MB|
|M21 ack/post txn|`/ack` -> CAS + trade + alloc + series + outbox + head, incl. COMMIT|40 ms|85 ms (head hold <= 60; cap 150)|200 ms|4 MB (in M21 8 MB)|
|M21 `/ack` handler|HTTP in -> out incl. txn|45 ms|100 ms|220 ms|in M21|
|M21 `/fail` + retry txn|recheck + counters + next outbox, incl. COMMIT|10 ms|60 ms|120 ms|in M21|
|M21 hold txn (3rd fail)|CAS + alert + FR-88 note, incl. COMMIT|12 ms|60 ms|120 ms|in M21|
|M21 expiry sweeper|per row, recheck + UNKNOWN + SEND_UNKNOWN + alert, excl. COMMIT; **cadence <= 1 s** (L10)|3 ms|15 ms (+50 COMMIT)|40 ms|in M21|
|M21 unhanded scan|1/10 s, partial index|1 ms|5 ms|15 ms|< 1 MB|
|M21 classify-fail txn (L4)|unlocked outbox + CAS HELD_UNPOSTED + RETIRED + alert, incl. COMMIT|10 ms|60 ms|120 ms|in M21|
|M21 booking handoff lease|`claim_until = clock_timestamp() + 10 s` (R2-4, not txn `now()`) for this kind|—|10 s cap|—|0|
|M22 held alert|insert ON CONFLICT DO NOTHING|0.2 ms|1 ms|3 ms|0|
|M25 held list / alerts / digest|read, <= 500 rows|5 ms|30 ms|80 ms|2 MB|
|M25 clerk resend|CAS + outbox insert, incl. COMMIT|20 ms|80 ms|150 ms|1 MB|
|M25 clerk mark-sent|= ack/post txn + audit|40 ms|85 ms|200 ms|4 MB|
|M25 clerk drop|CAS + RETIRED + alerts, incl. COMMIT|20 ms|70 ms|150 ms|1 MB|
|M32 SSE `PENDING_POST`|fan-out, 32-stream cap|5 ms|50 ms|200 ms|in M32|
|M31 send_log ATTEMPTING|append + fdatasync before GOWA|2 ms|10 ms (Win 20)|30 ms (Win 60)|+2 MB (index <= 1,000 open keys)|
|M31 send_log ACCEPTED|append + fdatasync before ack POST|2 ms|10 ms (Win 20)|30 ms (Win 60)|same|
|M31 restart scan|replay log tail <= 10 MB|50 ms|300 ms|1 s|transient 16 MB|
|M33 env guards|startup only, once|5 ms|50 ms|100 ms|0|
|**confirm -> HELD_UNPOSTED** (3 pre-send fails, bridge up)|intent + 3 handoffs + 2 backoff jitters + 2 `/fail`+retry + hold + 3× outbox wake 50 ms + 3× fsync + 3× GOWA reject RTT|1.5 s|**<= 10 s** (L10)|20 s|—|
|confirm -> SEND_UNKNOWN|unhanded wait + 10 s lease + <= 1 s sweeper|—|<= 11 s + unhanded|—|—|

Wake t5->t6 stays <= 50 ms (`01-budgets-core.md` M21). Jitter applies to the **2** backoffs, not 3 (L10). M31 t6->t7 grows by 2 fsyncs (<= 40 ms Win p99), inside its 3 s p99. **Named benches (L6, R2-5, U3.28):** `bench_ack_post_txn` (G-VPS, p99 <= 85 / cap 150, head <= 60), **`bench_intent_txn`** (t4→t5, head 5+50), `bench_confirm_to_held` (p99 <= 10 s), `bench_burst20_booking`.

## 2 Allocation
No per-request heap in txn fns beyond the request arena (F13). `payload` jsonb borrowed (`&RawValue`), sha256 on stack. Held list reuses a `Vec` cap 500. Bridge log index: `Map<idem_key,{att,phase}>` cap 1,000 (oldest ACCEPTED+confirmed evicted); over cap with only open entries -> `SendLogError::Full` -> do not send, `/fail {class:'local_log'}`.

## 3 Bridge two-phase log (U2.49, `toolaah-wa-bridge/src/send_log/**`)
File `<data_dir>/send_log/booking.jsonl`, append-only, one JSON line `{idem_key, att, phase, caller_id?, wa_msg_id?, at}`. Per send: (1) append `ATTEMPTING` + fdatasync -> (2) GOWA -> (3) on accept append `ACCEPTED(+wa_msg_id)` + fdatasync -> (4) POST `/ack` until 200 -> (5) append `CONFIRMED` (no fsync). Restart: last phase ATTEMPTING -> POST `/unknown` (never resend); ACCEPTED -> re-POST `/ack` (idempotent, L2; late ack after UNKNOWN posts, R2-1); CONFIRMED -> nothing. Torn last line is ignored; the previous complete record stands (torn ACCEPTED -> ATTEMPTING -> `/unknown`, safe; torn ATTEMPTING -> GOWA never called). Rotation at 10 MB: rewrite open keys, fsync, rename, fsync dir. W1 hook: **CR-031** (owner U1.85, `outbox_send/booking_send_hook.ts`). Generic re-fetch skips this kind.

## 4 Linux + Windows
- **fsync:** Linux `fdatasync` (`fs.fdatasyncSync`); Windows `FlushFileBuffers`. NTFS p99 2×. Dir fsync after rename: Linux `open(dir)+fsync`; Windows `MoveFileEx(MOVEFILE_WRITE_THROUGH)` via `fs.renameSync` + reopen check; rotation only at startup on Windows.
- **Paths:** `data_dir` from site config; `path.join`; no hardcoded `/`.
- **Crash tests:** Linux `kill -9`; Windows `taskkill /F` + `Stop-Process -Force` (U3.27/U3.28, `tools/test-all.ps1`).
- **Clock (L7, R2-4):** lease deadline is DB `claim_until = clock_timestamp() + 10 s`, not txn `now()` and not core `Instant`. Pull carries `lease_remaining_ms` from `clock_timestamp()` at response build; the bridge start-guard uses that; GOWA call timeout < lease − RTT margin. Wall time only for audit.
- **Postgres:** plpgsql triggers, same on Linux VPS and Windows PC primary.
- **Env guards (W6):** cargo features `gowa-prod` / `fake-transport` with `compile_error!` if both; bridge `build:prod` excludes `src/fake/**`; prod+`transport=fake` and non-prod+GOWA creds refuse start; non-prod `sheet_mirror` id ≠ `live_sheet_id`. Tests in U2.49.

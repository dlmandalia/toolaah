# CR-162 defects (live U3.22 `notes`, run.log)

Run: `bash evidence/CR-162/run.sh` (scratch project `toolaah-cr162`, 55432 not published), checkout
8751f34a on base d7858448. Result of the four FR-126 ATs: `notes::sc16::at_fr_126_a`, `_b`, `_c`
and `_d` all FAILED.

The fix's own hop works: each qty cut wrote its `settle_prem` ask and, in the same txn, one
`wa_reply` outbox row to the bullion group with the `q_no` (run.log "## outbox rows": rows 1 to 4,
`Q-001` to `Q-004`, `reply_to` NULL). The first hop after the outbox row fails, so the later hops
were never reached.

## Failing hops after the outbox row

| # | Test | Hop | Log lines |
|---|------|-----|-----------|
| 1 | `notes::sc16::at_fr_126_a`, `_b`, `_c`, `_d` | Bridge pull: core `GET /v1/wa/outbox` never hands the queued rows to the bridge, so no stub send | `test notes::sc16::at_fr_126_a ... Error: settle_prem ask Some("Q-001") posted in 120363000000000101@g.us: not seen after 60 polls` (same for Q-002 to Q-004); outbox rows `1 \| wa_reply \| NEW \| 120363000000000101@g.us \| \| Q-001 Cut on T-0010: 35 kg, sq-off MCX 152439. Reply to this message with the buyback premium.` (rows 2 to 4 alike, all still `NEW`, never `CLAIMED`); `$ curl -s http://127.0.0.1:18083/test/sends` -> `[]`; `toolaah-wa-bridge` logged only `toolaah-wa-bridge test listener on 0.0.0.0:8080` (no `outbox_poll_failed`, no `outbox_errors`); core logged no outbox line. |

Likely cause of row 1, read from the code and not proven in this run (no fix here: the files are
outside CR-162's owned paths). In the test stack core runs on the `FakeClock` that only
`POST /v1/test/clock` moves (`crates/toolaah-core-bin/src/app.rs` module doc). `WaOutbox`
(`crates/toolaah-core-bin/src/bridge.rs` ~line 160) claims once and then waits `POLL_STEP` with
`self.clock.sleep_until(next)`, and the bridge long-polls with `wait_ms` 25000
(`toolaah-wa-bridge/src/outbox_send/index.ts` `WAIT_MS`). So a long-poll that started before the
cut found nothing and then sleeps on a clock `sc16` never advances; the rows stay `NEW`.

## Hops not reached

- Allowlist and dest checks, stub send, and the answer being matched to the ask were not reached
  because of row 1. The reply-to-ask hop is expected to fail next: the bridge ack does not store
  the sent `gowa_msg_id` and no code maps a group reply's `reply_to_msg_id` to an ask (spec
  Assumptions; `bridge.rs` module doc).

## Other failures in the same run (not FR-126, not CR-162 scope)

- `notes::sc15::at_fr_124_b`: `allot on the delivery day -> 422 ... "excess qty_delta is zero"`.
- `notes::sc15::at_fr_124_c`: `explicit allot of a future sale -> 200 (want a refusal): {"lines":[]}`.
- `notes::sc17::at_fr_128_a`, `_b`: `bridge answered the inbound webhook with Some(400)`.

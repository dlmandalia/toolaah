# CR-163 defects (live U3.22 `notes`, run.log)

Run: `bash evidence/CR-163/run.sh` (scratch project `toolaah-cr163`, 55432 not published, under
`flock /home/dipen/.toolaah-factory/live-u322.lock`). Result of the four FR-126 ATs:
`notes::sc16::at_fr_126_b` ok; `_a`, `_c` and `_d` FAILED at a hop after the ask.

## The CR-163 hop works

The bridge long-poll now gets the queued rows: after the run every `wa_reply` ask row is `CLAIMED`
(CR-162's run had all of them `NEW`, attempts 0, and `GET /test/sends` was `[]`), the stub got the
ask (`## stub sends`: `{"seq":8,"kind":"text","path":"/send/message","fields":{"phone":
"120363000000000101@g.us","message":"Q-003 Cut on T-0012: 35 kg, sq-off MCX 152439. Reply to this
message with the buyback premium."}, ...}`), and the suite's ask check passed for every FR-126
test: the first error is no longer `settle_prem ask Some("Q-001") ... not seen after 60 polls` but
the settlement step after it.

## Failing hops after the ask (not fixed here: outside the owned paths)

| # | Test | Hop | Log lines |
|---|------|-----|-----------|
| 1 | `notes::sc16::at_fr_126_a`, `_c`, `_d` (and `notes::sc17::at_fr_128_a`) | Group reply to the ask -> settle: the settlement never appears | `test notes::sc16::at_fr_126_a ... Error: settlement #1 of trade 10: not seen after 60 polls`; `_c`: `settlement #1 of trade 13`; `_d`: `settlement #1 of trade 14`; `at_fr_128_a`: `settlement #1 of trade 15`. Asks after the run: `1 \| settle_prem \| Q-001 \| 120363000000000101@g.us \| OPEN` (all five `OPEN`). Core: `toolaah-core-bin: Asks unset: no valid default_issuer setting` and `toolaah-core-bin: WARN port Asks not wired in the test stack; placeholder answers 503`. |
| 2 | every ask row (`wa_reply` with `reply_to` NULL and no `claim_key`) | Bridge ack after the send: the bridge sends the text, then cannot find stamps and never acks, so the row stays `CLAIMED` and is sent again after the lease | `toolaah-wa-bridge-1 \| {"event":"outbox_errors","errors":[{"code":"INTERNAL","num":9001,"source":"stamps","outbox_id":1,"message":"no claim_key or reply_to"}]}` (ids 1 to 5, then 1 to 4 again); outbox rows `1 \| wa_reply \| CLAIMED \| 120363000000000101@g.us \| \| Q-001 Cut on T-0010: ...` (rows 2 to 5 alike). Source: `toolaah-wa-bridge/src/outbox_send/index.ts` `handleGeneric` (`internal('stamps', item.id, 'no claim_key or reply_to')` after `send`). |

Likely causes, read from the logs and code and not proven in this run:

- Row 1: the `Asks` port is unset in the test stack (no valid `default_issuer` setting), so the
  group reply to `Q-00x` cannot be matched to the ask and answered; the asks stay `OPEN`. The
  missing ack of row 2 also means core never learns the sent `gowa_msg_id` that a quoted group
  reply would point at.
- Row 2: a core-originated message that is not a reply to an inbound message has no stamps
  (`t0`/`t1`) to look up, so the bridge's generic path refuses to ack it. The fix belongs in
  `toolaah-wa-bridge/**` (read-only here) or in what core puts in the ask row's payload
  (`crates/toolaah-notes`, not owned here).

## Outside FR-126, seen in the same run

- `notes::sc15::at_fr_124_c ... Error: core GET /v1/vaults -> 404:` (no `/v1/vaults` route in
  core; unrelated to the outbox).

# CR-164 defects (live U3.22 `notes`, run.log)

Run: `bash evidence/CR-164/run.sh` (scratch project `toolaah-cr164`, 55432 not published, under
`flock /home/dipen/.toolaah-factory/live-u322.lock`). On the stack the core answers
`GET /v1/vaults` 200 with both seed vaults (id 1 active, id 2 inactive). Of the four ATs this CR
covers, `notes::sc15::at_fr_124_a`, `at_fr_124_b`, `at_fr_124_c` and `at_fr_125_a` are all `ok`;
CR-163's run had `at_fr_124_c ... Error: core GET /v1/vaults -> 404`.

`wire/mod.rs` was not edited: `build.rs` registered `wire/vaults.rs` from its `//! ORDER: 70`
header (the crate builds and `wire_vaults.rs` reaches `toolaah_core_bin::wire::vaults`).

## Defects in this CR

None.

## Holdout tests that look wrong

None.

## Seen, not caused or fixed here (outside the owned paths)

| # | Test | Hop | Log lines |
|---|------|-----|-----------|
| 1 | `notes::sc16::at_fr_126_a`, `_c`, `_d`, `notes::sc17::at_fr_128_a` | Group reply to the `settle_prem` ask -> settle: the settlement never appears | `test notes::sc16::at_fr_126_a ... Error: settlement #1 of trade 10: not seen after 60 polls` (`_c` trade 13, `_d` trade 14, `at_fr_128_a` trade 15). Same four failures and messages as evidence/CR-163/run.log and evidence/CR-163/defects.md row 1. |
| 2 | every ask row | Bridge ack after the send | `toolaah-wa-bridge-1 \| {"event":"outbox_errors","errors":[{"code":"INTERNAL","num":9001,"source":"stamps","outbox_id":1,"message":"no claim_key or reply_to"}]}`; same as evidence/CR-163/defects.md row 2. |

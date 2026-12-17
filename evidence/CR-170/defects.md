# CR-170 defects (D-650; live runs run.log and run-0b4d531e.log)

Two live runs, both `bash evidence/CR-170/run.sh` on Linux (WSL2 Ubuntu 24.04), scratch project
`toolaah-cr170`, 55432 not published (`ss` count 0), DB reached at the scratch Postgres container
through `TOOLAAH_REPLAY_DB_ADDR`, under `flock /home/dipen/.toolaah-factory/live-u322.lock`.
`cargo test -p toolaah-e2e replay -- --include-ignored --test-threads=1`.

| log | commit | result |
|---|---|---|
| `run-0b4d531e.log` | 0b4d531e (holdout-writer harness) | 24 passed, 4 failed |
| `run.log` | 966b2809 (`alloc_run_after` with no trade is `RunError::Case`) | 21 passed, 8 failed |

`run-0b4d531e.log` was written in the job folder, so its log paths point there; its service logs
were the same 16/5/2/1 lines as this run's. The service logs here are from `run.log`. No assertion
was changed in either run.

## What the harness fixed (the CR-170 root causes)

- **0 "repeat of an earlier trade" replies** in both runs (outbox query), after every full-corpus
  replay plus the smoke and duplicate-webhook tests in one process.
- The seed ran once: the 8 `seed.toml` parties (`GC-*` codes, AMS at 5 bp),
  `fr60_bullion_jid` ver 2 = `"120363000000000000@g.us"` and `default_issuer` = `"1"`, then a
  restart of core, bridge and AI adapter. Core's second boot no longer logs `Asks unset` or
  `DoService unset` (`toolaah-core.log`).
- Isolation worked: every WA trade is void at the end, no claim is left `IN_PROGRESS`, the
  `seed_bars` UI buy trades and receipts were accepted.
- In `run-0b4d531e.log`, `replay_corpus_twice_same_result` passed (same `check` list, writes, asks,
  eyes and reply match in both passes).

## `alloc_run_after` with no trade (review finding 3): now a `RunError::Case`

GC-04a is `path: cloud` and writes no trade until CR-171 lands, so `alloc_run_after` has no
counterparty. At 0b4d531e this skipped the allotment call. At 966b2809 it is
`RunError::Case` ("alloc_run_after: the case wrote no trade, so there is nothing to allot").

Consequence in `run.log`: every test that replays the whole corpus through `tests.rs`
`replay_all` (`at_nfr_1_a`, `at_nfr_4_a`, `full_golden_set_replays_within_5_min_on_fake_clock`,
`replay_harness_overhead_within_5_20_50_ms`, `replay_records_t0_to_t7_per_message` and
`replay_corpus_twice_same_result`) now stops at GC-04a with that error, so GC-04b is not reached
and `at_nfr_4_a` no longer prints its per-case mismatch list. The per-case list is in
`run-0b4d531e.log`, and the per-message table below covers GC-01a to GC-04a. These tests go
green only when GC-04a writes its two trades (CR-171).

## Cloud-path cases still failing: waiting on CR-171 (#888)

The AI adapter ran the real chain (`toolaah-ai-adapter.log`: `cli not signed in`), and every text
reply is "Some details are missing or wrong. Please check and send again." (the `VALIDATION`
group note, `crates/toolaah-notify/src/confirm/mod.rs:140`). Mismatches from `run-0b4d531e.log`:

| case | path | mismatch |
|---|---|---|
| GC-01a | cloud | writes: expected 1, got 0; expected no reply, got 1 text send |
| GC-01b | cloud | writes: expected 1, got 0; eyes: expected true, got false |
| GC-01e | cloud | asks: expected 1, got 0; eyes false; no reply matched /(?i)(mcx.*net\|net.*mcx)/ |
| GC-01i | cloud | writes: expected 1, got 0; eyes: expected true, got false |
| GC-03a | cloud | writes: expected 1, got 0; asks: expected 1, got 0 |
| GC-03b | cloud | expected no reply, got 1 text send |
| GC-04a | cloud | writes: expected 2, got 0; eyes: expected true, got false (in `run.log`: `RunError::Case`, above) |

GC-01a is the smoke case, so these also fail the smoke test and
`replay_duplicate_webhook_is_idempotent` ("first delivery writes 0, want 1").

Note for CR-171: on this base `InboundFlow` has no AI fallback at all (its module doc,
`crates/toolaah-wa-flow/src/inbound_flow/mod.rs:36-37`: "Not implemented yet: the AI fallback, M20
asks and the 45 s holding reply. An unreadable message is treated as chat."), and
`wire/wa_flow.rs` says `app.rs` does not set the AI adapter URL yet. A `mock` provider in the test
stack alone may therefore not turn these cases green.

## Code-path cases still failing: product-side, not the harness (review finding 1)

Root cause: core's WA inbound flow on this base does not implement the behaviour these cases
expect. The harness delivers the messages correctly; core claims each one, classifies it as chat,
and closes the claim with 200 and nothing else. There is no harness gap to fix.

### Evidence 1: what core did with each message (`run.log`, per-message table)

Every message of the six cases has a `msg_claim` row `DONE 200` in all 6 full-corpus replays,
with no trade, no 👍 and no reply on the messages below, and the DB has 0 `ask` rows in total:

| case | message | claim (6 runs) | trades | 👍 | replies |
|---|---|---|---|---|---|
| GC-01h | M1 (bare number) | DONE 200 | 0 | 0 | 0 |
| GC-02b | M2 (`N more`, quotes M1) | DONE 200 | 0 | 0 | 0 |
| GC-02c | M2 (`Total 6`, quotes M1) | DONE 200 | 0 | 0 | 0 |
| GC-02d | M2 (`Total 6`, quotes M1) | DONE 200 | 0 | 0 | 0 |
| GC-02e | M1 (`Total 10`, no quote) | DONE 200 | 0 | 0 | 0 |

The openers (GC-02b..d M1) each wrote their trade and 👍 (6 of 6), so parties, group JID,
clock and isolation were right for these cases. GC-04b is not reached in `run.log` (see above);
in `run-0b4d531e.log` it wrote both trades and got 0 asks.

The core log has no per-message lines: the WA flow (`crates/toolaah-wa-flow`,
`wire/wa_flow.rs`, `wire/apply_deal.rs`) does not log, so `toolaah-core.log` only shows the boot
lines. The claim rows above are core's own record of each message.

### Evidence 2: how the code parser reads each message

A scratch probe outside the repo (path deps on this branch's `toolaah-wa-parse`,
`toolaah-wa-flow` and `contracts/ports`) ran `WaParser::parse` with both group JIDs set, chat
`120363000000000000@g.us`, and `reply_to_msg_id` set where the case quotes, plus
`qty_cut::premium_paise`:

```
GC-01h M1 "149450": Err Ambiguous("mcx", "net")                         premium_paise=Some(14945000)
GC-02b M2 "10 more": Ok kind=Some("top_up")                             premium_paise=None
GC-02c M2 "Total 6": Ok kind=Some("top_up")                             premium_paise=None
GC-02e M1 "Total 10": Ok kind=Some("top_up")                            premium_paise=None
GC-04b M1 "2 peti -1100 Chintamani": Ok kind=Some("trade")              premium_paise=None
GC-04b M3 "Mcx price 3 peti - 177008 , 1 peti - 176500": Ok kind=Some("fix")  premium_paise=None
```

### Evidence 3: the code path in core (`crates/toolaah-wa-flow/src/inbound_flow/mod.rs`)

- `DEAL_KINDS` is `["trade", "fix", "cancel"]` (line 61). `classify` (lines 346-367) makes a
  `Deal` only for those kinds; a parse `Err` (`Ambiguous`) or kind `top_up` is not a deal. A
  message with no quote is then `Chat`; a quoted one is `Answer`.
- `run` closes `Chat` with 200 and no reply (lines 395-397). `run_answer` closes with 200 and no
  reply when the text is not a rupee premium (lines 472-475), which is the case for `Total 6` and
  `10 more`.
- M20 asks are not routed from WA: `NoAsks` answers every `Asks` call with `BUSY` (lines
  163-195), and the module doc says M20 asks are not implemented (lines 36-37).
- `fix` is a deal, but `wire/apply_deal.rs` (`PetiDeal`, doc lines 6-8 and 40-42) refuses any kind
  other than `trade` with `VALIDATION`; FR-5 asks and `fix` are listed as follow-ups.

So per case:

| case | expected | why core does not do it |
|---|---|---|
| GC-01h | 1 ask "MCX or net", 👀 | `Ambiguous` bare number is chat; no M20 ask from WA |
| GC-02b | `10 more` writes a 2nd trade | `top_up` is not a deal kind; quoted non-premium reply is chat |
| GC-02c | reply "already 6" | same: `top_up` quoted reply is chat, no reply |
| GC-02d | reply "already 6" | same |
| GC-02e | 1 ask, 👀 | unquoted `top_up` is chat; no M20 ask from WA |
| GC-04b | 1 ask on the part-fix | `fix` reaches `PetiDeal`, which refuses non-`trade` kinds; no M20 ask from WA |

These need product work in `crates/toolaah-wa-flow` and `crates/toolaah-core-bin` (FR-70/FR-71
top-up handling, FR-108 bare-number ask, M20 asks from WA, MCX fix apply). That is outside this
lane (`crates/**` is read only for CR-170). Under AC8 only cloud-path failures are allowed, so
**AC8 is not met for these 6 cases**, and AC9 is not met in `run.log` because
`replay_corpus_twice_same_result` stops at GC-04a. Both need a ruling from the lane owner.

## Other notes

- The golden README (`tests/golden/booking/README.md` line 15, "Extra keys, which the loader
  ignores: ... `given` (preconditions) ...") still says the loader ignores `given`. That tree is
  read only for this unit; the line needs a holdout-lane corpus edit.
- `fr60_bullion_jid` stays at the corpus group after a run (new version, no teardown), as the spec
  assumes. Only the scratch project was used.
- `seed_bars` uses a brand unique to each call (`CR170 RPL...`), not a fixed brand. A fixed brand
  would hit the FR-102 duplicate bar key `(supplier, brand_norm, bar_no)` on the second replay of
  GC-04a in the same DB.
- Windows run: not done. The Windows PC stack was not available to this session; both runs are
  Linux only.

# ops/model-check-booking (U3.28, M09+M21)

Stateright model of booking_post: the intent, handoff, bridge, ack/post, retry, hold, expiry,
classify-fail, clerk and ask-answer transactions (`.claude/skills/kitchen-model-check`). Sources:
`04-lld/08-delta-v042-table.md` §2 (edge set) and §3 (state, actions, P1-P14, broken variants),
`04-lld/08-delta-v042-txn.md` §1-5, `04-lld/08-delta-v042-data.md` §2. Own Cargo workspace (nested
`[workspace]`, so the root workspace ignores it); `stateright = "=0.31.0"` pinned, `Cargo.lock`
committed. Safety only: the liveness timings of table §3 (40 s, 10 s, lease + sweeper) are out of
scope.

## Run

Linux (bash):

```
cd ops/model-check-booking
cargo test --release --locked
cargo run --release --locked -- correct
cargo run --release --locked -- l3-ask-before-booking-post
```

Windows (pwsh):

```
Set-Location ops\model-check-booking
cargo test --release --locked
cargo run --release --locked -- correct
```

`cargo test` runs the correct model to completion (no counterexample, every `sometimes` example
reached) and one test per broken variant, each asserting that its named property fails. The runner
exits 0 when every property holds, 1 with the counterexample printed when one fails, 2 on bad usage.
The whole suite explores about 1.2 M states in seconds (budget: 10 min).

## Model

State (table §3): `bp{state, auto, manual, seq, ver, ack_kind}` plus `acked_by`, `seen`,
`ack_outbox_id`, `dup_seq`, `trade_day` and the open ask; outbox rows `{attempt, state,
claim_until}` (lease live or past) with the bridge log per row (handed, sent); `trades`;
`group_msgs` (auto or manual); live non-WA `alerts`; `gowa_presend_class` (whether the ambiguous
`timeout` class is in it); the trade day. Booking states and edges are exactly table §2; `NEW` is
not a durable state (the durable-NEW variant is the only way to write it).

Actions: intent (booking SENDING + outbox NEW in one commit), handoff with a 10 s lease,
classify-fail at handoff, lease expiry, bridge send (start-guard: lease live), device ack with each
outcome (post; F6 conflict -> ACKED + ask; 23505 at the trade insert -> `ROLLBACK TO SAVEPOINT` ->
ACKED + ask), `/fail local_log` (retry, 3rd fail holds), `/fail timeout` (only a retry if the class
is in `gowa_presend_class`, else the `/unknown` path), `/unknown`, the lease sweeper, clerk
mark-sent (human-ack, each outcome), clerk resend and drop, ask answered same / F6 changed again /
distinct (`dup_seq + 1`) / expired, a Settings write, and midnight. Bridge calls stay enabled after
they are stale, so the model covers **re-ack after POSTED/DROPPED**, **stale `/fail` and
`/unknown`**, and the **late ack on an UNKNOWN row (R2-1)**, including after a clerk resend. Every
action is one committed transaction; each CAS bumps `ver`; F8 is the lock sequence of each txn
checked against `contracts/sql/lock_order.txt` (read at compile time).

## Bounds

| Constant | Value | Meaning |
|---|---|---|
| `MAX_AUTO` | 3 | auto attempts per resend chain (`auto_attempts <= 3`) |
| `MAX_MANUAL` | 1 | clerk resends |
| `MAX_BOOKINGS` | 2 | confirms of the one deal: the first and one re-confirm; only the first booking acts after its intent |
| `MAX_ASKS` | 2 | asks raised per booking (F6 conflict, 23505, ask re-raised) |
| `MAX_DAY` | 1 | one midnight between intent and post |

The correct model has about 262 k unique states.

## Properties

| Name | Kind | Property | LLD source |
|---|---|---|---|
| P1 | always | `trades(bp) <= 1` | table §3 |
| P2 | always | a trade's booking has `ack_kind` in {device, clerk} (FR-143) | table §3 |
| P3 | always | clerk ack => `seen_in_group` and `acked_by` (FR-148) | table §3 |
| P4 | always | no booking outbox row returns to NEW or goes DEAD | table §3; data §2 T2 |
| P5 | always | `auto_attempts <= 3` | table §3 |
| P6 | always | at most 1 live (NEW/CLAIMED) outbox row per `idem_key` | table §3 |
| P7 | always | no auto send from SEND_UNKNOWN | table §3 |
| P8 | always | SEND_UNKNOWN and HELD_UNPOSTED have a non-WA alert | table §3 |
| P9 | always | auto group messages <= 1 per booking (a manual resend may add) | table §3 |
| P10 | always | DROPPED never posts (no trade) | table §3 |
| P11 | always | the trade's `trade_day` is the intent's `trade_day` | table §3 |
| P12 | always | no DELETE of a live booking outbox row (L1) | table §3; data §2 T7 |
| P13 | always | a re-ack after POSTED does not change the booking | table §3; txn §3 (L2) |
| P14 | always | outbox UNKNOWN -> DONE only with the parent POSTED/ACKED (R2-1) | table §3; data §2 T2 |
| EDGES | always | every booking_post insert is SENDING and every state change is in the edge set | table §2 |
| F8 | always | each txn takes its locks in `lock_order.txt` order | txn §1 |
| S_RECONFIRM | sometimes | a re-confirm after DROPPED is reachable | table §1 R3-3a; data §1 `uq_bp_dup` |
| S_CLASSIFY_HELD | sometimes | a classify-fail holds the booking: HELD_UNPOSTED, alert, row RETIRED | txn §4 (L4) |
| S_CONFLICT_DONE | sometimes | an F6-conflict ack leaves the booking ACKED with its row DONE | txn §3 (L8) |
| S_DUP_ACKED | sometimes | a 23505 at the trade insert ends ACKED with an ask | txn §3 (L9, R2-6) |

The four `sometimes` properties exist only because no `always` property can catch their variant:
each of those variants loses a reachable outcome rather than reaching a bad state. A `sometimes`
property fails when its example is reached nowhere in the whole state space.

## Broken variants

| Variant (`cargo run -- <name>`) | What it breaks | Fails |
|---|---|---|
| `uq-bp-dup-no-dropped-exclusion` | `uq_bp_dup` without `WHERE state <> 'DROPPED'` | S_RECONFIRM |
| `acked-drop` | clerk drop allowed from ACKED | EDGES |
| `durable-new` | the intent commits a durable NEW booking | EDGES |
| `l1-delete-reinsert` | the sweeper DELETEs the live row and reinserts it NEW | P12 |
| `l2-re-ack-to-acked` | a re-ack after POSTED/DROPPED moves the booking to ACKED | P13 |
| `l3-ask-before-booking-post` | ask-answer locks `ask` before `booking_post` | F8 |
| `l4-classify-fail-leaves-sending` | classify-fail retires the row but leaves SENDING | S_CLASSIFY_HELD |
| `l5-settings-adds-fail-class` | a Settings write adds `timeout` to the `/fail` classes | P9 |
| `l8-conflict-leaves-claimed` | the F6-conflict branch leaves the outbox row CLAIMED | S_CONFLICT_DONE |
| `l9-23505-to-500` | 23505 at the trade insert is a 500 (no `ROLLBACK TO SAVEPOINT`) | S_DUP_ACKED |
| `r2-1-unknown-done-parent-sending` | a late ack marks the UNKNOWN row DONE with the parent still SENDING | P14 |

## Not covered

Table §3 also asks for the "v042b :34" broken-variant list. `03-hld-delta-v042b.md` is not in this
repository, so that list cannot be read; the variants above are the explicit list of table §3
(R3-3, L1-L5, L8, L9, R2-1). The gap is also noted in `evidence/U3.28/scope-note.md`.

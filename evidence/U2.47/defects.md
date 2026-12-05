# U2.47 defects and decisions for the merger

Issue #368, job 205-u2-47-m09-m21. Paths outside U2.47's `owned_paths` are listed here, not edited.

## (a) `src/handoff/mod.rs` does not declare `booking_post` (U2.44)
`crates/toolaah-outbox/src/handoff/mod.rs` on the base has no `mod booking_post;`. U2.47 owns
`src/handoff/booking_post/**` (takeover, L4), so the module is included from
`crates/toolaah-outbox/src/booking_post/mod.rs` with
`#[path = "../handoff/booking_post/mod.rs"] pub mod handoff;` and is reached as
`toolaah_outbox::booking_post::handoff`. Merger: when U2.44's file gains `pub mod booking_post;`, drop
the `#[path]` include so the file is compiled once.

## (b) `tests/handoff/main.rs` does not declare `booking_post` (U2.44)
`crates/toolaah-outbox/tests/handoff/booking_post/{classify_fail,lease}.rs` are included from
`crates/toolaah-outbox/tests/booking_post/main.rs` with `#[path]`, as modules
`booking_post_classify_fail` and `booking_post_lease`. Same follow-up as (a).

## (c) No `ErrorCode` variants for 2014-2018
`contracts/ports/src/error.rs` and `contracts/errors.toml` have no 2014-2018. `BookingPostError::code_num`
returns the numbers from `04-lld/00-error-codes-2.md` (2014 State, 2015 BullionPinned, 2016
SeenRequired, 2017 Guard, 2018 NotPresend). A CR that adds the variants can switch `code_num` to them.

## (d) `BookingPostError::BullionPinned` (2015)
`-api.md` §4 lists no variant for 2015, but the allowlist refusal is 2015 BULLION_JID_PINNED
(00-error-codes-2.md, T6). One variant was added for it. `F6Conflict` is Ok-side at HTTP; its
`code_num` is 2002 DUPLICATE_HELD ("ask opened").

## (e) FR-2 event rows under Postgres
The fake records one FR-2 event per edge with the CAS. The Postgres txns take the `ledger_head` lock
last (`SELECT .. FROM ledger_head WHERE id = 1 FOR UPDATE`); appending the `event` row under it is the
ledger writer's job (M02), so `event` is not written by `txn/*.rs` and is not in the lint's side-table
list. The allocation and series statements are slot placeholders (real logic is F7/M10).

## (f) Sweeper is one row per txn
A multi-row sweeper txn would lock the second row's `booking_post` after the first row's `outbox`
write (F8 break). `txn::expire::sweep_one` expires one row per txn; `sweep` loops txns.

## (g) Lock-order lint modelling
Loops are walked 0, 1 and 2 rounds; `ROLLBACK TO SAVEPOINT x` drops the statements since
`SAVEPOINT x` from the path (Postgres releases those locks and keeps the earlier ones, R3-1).
`FOR KEY SHARE` is mapped too (stricter than the LLD list). Case (c) (holding worker, N1) is U2.44's lint.

## (h) Postgres SQL not executed here
`cargo check -p toolaah-outbox --features postgres` compiles the `pg` modules; running them, raw-SQL
R1-R25, pg_locks and races are U3.28. The F6 predicate under Postgres is a payload hash check plus the
`dup_key` trade check; U3.28 confirms it against the real M09 rule.

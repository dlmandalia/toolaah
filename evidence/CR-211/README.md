# CR-211 evidence: prod boot fills the Ledger (M02) slot from `Deps.ledger`

Runs on the WSL2 host (Ubuntu 24.04 on Windows; WSL2 counts as the Windows host), cargo 1.100.0.
No test needs a live database: the `PgDb` is lazy on the unreachable `127.0.0.1:1`, and `MockDb`
panics on any call.

| Log | Command | What it proves |
|---|---|---|
| `tests.log` | `cargo test -p toolaah-core-bin --locked --test wire_ledger --test test_mode --test wire_units_ingest` | (a) and (b) below in the default (`postgres`) build; `test_mode` and `wire_units_ingest` pass unchanged. |
| `test-mode-test-clock.log` | `cargo test -p toolaah-core-bin --locked --features test-clock --test test_mode` | The test-stack placeholder tests pass unchanged: 7 passed, 1 ignored (`test_stack_boots_on_postgres_and_is_ready` needs `TOOLAAH_TEST_DB_URL`). |
| `no-postgres.log` | `cargo test -p toolaah-core-bin --locked --no-default-features --test wire_ledger` | (c) below. `wire/ledger.rs` and `tests/wire_ledger.rs` compile with no warning in this build; the two lib warnings in the log are in `wire/wa_media.rs`, on the base. |

## (a) `postgres` build with a `PgDb`: the slot is the real `PgLedger`

- `wire_ledger::cr_211_pg_build_sets_ledger_from_deps`: `Deps.ledger` is
  `deps_prod::prod_ledger(&pg)` and `pg: Some(pg)`. After `wire::ledger::wire` alone the `Ledger`
  slot is `Arc::as_ptr`-equal to `Deps.ledger`. After `app::wire_all`, `build(Mode::Prod)` still
  exits 4 on the other open rows, and its text has neither `Ledger (unset)` nor `Ledger (mock)`.
  The reads, writes and outbox pools have size 0: no connection at wire time.
- Test first: with `wire/ledger.rs` absent the test file does not compile, and with an empty
  `wire` body this test fails (`Ledger slot set`) while (b) passes.

## (b) `postgres` build without a `PgDb`: the slot stays unset

- `wire_ledger::cr_211_no_pg_leaves_ledger_unset`: `pg: None` and a `MockDb`. The slot is `None`
  after `wire::ledger::wire`, and after `app::wire_all` the prod exit-4 text contains
  `Ledger (unset)`.

## (c) Build without `postgres`: the slot stays unset

- `wire_ledger::cr_211_no_postgres_feature_leaves_ledger_unset`: even with `pg: Some(..)` the slot
  is `None` after `wire::ledger::wire`, and the prod exit-4 text contains `Ledger (unset)`.

## Test stack

- `test_mode::prod_start_with_unset_slots_exits_4_naming_each` computes its list from the slots
  still unset after `wire_all`, so a set `Ledger` slot only drops `Ledger` from it; it passes with
  no edit. Its `feature::` tests (behind `test-clock`) pass too: `fill_placeholders` fills only the
  slots that are still unset.

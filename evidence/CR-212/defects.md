# CR-212 defects

Round 1 stopped on D1 and D2. The ruling (feedback-1, ADR-052, posted on #977) added six core-bin
test files to the owned paths and allowed only the D1 and D2 changes in them. Both are built in
round 2. Running the four D2 tests on a throwaway PG16 then showed D3, a second copy of the D1
conflict in `pg_boot.rs`, which that ruling does not cover. The builder stopped again.

Log: `defects.log` (commands at the top of each part). Gate: `checks.log` (green).

## D1: ruling 5 contradicts `tests/pg_slots.rs`: fixed (round 2)

- `pg_slots_set_with_no_io` asserted `p.vault_delivery.is_none()` after `app::wire_all` with a lazy
  `PgDb`. Ruling 5 sets `PgVaultDelivery` whenever `Deps.pg` is present.
- Round 2 changed that assertion to `is_some()` (message `VaultDelivery: PgVaultDelivery
  (CR-212)`) and the module doc line that said VaultDelivery stays unset. No other assertion
  changed. The `no_handle_leaves_u2_00q_slots_unset` assertion (`pg: None`) still expects it unset.
- `cargo test -p toolaah-core-bin --locked --test pg_slots` with no DB: 4 passed. `factory/checks.sh`
  passes.

## D2: bare `MockSettings` panics on the outbox worker's `get`: fixed (round 2)

- Cause (test only): `workers::outbox::spawn` calls `Settings::get("features.sheet")`, and four PG
  tests booted with a `mockall` `MockSettings` that had no `get` expectation.
- Round 2 added `common::not_found_settings()`: a `MockSettings` whose `get` returns `NOT_FOUND`
  for every key, like `PgSettingRows` and `MapSettings` for a missing key. `common::api_mocks`
  (used by `pg_boot`, `wire_trades` `at_fr_74_a` and `pending_delivery_route`) and the
  `wire_read.rs` `db_app` wiring now use it. Production code is unchanged: no panic guard, and
  ruling 6 is as built in round 1.
- On a throwaway PG16, `wire_read_events`, `at_fr_74_a` and
  `pending_delivery_route_real_pg_report` pass. `pg_boot` no longer panics on `MockSettings`, but
  it fails on D3.

## D3: ruling 5 contradicts `tests/pg_boot.rs` too (needs a ruling)

- `crates/toolaah-core-bin/tests/pg_boot.rs` `pg_boot` boots through the real `PgConnector`
  (`s.pg` is `Some`) and asserts the opposite of ruling 5 at lines 226-229:

  ```rust
  assert!(
      p.vault_delivery.is_none(),
      "VaultDelivery is listed as unset in remaining.md"
  );
  ```

- Round 1 never got that far, because the D2 panic happened during `app::start`, before the
  test's assertions ran.
- `pg_boot.rs` is in the owned paths now, but the ruling allows it only the D2 change, so the
  builder left this assertion alone.
- It needs `TOOLAAH_TEST_DB_URL`, so it prints `SKIP` in the gate, and `factory/checks.sh` is green.
  With a DB it fails (`defects.log`).
- Probe (`defects.log`, last part): with only that line changed to `is_some()` in a scratch copy
  (reverted right after, not committed), `pg_boot` passes in full on the same DB.
- What unblocks it (a human decision): allow CR-212 to change that one assertion in `pg_boot.rs`
  to `is_some()`, with a message naming CR-212 / ADR-051 ruling 5, and the
  `// 1. ... the rest stay unset (remaining.md)` comment if needed. No other `vault_delivery`
  assertion in core-bin expects it unset with a `PgDb`. `wire_admin.rs` and `wire_docs.rs` wire
  a single module on `MockDb`, so they still pass.

## Not CR-212

In round 1, a full `cargo test --workspace --no-fail-fast` run on the shared test PG16 also failed
in other tests: `QUORUM_LOST` (no `vps` standby) and "tuple concurrently updated" from parallel
`full_db` applies. Those failures came from that environment, not from this change. Round 2 used a
throwaway PG16 and ran only the targeted tests listed in `README.md`.

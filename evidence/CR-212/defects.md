# CR-212 defects: two rulings break existing core-bin tests outside the owned paths

The spec says: "If a ruling still cannot be built as written, the builder writes
`evidence/CR-212/defects.md` and stops." It also puts editing "any existing core-bin test file
(`tests/common/mod.rs` included)" out of scope. Built exactly as ruled, two rulings make existing
core-bin tests fail, and the files those tests are in are not in the issue's `owned_paths`. The
builder stopped here and chose no other design. Everything else is built and proven (`README.md`):
prod boots, `/v1/readyz` is 200, and the startup log has no `(unset)` (`boot-proof.log`).

Log: `defects.log` (commands at the top of each half). Gate: `checks.log`.

## D1: ruling 5 contradicts `tests/pg_slots.rs` (blocks the gate)

- Ruling 5 / requirement 6: `VaultDelivery` is the real `PgVaultDelivery` "always when `d.pg` is
  `Some` in a `postgres` build".
- `crates/toolaah-core-bin/tests/pg_slots.rs` `pg_slots_set_with_no_io` (U2.00q) wires
  `app::wire_all` with a lazy `PgDb` and asserts the opposite, at lines 64-68:

  ```rust
  // Listed as undelivered in evidence/U2.00q/remaining.md.
  assert!(
      p.vault_delivery.is_none(),
      "VaultDelivery: no MailTransport"
  );
  ```

  The module doc (line 7) also says "`VaultDelivery` stays unset (evidence/U2.00q/remaining.md)".
- This test needs no database, so it runs in the gate's `cargo test --workspace` step, and
  `factory/checks.sh` exits 101 there (`checks.log`). Both halves cannot hold at once.
- What unblocks it (a human decision): add `crates/toolaah-core-bin/tests/pg_slots.rs` to the
  owned paths and let CR-212 change that assertion to `is_some()` (with the doc line), since
  CR-212 delivers the `VaultDelivery` that U2.00q left open.

## D2: ruling 6 (`s.ports.settings` in the outbox worker) panics four PG tests

- Ruling 6 / requirement 10: "When the registered worker (`spawn`) starts with a `PgDb`, it reads
  `s.ports.settings` once to decide whether Sheet is disabled".
- Four existing tests boot the app through the real `PgConnector` (so `s.pg` is `Some`) with the
  Settings slot set to a bare `mockall` `MockSettings` that has no expectations
  (`tests/common/mod.rs` `api_mocks` / `startup`, or the test's own wiring). The first `get` on it
  panics in `workers::outbox::spawn` during `app::start`:
  `MockSettings::get("features.sheet"): No matching expectation found`.
  - `tests/pg_boot.rs` `pg_boot`
  - `tests/wire_read.rs` `wire_read_events`
  - `tests/wire_trades.rs` `at_fr_74_a`
  - `tests/pending_delivery_route.rs` `pg::pending_delivery_route_real_pg_report`
- They need `TOOLAAH_TEST_DB_URL`, so they print `SKIP db` in the gate (its workspace step runs
  before the PG preflight sets that variable). With a test database they fail (`defects.log`).
  On `origin/main` (`c68ede74`) `pg_boot` passes against the same database; nothing else in
  `spawn_all` calls `Settings::get` on the slot.
- What unblocks it (a human decision), one of:
  - allow an edit to `tests/common/mod.rs` (and the tests that set their own `MockSettings`) so
    the mock answers `get` with `NOT_FOUND`; or
  - amend ruling 6 so the worker gets the Sheet decision some other way than calling `get` on the
    Settings slot at spawn. That is a different design, so the builder did not pick one.

## Not CR-212

A full `cargo test --workspace --no-fail-fast` run with `TOOLAAH_TEST_DB_URL` set to the shared
test PG16 also failed in other tests, from that environment and not from this change: `QUORUM_LOST`
("standby vps not streaming"; that database has no `vps` standby) in `app_deps`, `ledger_pg`,
`notes_pg`, `toolaah-db` `db` and `toolaah-trade` `pg`, and "tuple concurrently updated" from
parallel `full_db` applies. `wire_wa_media` `cr177_wired_flow_has_the_file_path` fails the same
way on `origin/main`. That run also rewrote the tracked `evidence/CR-197/pg_locks.txt`; it was
restored and is not part of this branch.

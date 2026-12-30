# CR-212 defects

Round 1 stopped on D1 and D2. The ruling (feedback-1, ADR-052, posted on #977) added six core-bin
test files to the owned paths and allowed only the D1 and D2 changes in them. Both are built in
round 2. Running the four D2 tests on a throwaway PG16 then showed D3, a second copy of the D1
conflict in `pg_boot.rs`, and the builder stopped again. The ADR-052 addendum (feedback-2,
approved 2026-12-30) ruled on D3, and round 3 built it. All three are resolved.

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

## D3: ruling 5 contradicts `tests/pg_boot.rs` too: fixed (round 3)

- `crates/toolaah-core-bin/tests/pg_boot.rs` `pg_boot` boots through the real `PgConnector`
  (`s.pg` is `Some`) and asserted `p.vault_delivery.is_none()` ("VaultDelivery is listed as unset
  in remaining.md") at lines 226-229, the opposite of ruling 5. Round 1 never got that far because
  of the D2 panic; round 2 found it and stopped.
- Ruling D3 (ADR-052 addendum, feedback-2): change only that assertion. Round 3 changed it to
  `p.vault_delivery.is_some()` with the message `VaultDelivery: PgVaultDelivery (CR-212, ADR-051
  ruling 5)`, and the line 213 comment to `// 1. Slots wired from the PgDb handle; VaultDelivery is
  wired by CR-212.` No other assertion changed. `pg_boot_without_handle_leaves_slots_unset` and
  every other `vault_delivery.is_none()` assertion without a `PgDb` (`pg_slots.rs`
  `no_handle_leaves_u2_00q_slots_unset`, `wire_admin.rs`, `wire_docs.rs`) are unchanged.
- Results (`defects.log`, round 3, at `6e8a036f`, throwaway `postgres:16` container `cr212-r3-pg`
  on 127.0.0.1:9871, removed after the run):
  - `pg_boot` 2 passed, `wire_read_events`, `at_fr_74_a` and
    `pending_delivery_route_real_pg_report` 1 passed each, `pg_slots` 4 passed; exit 0, 0 skip
    lines.
  - `pg_slots` with no DB: 4 passed.
- Production code is unchanged in round 3. `StateBuilder::build` and the exit-4 check are as on the
  base, and the boot proof (`boot-proof.log`, round 3) still shows `boot_ok` running with
  `/v1/readyz` 200 and exit 4 for `boot_no_sheet` and `boot_no_eod`.

## Not CR-212

In round 1, a full `cargo test --workspace --no-fail-fast` run on the shared test PG16 also failed
in other tests: `QUORUM_LOST` (no `vps` standby) and "tuple concurrently updated" from parallel
`full_db` applies. Those failures came from that environment, not from this change. Rounds 2 and 3 used a
throwaway PG16 and ran only the targeted tests listed in `README.md`.

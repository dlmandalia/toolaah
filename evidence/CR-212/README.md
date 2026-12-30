# CR-212 evidence: prod boot with Sheet, Recon and VaultDelivery wired (ADR-051)

**Status: ready.** Round 2 fixed D1 (`pg_slots.rs`) and D2 (Settings doubles answer `get` with
`NOT_FOUND`) as ruled in feedback-1 / ADR-052. Round 3 fixed D3 (`pg_boot.rs` expects VaultDelivery
set with a `PgDb`) as ruled in the ADR-052 addendum (feedback-2). `factory/checks.sh` is green, the
four PG tests and `pg_slots` pass on a throwaway PG16, and prod boots. See `defects.md`.

Runs on the WSL2 host (Ubuntu 24.04 on Windows; WSL2 counts as the Windows host), cargo 1.100.0.
Round 2 and round 3 PG tests use `TOOLAAH_TEST_DB_URL` on a throwaway `postgres:16` container on
`127.0.0.1:9871` (`cr212-r2-pg`, then `cr212-r3-pg`), each removed after its run. It is not `toolaah-test`, 55432, `toolaah-rsc-pg`,
`rakazo*` or `bullion*`. The boot proof uses its own throwaway PG16 compose project.

| Log | Command | What it proves |
|---|---|---|
| `tests.log` | `cargo test -p toolaah-core-bin --locked --test wire_recon_sheet_vault -- --nocapture --test-threads=1`; `cargo test -p toolaah-core-bin --locked --lib features_disabled` | Criteria 2, 3 and 4 (below): 12 passed, 0 `SKIP` lines, so every PG case ran. The reader and matcher unit tests in `features_disabled.rs` pass (2). |
| `crates.log` | `cargo test -p toolaah-outbox --locked`; `cargo test -p toolaah-outbox --locked --features pg-tests`; `cargo test -p toolaah-vault --locked` | Criterion 5: `queue::tests::fail_permanent_is_dead_after_one_call_and_counted` and `delivery::tests::email_not_enabled_passes_through_and_other_errors_stay_internal` pass, and so does every other test in both crates. |
| `unchanged-tests.log` | `cargo test -p toolaah-core-bin --locked --test workers --test test_mode --test wire_invoice --test wire_ledger` | Criterion 6: those four test files pass with no edits (57 tests, with PG). |
| `boot-proof.log` | `bash evidence/CR-212/boot-proof.sh` (the script is in this folder) | Criterion 7, below: `RESULT boot_ok: PASS`, `RESULT boot_no_sheet: PASS`, `RESULT boot_no_eod: PASS`, and the teardown leaves 0 containers. |
| `checks.log` | `bash /mnt/c/toolaah/factory/checks.sh` (filtered to the result lines) | The gate passes at the round 3 head (`toolaah checks passed`, exit 0), including `pg_slots_set_with_no_io ... ok`. |
| `defects.log` | Round 3: `cargo test -p toolaah-core-bin --locked --test pg_slots` (no DB); `pg_boot`, `wire_read_events`, `at_fr_74_a`, `pending_delivery_route_real_pg_report` and `pg_slots` with a DB | D1, D2 and D3 fixed: `pg_slots` 4 passed with no DB; with the DB `pg_boot` 2 passed and the other three 1 passed each, `pg_slots` 4 passed, exit 0, 0 skip lines. |

## Criterion 2: units and the wired vault delivery (`tests.log`)

- 2.1 `cr212_disabled_sheet_methods_are_not_enabled`: `mirror`, `import`, `shadow_diff` and
  `rollback` are each 1001 with detail `not enabled: Sheet (M27) is disabled` and exactly one field
  `features.sheet` / `not_enabled`.
- 2.2 `cr212_nightly_skips_only_the_sheet_step_when_disabled`: a fake `NightlyStore` with lot
  `L-GAP` (seq 1..3 for 2 bars) and one excess mismatch, on `DisabledSheet` and on a mock whose
  `shadow_diff` is that error: `Ok` with exactly the `bars_lots` and `excess` flags and no
  `sheet_mirror` flag. Each run writes `nightly recon: sheet mirror check skipped (Sheet disabled)`
  once.
- 2.3 `cr212_nightly_returns_other_shadow_diff_errors`: `BUSY` (3004), `INTERNAL` and the
  `features.recon_eod` not-enabled error come back unchanged; `Ok(4)` still adds
  `sheet_mirror: 4 rows differ`.
- 2.4 `cr212_eod_is_not_enabled`: 1001, `not enabled: EOD recon upload is disabled`,
  `features.recon_eod` / `not_enabled`.
- 2.5 `cr212_disabled_mail_is_not_enabled`, plus `pg::cr212_wired_vault_delivery_per_method`
  (first half): through the `VaultDelivery` slot that `wire` set from production-loaded `Deps`, an
  active email vault answers the same 1001 error (code, detail and field unchanged, not `INTERNAL`)
  and the `outbox` row count does not change.
- 2.6 `pg::cr212_wired_vault_delivery_per_method` (second half): a whatsapp vault and a manual vault
  each add exactly one row, a `wa_file` with that `method`.

## Criterion 3: config through the real `setting` table (`tests.log`)

`pg::cr212_config_slots_follow_the_setting_table` seeds `setting` rows, loads Settings through
`deps_prod::prod_deps_with` (`SettingsStore` over `PgSettingRows`), builds `Deps` with that `PgDb`
and runs `wire::recon_sheet_vault::wire` alone:

- 3.1 both `"disabled"`: Sheet, Recon and VaultDelivery set. After `app::wire_all` the prod error,
  if any, names none of the three and no `(mock)`.
- 3.2 `features.sheet` missing: Sheet and Recon unset, VaultDelivery set.
- 3.3 `features.recon_eod` missing: Recon unset, Sheet set.
- 3.4 `"enabled"` at the latest ver, `{"v": "disabled"}` and `"DISABLED"` for Sheet; `"enabled"` and
  `true` for EOD: the matching slot is unset.
- 3.5 `pg: None` with both disabled: Sheet set, Recon and VaultDelivery unset.

## Criterion 4: outbox on PG16 (`tests.log`)

- 4.1 `pg::cr212_invoice_supersede_mirror_row_follows_the_setting`: A (`sheet_posted: true`)
  superseded by B through `PgInvoiceApi`: 0 `invoice_sheet_mirror` rows with
  `features.sheet = "disabled"`, 1 on a fresh schema with no such setting.
- 4.2 `pg::cr212_disabled_sheet_mirror_row_is_dead_and_the_batch_goes_on`: one claimed batch,
  `[sheet_mirror, reminder]`, Sheet slot `DisabledSheet`. After one `deliver_batch` the mirror row is
  `DEAD` with attempts 1, and the reminder is `DONE` with its one `wa_reply` row.
- 4.3 `pg::cr212_busy_sheet_mirror_row_still_retries`: a `BUSY` Sheet leaves the row `NEW`,
  attempts 1, with a later `due_at`.
- 4.4 `pg::cr212_outbox_worker_startup_retires_open_invoice_sheet_mirror_rows`: the registered
  `outbox::spawn` with Settings `features.sheet = "disabled"`. By the time its first claim has
  failed the `render` marker row once, the `NEW` and `CLAIMED` `invoice_sheet_mirror` rows are
  `RETIRED` with `claim_until IS NULL`, and a `DONE` one, a `wa_reply` and a `CLAIMED` `wa_file`
  keep their state. With no setting, nothing is retired.
- 4.5 `pg::cr212_outbox_worker_retries_the_retire_after_a_lock_timeout`: another connection holds
  `FOR UPDATE` on the `NEW` row. The worker's retire waits on it in `pg_stat_activity` and then
  stops waiting; the log shows `canceling statement due to lock timeout ... retrying next pass`,
  no row is retired, and the worker is still running. After `ROLLBACK`, nothing changes until an
  idle recheck (`RECHECK` on the test clock, with no claimable rows). That pass retires both open
  rows. Shutdown then joins the worker within 2 s.
- Test first: each test was written before its code and failed to compile without it. With the old
  producer SQL, no `fail_permanent` branch and no retire step, 4.1, 4.2, 4.4 and 4.5 fail.

## Criterion 7: production boot proof (`boot-proof.log`)

- Compose project `cr212-boot-<epoch>` with `postgres:16` on `127.0.0.1:9551`. It is not
  `toolaah-test`, 55432, `toolaah-rsc-pg`, `rakazo*` or `bullion*`, and it is torn down on exit
  (0 containers left).
- Three databases, each with all 50 `contracts/sql` migrations in name order. Synthetic settings:
  `default_issuer=1`, `fr60_bullion_jid`, `fr60_delivery_jid`, and, in `boot_ok`,
  `features.sheet` and `features.recon_eod` set to `"disabled"`.
- `cargo build -p toolaah-core-bin --locked` (default features, no `test-clock`). `site.toml` has
  `site = "pc"`, `db.sync_mode = "single_node"` and `[ai_adapter] url`; the secrets are files.
- `boot_ok`: the first `/v1/readyz` 200 is taken as "startup complete" (the binary prints no
  startup-complete line). The process is still running 5 s later, `curl ... /v1/readyz` prints
  `200`, the startup log has 0 `(unset)` and 0 `prod needs a real impl` lines, and SIGTERM exits 0.
  The log shows `outbox: Sheet disabled; retired 0 open invoice_sheet_mirror rows`.
- `boot_no_sheet` exits 4 with `prod needs a real impl for every port: Recon (unset), Sheet (unset)`.
- `boot_no_eod` exits 4 with `prod needs a real impl for every port: Recon (unset)`, which does not
  name `Sheet (unset)`.
- Rerun in round 3 at `6ca1257d` (`tree clean: yes`): all three RESULT lines PASS.
- `tests.log`, `crates.log` and `unchanged-tests.log` are from round 2 (`bbe55b24`). Round 3 changed
  only `tests/pg_boot.rs` and this folder, no code those logs cover.

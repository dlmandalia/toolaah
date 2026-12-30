# CR-206 evidence: PC-only migration runner and settings seed

Runs on the WSL2 host (Ubuntu 24.04 on Windows, kernel `6.6.87.2-microsoft-standard-WSL2`, Docker
29.1.3; WSL2 counts as the Windows host, per the CR-205 precedent). The host has no `psql`, so both
scripts run inside a throwaway `postgres:16` runner container on the test project's network. All
secrets and seed values are synthetic and generated per run in a temp dir; none is shown.

| Log | Command | What it proves |
|---|---|---|
| `test.log` | `bash ops/pc-deploy/test.sh` | Exit 0 and a `PASS` line for every case below, with no `FAIL` line. The stack is Compose project `toolaah-pcdeploy-test` with no host port; `PASS teardown_clean` shows no container or volume with that project label is left. |

## Cases in `test.log`

- `unknown_db_refused`: a `toolaah` DB with a table and no `schema_migrations` gives exit 4; no
  `schema_migrations` and no role is created. `seed-settings.sh` on it gives exit 6 ("run
  migrate.sh first").
- `fresh_apply`: every `contracts/sql/NNNN_*.sql` file is applied and recorded (row count = file
  count), `0214_delivery_net.sql` before `0214_note_settlement_nullable.sql`, the database is owned
  by `postgres`, `toolaah_app` / `toolaah_mon` (LOGIN) and `replicator` (LOGIN REPLICATION) are
  created, and `toolaah_app` logs in with its secret (first line, CRLF stripped).
- `rerun_noop`: `0 applied`, exit 0, every role `kept`, `applied_at` unchanged.
- `upgrade_new_file`: a copy of `contracts/sql` plus `9990_test_new.sql` applies only that file and
  records its sha256.
- `checksum_mismatch_refused`: a changed recorded file gives exit 3 naming it, and `9991_*.sql` is
  not applied; a recorded file missing from the dir also gives exit 3 naming it.
- `failing_migration_no_row`: `9992_*.sql` with a failing statement gives exit 5 naming it, no row,
  no partial table, and the later `9993_*.sql` is not attempted.
- `seed_missing_key_refused`: exit 6 naming `fr60_bullion_jid`; no row written.
- `seed_bad_input_refused`: invalid JSON, an extra key, `default_issuer` `"0"` and an empty string
  each give exit 6 naming the key; no row written.
- `seed_ok_and_rerun_noop`: six `ver` 1 rows with `set_by = 'pc-deploy-seed'` and the seed values;
  a re-run writes none; `outbound_gate` is still one `ver` 1 row, `CLOSED`.
- `seed_conflict_refused`: a different `do.number.default_format` gives exit 6 naming the key with
  "change it through the core API", without printing the value; no row written.
- `no_secret_in_output`: no secret value (including the parts of the superuser password around its
  `:` and `\`) appears in any captured stdout/stderr, in the DB container log or in
  `evidence/CR-206/`.
- `pgpass_removed`: the runner's `/tmp` is empty after successful runs (`fresh`, `rerun`, `seed_ok`)
  and failing runs (`failing`, `mismatch`, `seed_conflict`).

The containers already running on the host (`rakazo-*`, `toolaah-rsc-pg`, `bullion-wa-pg` and the
rest) were the same before and after the run (`docker ps` names diffed).

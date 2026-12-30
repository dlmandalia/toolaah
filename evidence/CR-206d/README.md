# CR-206d evidence: PC-only lifecycle scripts (start, stop, status, upgrade, rollback)

Runs on the WSL2 host (Ubuntu 24.04.4 on Windows, kernel `6.6.87.2-microsoft-standard-WSL2`, bash
5.2.21, Docker 29.1.3, Compose 2.40.3). WSL2 counts as the Windows host, per the CR-205/CR-206
precedent. The host has no `psql`, so `migrate.sh`, `backup.sh` and `restore.sh` run in a
throwaway runner container made from the running `toolaah-postgres` image, as the lifecycle scripts
do in production. The stack is Compose project `toolaah-pclife-test` with no host port, with
digest-pinned stand-ins: `postgres:16` as `toolaah-postgres`, busybox `httpd` as `toolaah-core`
(pin A `busybox:1`, pin B `busybox:1.36`), and the `postgres:16` image as a never-ready core. All
secrets are synthetic and generated per run in a temp dir; none is shown.

| Log | Command | What it proves |
|---|---|---|
| `test.log` | `bash ops/pc-deploy/test-lifecycle.sh` (WSL2 Ubuntu 24.04 shell) | Linux: exit 0, a `PASS` line for every case below, no `FAIL`, ends `test: all cases passed`. |
| `test-wsl2.log` | `wsl.exe --cd <worktree> bash ops/pc-deploy/test-lifecycle.sh` (launched from the Windows side) | The same on the Windows host. |

`docker ps -a --format '{{.Names}}'`, `docker network ls --format '{{.Name}}'` and
`docker volume ls --format '{{.Name}}'` were identical before and after each run (45 containers,
10 networks, 210 volumes; the `toolaah-test`, `toolaah-rsc-pg`, `rakazo*` and `bullion*` entries
included).

## Cases in both logs

- `bad_option`: each of the five scripts with `--bogus` exits 2 with a `usage:` line.
- `zero_pin_refused`: a pin with an all-zero core digest and a tag-only pin (`busybox:1.36`) each
  make `start.sh` exit 2 with one `start: pin ...` line naming the image; no container with the
  project label exists and no `current.pin` is written.
- `missing_dependency_refused`: from a temp copy of the repo files without
  `ops/pc-backup/backup.sh`, `upgrade.sh` exits 2 naming it; the state folder is unchanged.
- `start_ready`: `start.sh --pin A` exits 0; `current.pin` is a byte copy of pin A and the state
  dir is mode 700; `status.sh` exits 0 with `toolaah-postgres running <pg digest>`,
  `toolaah-core running <pin A digest>` and `readyz: 200`.
- `start_twice_noop`: a second `start.sh` exits 0 with the same container IDs and start times.
- `pin_conflict_refused`: `start.sh --pin B` exits 4 with `use upgrade.sh to change the pin`; the
  state folder and containers are unchanged.
- `not_ready_times_out`: with a separate state dir, `start.sh --pin <never-ready> --ready-timeout
  10` exits 3 after at least 10 s with `not ready within 10 s`, and core has no volume mount;
  `status.sh` exits non-zero with a `readyz:` line. `start.sh` on the main state dir brings core
  back on pin A.
- `stop_keeps_data`: after `migrate.sh` (runner) and a marker row M1, `stop.sh` exits 0 twice,
  `status.sh` exits non-zero, the project volume still exists, and after `start.sh` M1 is there.
- `backup_failure_aborts`: `upgrade.sh --pin B` with a mode-555 `--backup-dir` exits 5 with
  `upgrade: step backup failed; nothing changed`; the state folder is byte-for-byte unchanged,
  nothing is written to the backup dir and core is still running pin A.
- `upgrade_ok`: `upgrade.sh --pin B --sql-dir <contracts/sql + 9990_lifecycle_test.sql>` exits 0;
  one new backup with `CHECKSUMS.sha256`, named by `pre-upgrade-backup`; `previous.pin` equals
  pin A and `current.pin` pin B; `schema_migrations` has the 9990 row; core runs pin B;
  `status.sh` exits 0. Then marker M2 is inserted.
- `rollback_needs_confirm`: `rollback.sh` without `--confirm` exits 4, prints the backup folder
  and the archive database, asks for `--confirm`; state, databases and core are unchanged.
- `rollback_ok`: `rollback.sh --confirm` exits 0; `toolaah` has M1 only, no `lifecycle_9990`
  table and no 9990 row; exactly one `toolaah_pre_rollback_<yyyymmddThhmmssZ>` exists, is
  printed and holds M1 and M2; no `toolaah_rollback` is left; `current.pin` equals pin A,
  `previous.pin` and `pre-upgrade-backup` are gone; core runs pin A; `status.sh` exits 0.
- `rollback_without_record_refused`: a second `rollback.sh --confirm` exits 4 with
  `no recorded pre-upgrade backup`; state and databases unchanged.
- `reupgrade_after_rollback`: `upgrade.sh --pin B` with the same `--sql-dir` exits 0, applies
  `9990_lifecycle_test.sql` again, takes a second backup and core runs pin B.
- `no_volume_removal`: `grep -nE 'down +-v|--volumes|volume +(rm|prune)|system +prune|rm +-v'`
  over the five scripts finds nothing.
- `no_secret_in_output`: no synthetic secret, and neither part of the superuser password around
  its `:` and `\`, appears in any captured stdout/stderr, the state folders, the container logs
  or `evidence/CR-206d/`.
- `teardown_clean`: after `docker compose -p toolaah-pclife-test down -v`, no container, network
  or volume with the `toolaah-pclife-test` label or name is left.

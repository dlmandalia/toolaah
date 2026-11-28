# Restore drill (U1.106)

`restore-drill.sh` restores the latest pgBackRest backup to the end of WAL (`latest`), then
does one point-in-time recovery to a named restore point (`pitr`). Both go onto a throwaway
local Postgres instance, never onto a live one. After each restore it checks the `ledger_head`
seq and hash, the row counts of the referenced tables, that no acked transaction is missing
(replay LSN against the standby `flush_lsn`), and that the drill finished within 30 minutes
(NFR-10, NFR-8, NFR-18; 03-hld-test §5, ADR-008).

The real drill against the B2 repo is U3.21. This folder is tested against fakes only:

```
bash deploy/restore-drill/test.sh
```

From Windows pwsh:

```
Set-Location C:\toolaah-wt\<id>
wsl -d Ubuntu -- bash -lc "cd /mnt/c/toolaah-wt/<id>; bash deploy/restore-drill/test.sh"
```

## Usage

```
restore-drill.sh --config <drill.conf> --drill latest|pitr|both
                 [--ref-latest <file>] [--ref-pitr <file>] [--summary <file>] [--keep]
```

- `--ref-latest` is required for `latest` and `both`; `--ref-pitr` for `pitr` and `both`.
- `--summary` defaults to `./restore-drill-summary.txt`.
- `both` runs `latest`, then `pitr`, wiping and reusing the target in between. If `latest`
  fails, `pitr` does not run.
- `--keep` leaves the last throwaway instance stopped with its data in place. Without it the
  target is stopped and removed at the end, and also after a failure once the restore started.

No environment variable is read for config or secrets. Every `pgbackrest`, `pg_ctl`, `psql`,
`pg_isready` (and `date`) call runs with an empty environment plus `PATH`, `HOME` and `LC_ALL=C`.

## Config file (`--config`)

One `key=value` per line; `#` comment lines and blank lines are allowed. The file is parsed,
never sourced. Unknown, duplicate or missing keys exit `CONFIG`. All keys are required. See
`drill.conf.example`.

| key | value |
|---|---|
| `stanza` | pgBackRest stanza, e.g. `toolaah` |
| `pgbackrest_bin` | absolute path to `pgbackrest` |
| `pgbackrest_config` | absolute path to the pgBackRest config file (from U1.105) |
| `secret_dir` | absolute path passed as `--config-include-path`; holds the B2 key id, B2 application key and cipher pass as `*.conf` files |
| `pg_bin_dir` | absolute directory with `pg_ctl`, `psql`, `pg_isready` |
| `target_dir` | absolute path of the throwaway data directory |
| `target_port` | integer 1024-65535 |
| `db_name`, `db_user` | database and role the checks connect as |
| `protected_data_dirs` | comma-separated absolute paths of the primary and standby data dirs (at least one) |
| `protected_ports` | comma-separated ports of the primary and standby (at least one) |

Paths must be absolute; `..` and symlinks are resolved with `realpath -m` before any
comparison. `stanza`, `db_name` and `db_user` must match `^[A-Za-z_][A-Za-z0-9_-]{0,62}$`.

## Reference file (`--ref-latest`, `--ref-pitr`)

Same parsing rules as the config. See `reference.example`.

| key | value |
|---|---|
| `ledger_last_seq` | non-negative integer |
| `ledger_last_hash` | 64 lowercase hex characters |
| `flush_lsn` | `^[0-9A-Fa-f]{1,8}/[0-9A-Fa-f]{1,8}$` |
| `rows.<table>` | count; at least one; `<table>` matches `^[a-z_][a-z0-9_]*$` |
| `target_name` | PITR reference only (required there): the named restore point, `^[A-Za-z0-9_.:-]{1,63}$` |

## Secrets

Before any change, `secret_dir` must exist with no group or other permission bits and hold at
least one `*.conf` file; every `*.conf` must be non-empty with no group or other bits.
Otherwise the drill exits `SECRET`. It never reads, prints, logs or copies these files; it only
passes the directory to pgBackRest.

## Exit codes

Each failure prints `restore-drill: <REASON> (exit <code>) step=<step>: <detail>` and
`target touched: yes|no` to stderr.

| code | reason | when |
|---|---|---|
| 0 | `PASS` | every requested drill passed |
| 2 | `USAGE` | bad or missing arguments |
| 10 | `CONFIG` | config or reference file missing, unparsable, unknown/duplicate/missing key, invalid value |
| 11 | `SECRET` | secret dir or file missing, empty or over-permissive |
| 12 | `UNSAFE_TARGET` | target fails a safety rule |
| 13 | `TOOL_MISSING` | `pgbackrest_bin` or a `pg_bin_dir` tool is missing or not executable |
| 20 | `NO_BACKUP` | `pgbackrest info` fails or shows no backup |
| 21 | `RESTORE_FAILED` | `pgbackrest restore` exits non-zero |
| 22 | `TARGET_UNREACHABLE` | PITR: the instance stops or never leaves recovery, so the restore point was not reached |
| 23 | `START_FAILED` | latest: the restored instance does not start or stops during recovery |
| 24 | `STILL_IN_RECOVERY` | the instance is up but `pg_is_in_recovery()` is still true when the RTO budget runs out |
| 30 | `CHECK_LEDGER` | `ledger_head` seq or hash differs from the reference |
| 31 | `CHECK_ROWS` | a referenced table's count differs, or the table is missing |
| 32 | `CHECK_ACKED` | restored replay LSN is below the reference `flush_lsn` |
| 33 | `CHECK_RTO` | drill elapsed time > 1800 s |

Codes 2-20 happen before any restore: nothing is written (no target dir, no summary, no temp
files) and stderr says `target touched: no`. Codes 21-33 touch only the throwaway target
(removed again unless `--keep`) and write the summary with `result=fail`.

## Target safety

Before any change the target is refused (`UNSAFE_TARGET`) when its resolved path equals, is
inside or contains a protected data dir; its port is a protected port; it exists, is not empty
and has no `.toolaah-restore-drill` marker; it holds `postmaster.pid` without the marker; or
`pg_isready` finds a server on the port (default socket dirs and localhost) that is not a drill
instance of the marked target. Its parent directory must exist.

## What the drill changes

- `target_dir`: created with mode 700 and the marker, only after every check above and the
  `info` step passed. It is only ever deleted when the marker is present. A marked target left
  by an earlier run is stopped (if running) and wiped, so re-runs are safe.
- A private socket dir from `mktemp -d /tmp/restore-drill.XXXXXX` (mode 700) holding the
  drill-owned `pg_hba.conf` (local socket trust only) and the server log. Removed at cleanup.
- The summary file.

It calls the repository only with `info` and `restore` (with `--archive-mode=off`). The
restored instance starts with `port=<target_port>`, `listen_addresses=''`, the private
`unix_socket_directories`, `archive_mode=off`, `synchronous_standby_names=''`,
`primary_conninfo=''` and the drill `hba_file`, so it cannot push WAL to the repo, reach the
primary or standby, or wait for a sync standby. `pg_ctl` also gets `-t <seconds left in the
budget>` and `-l <socket dir>/postgres.log`.

## Steps and output

Per drill: `info`, `restore`, `start`, `recovery`, `checks`, `cleanup`. The run prints the UTC
start time per drill (`drill=<d> started_utc=...`), `step=<name> seconds=<n>` after each step and
`drill=<d> total_seconds=<n> result=<pass|fail>` at the end of each drill. RTO and
`total_seconds` run from the start of `info` to the end of `checks`; cleanup is not counted.

The summary has one block per drill, each starting with `drill=`: `drill`, `backup_label`,
`recovery_target` (`end-of-wal` or `name:<target_name>`), `started_utc`, `check_ledger`,
`check_rows`, `check_acked`, `check_rto` (`pass|fail|skipped`), `expected_last_seq`,
`actual_last_seq`, `expected_last_hash`, `actual_last_hash`, `expected_flush_lsn`,
`actual_replay_lsn`, `rows_<table>_expected`, `rows_<table>_actual` (`missing` when the table is
missing), `step_<name>_seconds`, `total_seconds`, `result`.

## Assumptions for U3.21

- Throwaway local instance only, not the `compose.test.yml --profile db` volumes.
- The PITR target is a named restore point (`--type=name`), the U2.24 marked event. If U2.24
  records a time or LSN instead, a defect unit changes it.
- Reference values come from files and are not queried from the standby.
- The backup label is parsed from the text output of `pgbackrest info` (the last
  `backup: <label>` line), because `jq` is not available. Confirm against the real pgBackRest
  version.
- Secrets reach pgBackRest only through `--config-include-path=<secret_dir>`, with `*.conf`
  files of mode 600. If U1.105 renders a temp config file instead, a defect unit aligns the two.
- RTO is measured per drill, from `info` to the end of `checks`, capped at 1800 s.
- "Live row counts" means the tables listed in the reference file.
- "0 acked txns missing" means restored `pg_last_wal_replay_lsn()` >= reference `flush_lsn`.
  For PITR, the reference `flush_lsn` is the LSN at the marked event.
- The checks connect over a private unix socket with a drill-owned `hba_file` (local trust).
- On `both`, a failed `latest` drill stops the run.
- The exit codes above are fixed so the holdout tests and U3.21 can depend on them.
- The marker file sits inside `target_dir` before `pgbackrest restore` runs (without
  `--delta`). Confirm that the real pgBackRest accepts a pg1-path holding only the marker.
- The port check probes `/var/run/postgresql`, `/tmp` and `localhost`. Confirm these cover the
  primary and standby sockets on the drill host.

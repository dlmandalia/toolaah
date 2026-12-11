# ops/backup-run: B2 backup run (M34, U2.24)

`run.sh` runs on the **VPS standby** and drives pgBackRest stanza `toolaah` to
Backblaze B2 (S3 API, `repo1-cipher-type=aes-256-cbc`), as set out in
`04-lld/02-w2-standby.md` §5: `check`, one full backup, one incremental, a
marked event for the U3.21 PITR drill, and `info`. Policy:
`decisions/ADR-008-docker-compose-deploy.md` (offsite copy, restore to a marked
event) and `decisions/ADR-014-config-secrets-no-env.md` (config from files,
secrets from `/run/secrets`, no env).

| File | What it is |
|---|---|
| `run.sh` | the run script |
| `schedule.cron` | crontab fragment: weekly full, daily incremental |
| `test.sh` | tests (stub `pgbackrest`, `psql`, `pg_isready`, `sleep`; temp dirs only) |
| `test/stubs/` | the stubs `test.sh` puts first on `PATH` |
| `test/fixtures/` | fixture config and dummy secrets |

## Operator run on the VPS

Once U2.15 has the standby up (and the stanza exists), on the VPS:

```
cd <checkout>
bash ops/backup-run/run.sh --config-dir <pgbackrest config dir> \
  --standby '<conninfo>' --primary '<conninfo>'
```

This one acceptance run writes to `evidence/U2.24/vps/` (the default), and the
operator commits that folder. Only real-run output goes there: stub or test
output is never placed in `evidence/U2.24/vps/`. The stub runs for the PR live
in `evidence/U2.24/red.log`, `linux.log` and `windows.log`, each labelled
`STUB RUN (no VPS, no B2)`.

## Options

Usage: `bash ops/backup-run/run.sh [--config-dir DIR] [--secrets-dir DIR] [--evidence-dir DIR] [--standby CONNINFO] [--primary CONNINFO] [--steps LIST]`

| Option | Default | Use |
|---|---|---|
| `--config-dir DIR` | `<repo root>/deploy/backup` | pgBackRest config: every `*.conf` file in it is included |
| `--secrets-dir DIR` | `/run/secrets` | holds the three secret files below |
| `--evidence-dir DIR` | `<repo root>/evidence/U2.24/vps` | where the run's evidence goes (created if missing) |
| `--standby CONNINFO` | `host=localhost port=5432 dbname=postgres user=toolaah_mon` | libpq conninfo of the local standby |
| `--primary CONNINFO` | `host=toolaah-primary port=5432 dbname=postgres user=postgres` | libpq conninfo of the primary (superuser, for `pg_create_restore_point`) |
| `--steps LIST` | `check,full,incr,mark,info` | comma list of steps; they always run in that order |

Conninfo strings carry no password: use `passfile=<path>` inside the conninfo
or the host's `~/.pgpass`. An unknown option or step exits 2 with the usage.

## Steps

| Step | Runs |
|---|---|
| `check` | `pgbackrest check` |
| `full` | `pgbackrest backup --type=full` |
| `incr` | `pgbackrest backup --type=incr` |
| `mark` | `select pg_create_restore_point('u2_24_<UTC yyyymmddThhmmssZ>')` on `--primary`, then polls `pg_last_wal_replay_lsn()` on `--standby` every 5 s until it reaches the returned LSN (fails after 300 s) |
| `info` | `pgbackrest info` |

Every `pgbackrest` call (including the `pgbackrest version` call for the
`run.log` header) gets `--config-include-path=<temp dir> --stanza=toolaah`.
A step that exits non-zero prints `FAIL <step> exit=<n>` to stderr, is recorded
in `run.log`, and stops the run: no later step runs and the script exits with
that code.

## Preflight

Before any `pgbackrest` call, in this order; each failure prints one
`run.sh: <cause>` line to stderr and exits 1:

1. `--config-dir` exists and holds at least one `*.conf` file.
2. Across those files, `backup-standby=y`, `archive-async=y`, `repo1-type=s3`
   and `repo1-cipher-type=aes-256-cbc` are all set (the message names any missing one).
3. Each secret file exists, is readable and is non-empty (the message names the
   path, never the content).
4. `pg_isready` succeeds on `--standby`, and `pg_is_in_recovery()` there returns `t`.

## Secrets

Three files in `--secrets-dir` (normally `/run/secrets`, ADR-014):

| File | Becomes |
|---|---|
| `b2_key_id` | `repo1-s3-key` |
| `b2_key` | `repo1-s3-key-secret` |
| `pgbackrest_cipher_pass` | `repo1-cipher-pass` |

The script reads the first line of each into an unexported shell variable,
creates a private temp dir (`mktemp -d`, mode 700) holding symlinks to the
config's `*.conf` files plus one mode-600 file with the three values under
`[global]`, and passes that dir to pgBackRest with `--config-include-path`. A
`trap` on EXIT removes the dir on success, failure and interrupt. No secret is
exported, put in an argument, or written to the terminal, a log or `evidence/`,
and no `PGBACKREST_*` variable is set. All step output (stdout and stderr)
passes through a filter that replaces each secret value with `[REDACTED]`.

## Evidence layout

In `--evidence-dir`:

| File | Content |
|---|---|
| `01-check.log`, `02-full.log`, `03-incr.log`, `05-info.log` | redacted output of each step run (the number is the step's position) |
| `04-mark.json` | `name`, `time_utc` (ISO 8601), `primary_lsn`, `standby_replay_lsn` |
| `run.log` | header (UTC date, host, `pgbackrest version` output, stanza, config dir, steps) and one line per step: `<step> start=<utc> end=<utc> exit=<n>` |

## Schedule

`schedule.cron` runs `--steps full` weekly (Sunday 01:00) and `--steps incr`
daily (03:00), host local time. Each run writes to its own dated dir under
`/var/log/toolaah/backup-run/`, never into the checkout. To install it, replace
the `/CHANGE_ME` paths, then append it to the crontab of the user that runs
pgBackRest on the VPS:

```
crontab -l | cat - ops/backup-run/schedule.cron | crontab -
```

Continuous WAL push is not cron: Postgres `archive_command` calls pgBackRest
`archive-push` with `archive-async=y`, configured from `deploy/backup/`
(U1.105). The `check` step verifies it.

## Tests

Linux (WSL):

```
bash ops/backup-run/test.sh
```

Windows pwsh:

```
wsl -d Ubuntu -- bash -lc "cd /mnt/c/toolaah-wt/<id>; bash ops/backup-run/test.sh"
```

They need no pgBackRest, Postgres or network. The stubs record argv,
environment and the included config (with file modes) in a temp dir, and the
stub `pgbackrest` echoes the secret values to prove redaction. A stub `sleep`
returns at once, so the 300 s mark wait runs in no time; the default stays
300 s. Each case uses its own temp evidence dir and never writes to
`evidence/U2.24/`. The output is `PASS <name>` or `FAIL <name>` per test, and
the script exits non-zero if any test fails.

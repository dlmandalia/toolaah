# deploy/backup: offsite backup (M34, U1.105)

pgBackRest config template and wrapper for the encrypted offsite copy of the
toolaah database: from the VPS standby to Backblaze B2. Design sources:
`decisions/ADR-008-docker-compose-deploy.md` (amendments R2e, R2f),
`03-hld-deploy.md` §2 and §3, `decisions/ADR-014-config-secrets-no-env.md`,
`04-lld/02-w2-standby.md` §5.

| File | What it is |
|---|---|
| `pgbackrest.conf.tmpl` | pgBackRest INI template for stanza `toolaah`, `@@NAME@@` placeholders only |
| `backup.sh` | the wrapper: checks, renders the config, runs `pgbackrest` |
| `site.example.conf` | example site file, `CHANGE_ME` placeholders only |
| `schedule.cron` | crontab fragment: one daily `backup --type auto` |
| `test.sh` | tests (stub `pgbackrest`, temp dirs only) |
| `test-fixtures/pgbackrest-stub` | the stub `pgbackrest` used by `test.sh` |

U2.24 (`ops/backup-run/`), U2.15 and U1.106/U3.21 (`deploy/restore-drill/`)
read this folder and never edit it. The file names, command names, site keys,
secret file names and exit codes below are a stable contract.

## What runs where

- pgBackRest runs on the **VPS standby**. The backup is taken from the standby
  (`backup-standby=y`): pgBackRest talks to the primary (`pg1`) for the
  start/stop backup calls and copies the data files from the local standby
  (`pg2`). The primary is reached over the tailnet through its pgBackRest TLS
  server (`pg1-host-type=tls`).
- WAL is archived asynchronously (`archive-async=y`): Postgres's
  `archive_command` calls `backup.sh archive-push`, which queues the segment in
  `spool_path` and returns; a background pgBackRest process pushes it to B2.
- One repository (`repo1`) on **Backblaze B2 through its S3 API**
  (`repo1-type=s3`), encrypted client-side with **AES-256**
  (`repo1-cipher-type=aes-256-cbc`), compressed with zstd.
- This is the asynchronous third copy, for PITR only. RPO=0 comes from the sync
  standby (`03-hld-deploy.md` §3). Nothing here touches the sync replication
  settings, runs `ALTER SYSTEM`/`pg_ctl`, or writes to `postgresql.conf`,
  `postgresql.auto.conf` or the data directory. The wrapper writes only to
  `run_dir`; pgBackRest itself writes to `spool_path` and the repository.

## Retention (ADR-008)

| Setting | Value | Meets |
|---|---|---|
| `repo1-retention-full-type` / `repo1-retention-full` | `count` / `4` | 4 weekly fulls kept offsite, with the incrementals that depend on them |
| `repo1-retention-archive-type` / `repo1-retention-archive` | `full` / `4` | WAL kept back to the oldest of the 4 fulls: about 3 to 4 weeks, so at least the 14 days of PITR ADR-008 asks for |
| `archive-push-queue-max` | `4GiB` | local WAL staging on the standby stays within the 4 GB budget; no local base backups are kept |

Trade-off of the queue cap: if B2 is unreachable long enough for the spool to
reach 4 GiB, pgBackRest drops the queued WAL (and reports success to Postgres)
rather than fill the disk. PITR across that gap is lost until the next full
backup; the primary is never blocked.

## Site file

`backup.sh --site <path>` reads `key=value` lines. Blank lines and `#` comments
are allowed, a trailing CR is stripped, and the file is parsed line by line
(never sourced). Every key is required and non-empty; an unknown key, a
duplicate key, or a value containing `@@`, a CR or a newline is refused (exit 13).
See `site.example.conf`.

| Key | Use |
|---|---|
| `repo_bucket` | B2 bucket (`repo1-s3-bucket`) |
| `repo_endpoint` | B2 S3 endpoint, for example `s3.<region>.backblazeb2.com` (`repo1-s3-endpoint`) |
| `repo_region` | B2 region (`repo1-s3-region`) |
| `repo_path` | path inside the bucket (`repo1-path`) |
| `pg_path` | local standby data directory (`pg2-path`) |
| `primary_host` | primary's tailnet host name (`pg1-host`) |
| `primary_pg_path` | primary's data directory (`pg1-path`) |
| `primary_tls_ca_file` | CA for the primary's TLS server (`pg1-host-ca-file`) |
| `primary_tls_cert_file` | client certificate (`pg1-host-cert-file`) |
| `primary_tls_key_file` | client key (`pg1-host-key-file`) |
| `spool_path` | local async WAL spool (`spool-path`) |
| `run_dir` | private directory for the rendered config |
| `secrets_dir` | directory holding the secret files, normally `/run/secrets` |
| `pgbackrest_bin` | absolute path to `pgbackrest` |

## Secrets

Three files under `secrets_dir` (NFR-6, ADR-014; host files `secrets/<name>`
mounted at `/run/secrets/<name>`):

| File | Fills |
|---|---|
| `b2_key_id` | `repo1-s3-key` |
| `b2_application_key` | `repo1-s3-key-secret` |
| `pgbackrest_cipher_pass` | `repo1-cipher-pass` |

Each file must exist and be readable (else exit 14), hold one non-empty line
with at most one trailing newline and no CR (else exit 15), and have **no group
or other permission bits**: mode 600 or 400 (else exit 16). There are no env
vars: the wrapper never reads `PGBACKREST_*` or any other variable for config
or secrets, and starts `pgbackrest` with an empty environment (`env -i`), so any
such value in its environment has no effect. Secret values never appear in
arguments, output or logs, and the wrapper never uses `set -x`.

## Rendered config and `run_dir`

pgBackRest takes the repository key and cipher passphrase only from a config
file (or env, which is banned). After every check passes, the wrapper creates
`run_dir` with mode 700 if it is missing, writes the filled-in template to a
mode-600 temp file there and moves it atomically to `run_dir/pgbackrest.conf`.
The file is left in place, because the async `archive-push` worker reads it
after the foreground call returns. `run_dir` should be a tmpfs such as
`/run/toolaah-backup`, so the rendered file never reaches disk and carries no
more exposure than `/run/secrets` itself.

## Commands

Usage: `backup.sh --site <path> <command> [args]`. The wrapper runs
`env -i <pgbackrest_bin> --config=<run_dir>/pgbackrest.conf --stanza=toolaah <command> [args]`
and exits with `pgbackrest`'s exit status; output passes through unchanged.

| Command | `pgbackrest` receives |
|---|---|
| `backup --type full` | `backup --type=full` |
| `backup --type incr` | `backup --type=incr` |
| `backup --type auto` | `backup --type=full` when `date +%u` prints `7` (Sunday, host local time), else `backup --type=incr` |
| `check` | `check` |
| `info` | `info` |
| `stanza-create` | `stanza-create` |
| `archive-push <wal-path>` | `archive-push <wal-path>` |
| `archive-get <wal-name> <dest-path>` | `archive-get <wal-name> <dest-path>` |

Postgres lines on the standby (written by U2.15, not here):

```
archive_mode = always
archive_command = '/path/to/deploy/backup/backup.sh --site /path/to/site.conf archive-push %p'
restore_command = '/path/to/deploy/backup/backup.sh --site /path/to/site.conf archive-get %f "%p"'
```

## Exit codes

Every refusal prints one line `backup.sh: <reason>` to stderr naming the file
or key at fault (never secret content), runs no `pgbackrest`, and writes
nothing: it happens before `run_dir` is created or touched. Checks run in this
order: usage, site file, secrets, binary, template.

| Code | Cause |
|---|---|
| 10 | Usage error: no command, unknown command, missing or extra argument, `--site` missing |
| 11 | Unknown or missing backup type |
| 12 | Site file missing or unreadable |
| 13 | Site file has an unknown key, a missing or empty required key, or a bad value |
| 14 | Secret file missing or unreadable |
| 15 | Secret file empty or malformed (multi-line or CR) |
| 16 | Secret file has group or other permission bits |
| 17 | `pgbackrest_bin` missing or not executable |
| 18 | Template `repo1-cipher-type` set to something other than `aes-256-cbc` |
| 19 | Template has no `repo1-cipher-type` line, or sets it to `none` (repository not encrypted) |
| other | `pgbackrest`'s own exit status (its error codes start at 25) |

The template is read from the wrapper's own folder (`$(dirname "$0")`).

## Schedule

`schedule.cron` holds one daily line, `backup.sh --site <path> backup --type auto`:
a full backup on Sunday and an incremental on the other days. WAL push is
continuous through `archive_command`, not cron. Installing the schedule is U2.24.

## Tests

```
bash deploy/backup/test.sh
```

From Windows pwsh: `wsl -d Ubuntu -- bash -lc "cd /mnt/c/toolaah-wt/<id>; bash deploy/backup/test.sh"`.
It needs neither `pgbackrest` nor Postgres nor network: a stub `pgbackrest`
records its argv, environment and config copy in temp directories, and fake
secrets are generated at run time. It prints `PASS <name>` or
`FAIL <name>: <reason>` for `AT-NFR-8-a`, `AT-NFR-6-a`,
`backup_implements_port_against_mock` and `backup_errors_typed_zero_writes`,
and exits non-zero if any fails. The repository-wide `git status` and secret
scan make it take a couple of minutes on `/mnt/c`.

## What downstream units provide or use

- **U2.24** (`ops/backup-run/`): creates the B2 bucket, keys and secret files
  out of band, writes the real site file, runs `stanza-create`, `check` and the
  first `backup --type full`, installs `schedule.cron`, and measures the
  duration, WAL-age and memory budgets.
- **U2.15** (and U2.14 for compose and images): sets `archive_mode = always`
  and the `archive_command`/`restore_command` lines above on the standby,
  installs pgBackRest in the standby's Postgres image, mounts `secrets_dir`
  and a tmpfs `run_dir`, and runs a pgBackRest TLS server on the primary.
- **U1.106 / U3.21** (`deploy/restore-drill/`): restore from this repository
  with the same site file and secrets, using `info` and `archive-get`.

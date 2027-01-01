# ops/pc-backup: local DB backup and restore for the PC-only install (CR-205)

The only database backup and restore for the PC-only (`db.sync_mode = "single_node"`) install. The
VPS tooling (`ops/backup-run/`, pgBackRest to B2 on the standby, and `deploy/restore-drill/`) does
not cover it. Both scripts run on the host with PostgreSQL 16 client tools and `sha256sum`, and
connect as the superuser `postgres` to `127.0.0.1:5432` unless `--host` / `--port` say otherwise,
like `ops/pc-deploy/migrate.sh` (see `docs/pc-deploy/migrate.md`). Policy:
`decisions/ADR-014-config-secrets-no-env.md` (secrets from files, no env).

The PC-only stack publishes no Postgres port, so on it both scripts run only through
`ops/pc-deploy/db-run.sh` (CR-214; `docs/pc-deploy/RUNBOOK.md`). It runs them in a throwaway
container of the running `toolaah-postgres` image on the project network, as the calling user,
adds `--secrets-dir` (default `deploy/site/pc-single/secrets`), `--host toolaah-postgres` and
`--port 5432`, and mounts the `--out-dir` and `--backup` folders.

| File | What it is |
|---|---|
| `backup.sh` | takes a `pg_dump --format=custom` dump of the running database into a new dated dir with a `CHECKSUMS.sha256` manifest |
| `restore.sh` | verifies a backup dir against its manifest, then restores it into a named database in one transaction |
| `test.sh` | isolated self-test: throwaway `postgres:16`, synthetic secrets and data |
| `test/compose.yaml` | the self-test stack, Compose project `toolaah-pcbackup-test`, no host port |

## Backup

```bash
sudo bash ops/pc-deploy/db-run.sh pc-backup/backup.sh --out-dir /var/lib/toolaah/backups
```

Usage: `bash ops/pc-backup/backup.sh --secrets-dir DIR --out-dir DIR [--host H] [--port P] [--dbname NAME]`
(`--dbname` defaults to `toolaah`). `--out-dir` must already exist.

- It runs while the stack is up: `pg_dump` reads one consistent snapshot and does not stop the
  server or block the app.
- It makes `<out-dir>/toolaah-<UTC yyyymmddThhmmssZ>/` holding `toolaah.dump` and
  `CHECKSUMS.sha256` (`sha256sum` format, one line per other file; written last). The dir is mode
  700 and its files mode 600.
- It is built as `<out-dir>/.toolaah-<stamp>.partial` and renamed to its final name only when the
  dump and the manifest are complete. On any failure the staging dir is removed, so a dir named
  `toolaah-*` is always a complete backup.
- It never overwrites: if `toolaah-<stamp>` already exists it exits 3 and changes nothing.
- On success it prints `backup: <absolute path of the backup dir>`.

## Restore

```bash
sudo bash ops/pc-deploy/db-run.sh pc-backup/restore.sh \
  --backup /var/lib/toolaah/backups/toolaah-20261230T020000Z --target-db toolaah_restore
```

Usage: `bash ops/pc-backup/restore.sh --secrets-dir DIR --backup DIR --target-db NAME [--host H] [--port P] [--clean]`

- **Verified first.** Before any PostgreSQL call, every file is checked against
  `CHECKSUMS.sha256`. A missing manifest, a listed file that is missing, a file that is not listed
  or a sha256 mismatch exits 3 naming the file; no database is created or written.
- A target database that does not exist is created (owner `postgres`).
- A target that already has a table outside the system schemas is refused with exit 4:
  `restore: target <name> is not empty; pass --clean to replace its objects`. Nothing is written.
- `--clean` runs `pg_restore --clean --if-exists`: each object in the backup is dropped and
  recreated with the backup's data. Objects that are not in the backup (for example a table a later
  migration added) are left in place.
- The restore runs as `pg_restore --exit-on-error --single-transaction`, so a failed restore
  leaves no partial data (exit 1). A target the script created stays, empty.
- The dump carries grants to `toolaah_app`, `toolaah_mon` and `replicator` but not the roles
  themselves. On a fresh cluster run `ops/pc-deploy/migrate.sh` first to create them.
- On success it prints `restore: <target-db> restored from <backup dir>`.

## Exit codes

| Exit | Script | Meaning |
|---|---|---|
| 0 | both | done |
| 1 | both | database unreachable, `pg_dump` / `pg_restore` failed, or another error |
| 2 | both | usage or input: unknown or missing flag, missing `pg_dump` / `pg_restore` / `psql` / `sha256sum`, missing secrets, out or backup dir, missing or blank secret file |
| 3 | `backup.sh` | the backup dir for this stamp already exists; nothing written |
| 3 | `restore.sh` | the backup fails the manifest check; no database created or written |
| 4 | `restore.sh` | the target database is not empty and `--clean` was not passed; nothing written |

Every failure prints one `backup: <cause>` or `restore: <cause>` line on stderr.

## Secrets

- The password comes only from `<secrets-dir>/pg_superuser_password` (mode 600): the first line,
  with any trailing CR removed. A missing or blank file exits 2 naming the file, not the value.
- It is never taken from an argument or an environment variable (`PGPASSWORD` is not used) and
  never printed.
- It reaches libpq only through a mode-600 pgpass in a fresh mode-700 `mktemp -d` dir, passed as
  `passfile=` in the conninfo. A `trap` removes that dir on exit, on failure, on Ctrl-C (exit 130)
  and on TERM (exit 143).
- Backups hold the whole database but no roles, passwords, `site.toml` or secrets. Keep them as
  private as the database itself.

## Self-test

Linux:

```bash
bash ops/pc-backup/test.sh
```

Windows, from the checkout via WSL:

```
wsl bash ops/pc-backup/test.sh
```

It needs only Docker, `sha256sum` and coreutils. It runs `postgres:16` as Compose project
`toolaah-pcbackup-test` with no host port, builds the real schema with `ops/pc-deploy/migrate.sh`,
seeds a synthetic 5-event ledger chain and party rows, and runs both scripts in a throwaway
`postgres:16` container on that project's network, as the calling user, with the repo mounted
read-only. Secrets are synthetic and generated per run in a temp dir. It prints `PASS` or `FAIL`
per case, removes its containers, network and volume at the end (also on failure and Ctrl-C), and
touches no other Compose project. The runs are in `evidence/CR-205/pc-backup-linux.log` and
`pc-backup-windows.log`.

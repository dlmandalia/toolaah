# PC-only database: migrations and settings seed (CR-206)

Two scripts set up and upgrade the production database on the PC. Both run on the host with
`psql` 16 and `sha256sum`, and connect as the superuser `postgres` to `127.0.0.1:5432` unless
`--host` / `--port` say otherwise.

## What each script does

- `ops/pc-deploy/migrate.sh` creates the `toolaah` database (owned by `postgres`) and the login
  roles `toolaah_app`, `toolaah_mon` and `replicator` if they are missing, with their passwords from
  the secret files. It then applies `contracts/sql/NNNN_*.sql` in byte order of the file name, each
  file and its `schema_migrations` row in one transaction. A re-run applies only files that are not
  recorded yet. It prints `role <name>: created|kept`, one `apply <file>` or `skip <file>` line per
  file and `migrate: done, <n> applied, <m> skipped`.
- `ops/pc-deploy/seed-settings.sh` writes the six settings production core needs before it starts:
  `default_issuer`, `fr60_delivery_jid`, `fr60_bullion_jid`, `do.number.default_format`,
  `features.sheet` and `features.recon_eod`. Each missing key gets a `ver` 1 row with
  `set_by = 'pc-deploy-seed'`. A key whose latest value already equals the seed is left alone. A key
  with a different value is refused: change it through the core API. It never touches
  `outbound_gate` or any other key.

The runner is forward-only: there are no down migrations, no `--force` and no checksum override.
A file that is already recorded must never change; ship a new `NNNN_*.sql` file instead.

## Secrets and the seed file (outside git)

- `--secrets-dir` holds `pg_superuser_password`, `pg_app_password`, `pg_mon_password` and
  `pg_repl_password`, mode 600, one value on the first line. `replicator` takes
  `pg_repl_password`. Only the first line is used, with any trailing CR/LF removed.
- Passwords are never printed or passed on the command line. The superuser password goes only into a
  mode-600 pgpass in a fresh temp dir, which is removed on exit, on failure and on Ctrl-C.
- A role that already exists keeps its password; the runner does not rotate passwords.
- The seed file is a JSON object with exactly the six keys. `ops/pc-deploy/seed.example.json` shows
  the shape with synthetic values only. The real file lives outside git, for example next to the
  site secrets as `/etc/toolaah/seed.json`, mode 600. `default_issuer` is a JSON integer (or a
  string of digits) greater than 0; the other five are non-empty JSON strings, and `features.sheet`
  and `features.recon_eod` are `"disabled"` on the PC-only install.

## Commands

Fresh install (empty cluster, Postgres up on `127.0.0.1:5432`):

```bash
bash ops/pc-deploy/migrate.sh --secrets-dir /etc/toolaah/secrets
bash ops/pc-deploy/seed-settings.sh --secrets-dir /etc/toolaah/secrets --seed-file /etc/toolaah/seed.json
```

Upgrade (after pulling a release with new `contracts/sql` files; safe to re-run, applies only new
files):

```bash
bash ops/pc-deploy/migrate.sh --secrets-dir /etc/toolaah/secrets
```

Seed step on its own (a re-run with the same file is a no-op):

```bash
bash ops/pc-deploy/seed-settings.sh --secrets-dir /etc/toolaah/secrets --seed-file /etc/toolaah/seed.json
```

## Exit codes

| Exit | Script | Meaning |
|---|---|---|
| 0 | both | done (a re-run on an up-to-date DB applies or writes nothing) |
| 1 | both | database unreachable or another unexpected error |
| 2 | both | usage or input: unknown flag, missing `psql` / `sha256sum`, missing secrets dir, sql dir or seed file, missing or blank secret file |
| 3 | `migrate.sh` | a recorded file is missing from the sql dir or its sha256 changed; nothing applied |
| 4 | `migrate.sh` | `toolaah` has tables but no `schema_migrations`: not made by this runner; nothing written |
| 5 | `migrate.sh` | a migration failed; it has no row, later files were not attempted, earlier ones stay applied |
| 6 | `seed-settings.sh` | seed refused: not valid JSON, a missing, unknown or wrongly typed key, a different existing value, or `migrate.sh` not run yet; nothing written |

## Self-test

```bash
bash ops/pc-deploy/test.sh
```

It needs only Docker. It runs `postgres:16` as Compose project `toolaah-pcdeploy-test` with no host
port, runs both scripts in a throwaway `postgres:16` container on that project's network with the
repo mounted read-only, uses synthetic secrets and seed files from a temp dir, prints `PASS` or
`FAIL` per case, and removes its containers and volume at the end. It touches no other Compose
project. The last run is in `evidence/CR-206/test.log`.

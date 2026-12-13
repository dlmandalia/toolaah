# CR-127 evidence: test-stack seed applies contract SQL as `postgres` (D-607)

- **Date:** 2026-12-13, 09:14-10:17 UTC (the image build took most of it; the two stack runs took about a minute each)
- **Host:** `prediator`, WSL2 (Linux 6.6.87.2-microsoft-standard-WSL2, x86_64), the Windows PC's WSL2 Docker daemon
- **Docker:** Engine 29.1.3, Compose 2.40.3
- **Commit:** `ac9272e4` on `factory/367-cr-127-d-607`: the `compose.test.yml` change (`ba21675a`) merged with `origin/main` `c600d285`, which includes CR-125 (#797) and CR-126 (#796)

## Change

`configs.db_seed_entrypoint` reads `/run/secrets/pg_super_password` into `PGPASSWORD`
and runs `psql ... -U postgres`. Everything else in the script is unchanged: host,
port, database, `-v ON_ERROR_STOP=1 -q`, the `NNNN_*.sql` glob then `seed.sql`,
and the `db-seed:` lines. `services.toolaah-db-seed` mounts `pg_super_password`
(0444) and no longer mounts `pg_app_password`. Its order, profile and
`depends_on` are unchanged, and so is core's `service_completed_successfully` on it.

## Result per service (both runs the same, `ps.txt`)

| service | host URL | result |
|---|---|---|
| `toolaah-postgres` | 127.0.0.1:55432 | healthy |
| `toolaah-postgres-standby` | (in-network) | healthy |
| `toolaah-db-seed` | - | **exited 0**: `0001_unit_commodity.sql` .. `0226_note_invoice_ref.sql` (45 files), then `seed.sql`, then `db-seed: done` (`seed-run1.log`, `seed-run2.log`) |
| `toolaah-core` | 127.0.0.1:18080/readyz | started after the seed step completed; exited 4: **D-605** remainder (below) |
| `toolaah-ai-adapter` | 127.0.0.1:18081/healthz | healthy |
| `toolaah-wa-bridge` | 127.0.0.1:18082/healthz | healthy (D-606 fixed by CR-126) |
| `toolaah-gowa-stub` | 127.0.0.1:18083/healthz | healthy |

`up -d --wait` exited 1 on both runs, only because of core:
`container toolaah-test-toolaah-core-1 exited (4)` (`up-run1.log`, `up-run2.log`).

### Still unhealthy: `toolaah-core` (D-605, left alone)

Core now gets past the seed dependency. With CR-125 merged it exits 4 on the
missing M02 ledger impl (`logs-run1.txt`, `logs-run2.txt`):

```
toolaah-core-1       | toolaah-core-bin: ledger (M02): no Postgres `Ledger` impl is reachable from core-bin (`toolaah-ledger` is not a core-bin dependency); settings (M04) is built over the ledger, so prod cannot start
```

This is outside CR-127. It is not worked around here.

### Seed notices (not errors)

Both seed logs carry three `NOTICE` lines and one `set_config` result, the same
on both runs. `0110_role_mon.sql` notes that `toolaah_mon` already has
`pg_monitor` (granted by `pg_primary_init`), and `0207_dest_jid_banner.sql` skips
two `add column if not exists` columns. No migration and no seed statement failed
as `postgres`, so `defects.md` is not needed.

### `toolaah_app` read check (`app-read.txt`)

The check runs inside `toolaah-postgres` over TCP (`-h 127.0.0.1`), with `PGPASSWORD`
read from `/run/pg-secrets/pg_app_password` inside the container. On both runs:

```
toolaah_app|"120363000000000101@g.us"
```

So `toolaah_app` reads `setting` rows that `postgres` created and seeded, using
the grants in the contract SQL. `toolaah_app` gets no new privilege.

## Steps run (`run.sh`, output in `run.log`)

From the worktree root, `bash evidence/CR-127/run.sh`:

1. `bash tests/stack-secrets.sh`: kept the four existing files.
2. `bash deploy/images/test/build.sh` (`build.log`): exit 0. Core was rebuilt for the merged CR-125 code.
3. For run 1 and then run 2, each on a fresh volume:
   `docker compose -f compose.test.yml --profile full down -v`, then `up -d --wait`
   (`up-runN.log`), then the seed log and `State.ExitCode` (`seed-runN.log`),
   `ps -a` and `docker inspect` exit codes (`ps.txt`), all service logs
   (`logs-runN.txt`), the `toolaah_app` read (`app-read.txt`), and `down -v`
   (`down.log`, every `down` exit 0).
4. `after-down.txt`.

An earlier pass of the same script on the pre-merge base `696c154e` gave the same
seed result: exit 0, 45 migrations plus the seed, and the same `toolaah_app` read.
Its files were overwritten by this run.

## Shared daemon (`after-down.txt`)

After the last `down -v`, `docker compose -p toolaah-test ps -a` is empty and no
`toolaah-test` volume is left. `docker ps` lists the same eight containers of the
other projects as before the run (`bullion-wa-pg`, the six `rakazo-*`, and
`toolaah-rsc-pg`). No `docker stop`, `rm`, `rmi` or prune was run.

## No secret values

`tests/.secrets/` is git-ignored (`.gitignore:29`). For each of the four files,
`grep -rF "$(tr -d '\n\r' < <file>)" evidence/CR-127/ compose.test.yml` found
nothing. This ran after every file here was written. `run.sh` also runs the check
at its end (`run.log`).

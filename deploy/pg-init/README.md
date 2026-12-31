# toolaah-pg-init

Entrypoint for the `toolaah-postgres` image (U1.101, M33). It prepares the Postgres data dir and then
`exec`s `postgres`. It reads only its flags, `site.toml` and secret files. It never reads environment
variables (ADR-014, NFR-23; `03-hld-deploy.md` §2, `04-lld/02-w2-standby.md` §1-2).

## Usage

```
toolaah-pg-init [--config <path>] [--data-dir <path>] [--secrets-dir <path>] [--pg-bin-dir <path>]
                [--id-tool <path>] [--chown-tool <path>] [--drop-tool <path>] [-- <postgres args>...]
```

| Flag | Default |
|---|---|
| `--config` | `/etc/toolaah/site.toml` |
| `--data-dir` | `/var/lib/postgresql/data` |
| `--secrets-dir` | `/run/secrets` |
| `--pg-bin-dir` | `/usr/lib/postgresql/16/bin` |
| `--id-tool` | `/usr/bin/id` (root detection and the `postgres` uid/gid; a test hook) |
| `--chown-tool` | `/usr/bin/chown` (root path only; a test hook) |
| `--drop-tool` | `/usr/local/bin/gosu` (root path only; a test hook) |
| `--` | everything after it is passed to `postgres` unchanged |

Any other flag or argument refuses to start (exit 10).

`POSTGRES_*`, `PG*` (`PGPASSWORD`, `PGPASSFILE`, `PGDATA`, `PGHOST`, ...), `HOME` and `PATH` are ignored.
`initdb`, `pg_basebackup` and `postgres` are called by absolute path under `--pg-bin-dir`, each under
`env -i` with only `PATH=/usr/bin:/bin` and `LC_ALL=C.UTF-8`.

## Started as root (CR-214)

The `toolaah-postgres` image has no `USER`, so the container starts as root, and `initdb` refuses
to run as root. When `<id-tool> -u` prints `0`, after every refusal check below (10 to 18, which
still write nothing) and before `initdb`, `pg_basebackup` or `postgres`, the script:

1. looks up the `postgres` uid and gid (`<id-tool> -u postgres`, `-g postgres`);
2. proves the drop works: `env -i PATH=... LC_ALL=... <drop-tool> postgres /usr/bin/true`;
3. creates a missing data dir (mode 700) and runs `<chown-tool> -h <uid>:<gid>` on every entry of
   the data dir not already owned by `postgres` (`find ! ( -uid -gid )`), so an existing volume
   keeps working and an already-owned one is not touched;
4. primary with an empty data dir: writes the first line of the secret to a `pwfile` in a fresh
   mode-700 `/tmp/toolaah-pg-init.XXXXXX` dir (file mode 600), gives the dir to `postgres`, and
   passes that path to `initdb --pwfile`; the dir is removed right after `initdb`, also when it
   fails. Standby: the pgpass dir is given to `postgres` the same way;
5. runs `initdb`, `pg_basebackup` and the final `exec postgres` as
   `env -i <child env> <drop-tool> postgres env -i <child env> <pg-bin-dir>/<tool> ...`, so
   `postgres` is PID 1 as the `postgres` user and its env is still only the child env.

Started as any other user it does exactly what it did before: no drop tool, no chown, and
`initdb --pwfile` reads `<secrets-dir>/pg_superuser_password` directly. The `--` arguments, the
flags, the decision table and exit codes 10 to 19 are the same on both paths. The PC-only Compose
file passes `-- -c config_file=/etc/toolaah/pg/postgresql.conf -c max_wal_senders=0`.

## Config read from site.toml

| Key | Used for |
|---|---|
| `role` | `primary` or `standby`. `wa`, other values or a missing key refuse. |
| `site` | standby only: `application_name=<site>` and slot `slot_<site>`. Must match `[a-z0-9_]+`. |
| `db.url` | standby only: upstream `host` and `port` from `postgresql://[user@]host[:port][/db]` (port defaults to 5432; the user part is ignored). |
| `db.sync_mode` | required on both roles, see below. |

Only these keys are read; full schema validation is left to core.

## Secret files

| File | Role | Use |
|---|---|---|
| `<secrets-dir>/pg_superuser_password` | primary | `initdb --pwfile` for superuser `postgres` |
| `<secrets-dir>/pg_repl_password` | standby | password of role `replicator` for `pg_basebackup` |

The role's secret must exist and its first line must not be blank. It is checked on every start.
Passwords never appear in argv, stdout, stderr or the data dir. For `pg_basebackup` the password goes into a
pgpass file (mode 600) in a fresh `/tmp/toolaah-pg-init.XXXXXX` dir, removed right after the call.

## Decision table

| Role | Data dir state | Action |
|---|---|---|
| primary | missing or empty | `initdb -D <data-dir> -U postgres --pwfile=<secrets-dir>/pg_superuser_password --auth-local=scram-sha-256 --auth-host=scram-sha-256` |
| standby | missing or empty | `pg_basebackup -D <data-dir> -d "host=<host> port=<port> user=replicator application_name=<site> passfile=<tmp>" -X stream -R -C -S slot_<site>` |
| either | `PG_VERSION` exists (initialised) | nothing; the data dir is not touched |
| either | non-empty without `PG_VERSION` | refuse (exit 18); nothing is wiped. This includes a `lost+found` dir. |

Then: `exec env -i ... <pg-bin-dir>/postgres -D <data-dir> [-c synchronous_standby_names=<value>] [extra args]`.

## sync_mode rendering

| `db.sync_mode` | Primary | Standby |
|---|---|---|
| `vps` | `-c synchronous_standby_names=FIRST 1 (vps)` | no `-c` |
| `async` | `-c synchronous_standby_names=` (empty) | no `-c` |
| `single_node` | `-c synchronous_standby_names=` (empty) | no `-c` |
| `any1`, `any2` | reserved: refuse (exit 14) | refuse (exit 14) |
| missing | refuse (exit 13) | refuse (exit 13) |
| anything else | unknown: refuse (exit 15) | refuse (exit 15) |

`single_node` is the explicit PC-only opt-in with no standby (CR-205, `deploy/site/pc-single/`); `vps` never
degrades to it. No `synchronous_commit`, `fsync` or `full_page_writes` argument is passed in any mode, so they
keep the PG16 defaults (on). There is no default and no fall-back to async. The value is passed at `exec` and nothing is written to the
volume, so it also applies to an already-initialised cluster.

## Exit codes

A refusal prints one line, `toolaah-pg-init: <reason>`, on stderr. It writes nothing to the data dir or the
secrets dir and leaves no temp files (an exit 20 after the chown has started may leave entries owned by
`postgres`; nothing else).

| Code | Refusal |
|---|---|
| 10 | bad usage or unknown flag |
| 11 | config missing or unreadable |
| 12 | role missing or invalid (including `wa`) |
| 13 | `sync_mode` missing |
| 14 | `sync_mode` reserved (`any1`/`any2`) |
| 15 | `sync_mode` unknown |
| 16 | `site` or `db.url` missing or unparsable (standby) |
| 17 | secret missing or empty |
| 18 | data dir non-empty but not initialised |
| 19 | `initdb` or `pg_basebackup` failed (the tool's own output is passed on; the script adds nothing to the data dir) |
| 20 | started as root and the privilege drop cannot be prepared: user `postgres` not found, the drop tool fails, the data dir cannot be created or given to `postgres`, or the secret copy cannot be written or given to `postgres` |

On success the process becomes `postgres`, so its exit code is the server's.

## Tests

```
bash deploy/pg-init/test.sh
```

Runs from the repo root against stub `initdb`, `pg_basebackup` and `postgres` in temp dirs (no Docker, no real
Postgres) with canary env values set. It prints `PASS`/`FAIL` for `AT-NFR-22-a`, `AT-NFR-8-a`, `CR-205-single_node`,
`AT-NFR-23-a`, `pg_init_implements_port_against_mock`, `pg_init_errors_typed_zero_writes` and the CR-214 cases
`CR-214-nonroot_no_drop`, `CR-214-root_primary_drop`, `CR-214-root_standby_drop`, `CR-214-root_initialised_drop`
and `CR-214-root_drop_failures`, and exits 0 only if all pass. Every run passes `--id-tool`, `--chown-tool` and
`--drop-tool` stubs: `id` reports the uid in `<bin>/uid` (default 1000; the root cases write 0) and `postgres` as
999:999, `chown` only logs its argv, and `gosu` logs its argv and env and then runs the command.
`factory/checks.sh` does not run it; run it by hand. Evidence: `evidence/U1.101/`.

## Follow-ups in other units

- **U1.100** (`deploy/images/**`): the `toolaah-postgres` Dockerfile and pinned digests. The privilege drop is
  done here (CR-214).
- **U2.14**: `deploy/compose.yaml`, `postgresql.conf`, `pg_hba.conf`, `contracts/sql/0110_role_mon.sql`, and
  setting the `toolaah_app` / `toolaah_mon` passwords (`pg_app_password`).
- **U2.15**: the live VPS standby. `pg_basebackup -R` writes a `primary_conninfo` that points at the removed
  temp passfile, so permanent streaming credentials for the standby belong there. Re-bootstrapping a standby
  needs `slot_<site>` dropped on the primary first (`-C` creates it).

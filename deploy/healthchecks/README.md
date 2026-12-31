# deploy/healthchecks (U1.103, M33)

Container healthcheck scripts for the six services in `03-hld-deploy.md` §1 (NFR-21), and
`compose-rules.sh`, which checks a Compose file for NFR-11, NFR-15 and NFR-21.

Everything here is bash, coreutils, `find` and awk, plus each probe's own tool (`curl`,
`pg_isready`, `psql`). No python, jq, yq or nc. No env vars are read (ADR-014): every
setting is a flag whose default is the production value. All `.sh` files are LF
(`.gitattributes`) and mode 100755.

## Check scripts

Each `check-<service>.sh` is self-contained (it sources nothing), so an image can copy one file.

| script | probe | flags (default) |
|---|---|---|
| `check-toolaah-postgres.sh` | `pg_isready -h <socket-dir> -p <port>`, then `psql -h <socket-dir> -p <port> -U <user> -d postgres -XAtqc 'select pg_is_in_recovery()'`; healthy when the output is `f` for primary or `t` for standby (a trailing `\r` is ignored) | `--bin-dir` (`/usr/lib/postgresql/16/bin`), `--socket-dir` (`/var/run/postgresql`), `--port` (`5432`), `--user` (`postgres`), `--role primary\|standby` (`primary`), `--timeout-ms` (`200`) |
| `check-toolaah-core.sh` | `GET http://<host>:<port>/readyz` must be 200 | `--host` (`127.0.0.1`), `--port` (`8080`), `--bin-dir` (`/usr/bin`), `--timeout-ms` (`200`) |
| `check-toolaah-ai-adapter.sh` | `GET http://<host>:<port>/healthz` must be 200 | as core |
| `check-toolaah-qwen.sh` | `GET http://<host>:<port>/health` must be 200 | as core |
| `check-toolaah-wa-bridge.sh` | `GET http://<host>:<port>/healthz` must be 200, then `--queue-dir` must be a directory (`[ -d ]`) and writable (`[ -w ]`, access(2); no file is created) | as core, plus `--queue-dir` (`/var/lib/toolaah/waqueue`) |
| `check-toolaah-backup.sh` | newest mtime among regular files at depth 1 of `--archive-dir` (including `.partial`) must be less than `--max-age-s` old | `--archive-dir` (`/var/lib/toolaah/walarchive`), `--max-age-s` (`300`), `--timeout-ms` (`200`) |

HTTP scripts call `<bin-dir>/curl -sS -o /dev/null -w '%{http_code}' --max-time <s> <url>`.
Probe tools are always run as `<bin-dir>/<tool>`, never through PATH; only coreutils and
`find` come from PATH. Every probe call is wrapped in coreutils `timeout` with
`--timeout-ms` (default 200 ms, the M33 p99.9 in `04-lld/01-budgets-edge.md`).

### Exit codes and reasons

- Exit 0: healthy, no output.
- Exit 1: anything else (unhealthy, bad or unknown flag, missing tool, timeout), with exactly
  one line on stderr: `<script name>: <reason>`. No other exit code is used.

| reason | when |
|---|---|
| `bad arguments` | unknown flag, flag without a value, bad number, empty path, `--role` not `primary`/`standby` |
| `tool missing` | `<bin-dir>/curl`, `pg_isready` or `psql` missing or not executable, or `timeout`/`find`/`date` not on PATH |
| `connection refused` | curl exit 7 (or status `000` with a connect failure); `pg_isready` exit 2 |
| `timed out` | curl exit 28, or `timeout` exit 124 (137 after the 1 s kill grace) |
| `http status <code>` | any HTTP status other than 200 |
| `not ready` | `pg_isready` exit 1 or 3; `psql` fails |
| `wrong role` | `pg_is_in_recovery()` is not `f` (primary) or `t` (standby) |
| `archive missing` | archive dir missing or unreadable |
| `archive empty` | no regular file at depth 1 |
| `wal too old` | `now - newest mtime >= --max-age-s` |
| `queue missing` | queue dir missing |
| `queue not writable` | queue dir not writable (also a read-only mount) |

The scripts never create, change or delete a file, never read a secret file and never pass a
password; the postgres check connects over the local socket as `--user`.

## compose-rules.sh

```
bash deploy/healthchecks/compose-rules.sh <compose-file>
```

- Exit 0: every rule passes.
- Exit 1: one or more violations, each printed to stderr as `<file>:<service>: <reason>`
  (`-` as the service for file-level rules).
- Exit 2: no argument, or a missing or unreadable file (the path is named).

It writes no file and needs no Docker, yq or python.

### Supported YAML subset

Block-style Compose YAML with any consistent space indentation. Comments, blank lines,
`---`, a trailing `\r` and block scalars (`|`, `>`) are handled. Service volumes are read in
short (`src:dst[:ro]`) and long (`type:`, `source:`, `target:`, `read_only:`) syntax.

These give exit 1 with `unsupported yaml: <construct>` and never silently pass:

- `flow mapping` / `flow sequence` as the value of top-level `services:` or `volumes:`, a
  service, a top-level volume declaration (write `pgdata:`, not `pgdata: {}`), a service's
  `volumes:`, `healthcheck:` or `extends:`, or a service volume list item. Flow lists in leaf
  values such as `test: ["CMD", ...]` or `profiles: [primary]` are fine.
- `anchor` (`&x`), `alias` (`*x`) and `merge key` (`<<:`) anywhere.

### Rules

| rule | reason |
|---|---|
| a. more than one file argument | `more than one compose file (NFR-11)` |
| b. top-level `include:`, or a service `extends:` with a `file:` key | `include/extends another file (NFR-11)` |
| c. host-path volume (source starts `/`, `./`, `../`, `~`, or `type: bind`); a read-only bind whose source ends in `site.toml` or contains `deploy/site/` is allowed | `bind mount <src> (NFR-15)` |
| c. CR-214 (ADR-052): on `toolaah-postgres` only, exactly the short-syntax entries `./pg/postgresql.conf:/etc/toolaah/pg/postgresql.conf:ro` and `./pg/pg_hba.conf:/etc/toolaah/pg/pg_hba.conf:ro` are allowed; any other source, target, mode (no `:ro`, `:rw`, `:ro,z`), long syntax or service is still a bind mount | `bind mount <src> (NFR-15)` |
| c. any source under `/mnt/c` (case-insensitive), `C:\` or `C:/`, even read-only | `/mnt/c path <src> (NFR-15)` |
| d. anonymous volume (target only, or long syntax with no `source`) | `anonymous volume <target> (NFR-15)` |
| e. named volume not one of `pgdata`, `walarchive`, `models`, `ai-cli-home`, `waqueue` | `unknown volume <name> (NFR-15)` |
| f. known volume on the wrong service (`pgdata`→`toolaah-postgres`, `walarchive`→`toolaah-backup`, `models`→`toolaah-qwen`, `ai-cli-home`→`toolaah-ai-adapter`, `waqueue`→`toolaah-wa-bridge`) | `volume <name> belongs to <service> (NFR-15)` |
| f. CR-214 secret volumes `core-secrets` and `bridge-secrets`: written only by `toolaah-secrets-init`, and mounted read-only only by their consumer (`toolaah-core`, `toolaah-wa-bridge`); a writable consumer mount, or any other service | `volume <name> must be read-only on <service> (NFR-15)` / `volume <name> belongs to toolaah-secrets-init (NFR-15)` |
| g. named volume not declared under top-level `volumes:` | `volume <name> not declared (NFR-15)` |
| h. service without `healthcheck:` | `no healthcheck (NFR-21)` |
| h. `disable: true`, or `test:` of `NONE` / `["NONE"]` / a block list starting with `NONE` | `healthcheck disabled (NFR-21)` |
| i. `tmpfs` entries (and `type: tmpfs`) and Compose `secrets:` | not volumes, not flagged |

## Tests

```
bash deploy/healthchecks/test.sh
```

Run from the repo root (Windows: `wsl -d Ubuntu -- bash -lc "cd /mnt/c/toolaah-wt/<id>; bash deploy/healthchecks/test.sh"`).
It builds stub `curl`, `pg_isready` and `psql` in a `mktemp -d` dir (behaviour from
`<tool>.mode` marker files, argv logged to `argv.log`), uses temp archive/queue dirs and the
Compose fixtures in `test-fixtures/`, and prints one `PASS <name>` or `FAIL <name>: <reason>`
line for each of `AT-NFR-21-a`, `AT-NFR-15-a`, `CR-214-secret_volumes`,
`CR-214-pg_config_binds`, `AT-NFR-11-a`,
`healthchecks_implements_port_against_mock` and `healthchecks_errors_typed_zero_writes`.
It exits 0 only when all pass, and writes nothing inside the repo. `factory/checks.sh` does
not run it, so run it explicitly.

## Follow-ups

- **U2.14:** wire each script into its service's `healthcheck:` in `deploy/compose.yaml`
  (pass `--role standby` on the standby, and the real `--archive-dir` / `--queue-dir`), and run
  `compose-rules.sh deploy/compose.yaml` in CI. Run the live NFR-21/15/11 tests.
- **U1.100:** copy each `check-<service>.sh` into its image and make sure the probe tools are
  present (see `evidence/U1.103/notes.md`).
- **core-bin:** `toolaah-core` is distroless (no shell, no curl), so `check-toolaah-core.sh`
  cannot run inside it. Decide how the `/readyz` probe runs there, for example a built-in
  probe mode in the core binary.

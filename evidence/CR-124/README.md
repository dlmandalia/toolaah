# CR-124 evidence: test-stack `--profile full` run

- **Date:** 2026-12-13, 06:13-06:17 UTC
- **Host:** `prediator`, WSL2 (Linux 6.6.87.2-microsoft-standard-WSL2, x86_64), the Windows PC's WSL2 Docker daemon
- **Docker:** Engine 29.1.3, Compose 2.40.3
- **Commit:** `f94d29b2` on `factory/364-cr-124-d-600` (base `origin/main` `30913c5c`)

## Result per service

| service | host URL | result |
|---|---|---|
| `toolaah-postgres` | 127.0.0.1:55432 | healthy |
| `toolaah-postgres-standby` | (in-network) | healthy |
| `toolaah-db-seed` | - | exited 3 at `0014_grants_roles.sql`: **D-607** |
| `toolaah-core` | 127.0.0.1:18080/readyz | not started by `up` (waits on the seed step, D-607); started alone it exits 4: **D-605** |
| `toolaah-ai-adapter` | 127.0.0.1:18081/healthz | healthy, `{"status":"ok"} 200` |
| `toolaah-wa-bridge` | 127.0.0.1:18082/healthz | exited 1, no `/app/dist/main.js`: **D-606** |
| `toolaah-gowa-stub` | 127.0.0.1:18083/healthz | healthy, `{"status":"ok"} 200` |

The stack is not fully healthy. D-605..D-607 (`defects.md`) block it; none was
worked around.

## Steps run (from the worktree root)

1. `bash tests/stack-secrets.sh`: created the four files (`secrets-check.txt`).
2. `bash deploy/images/test/build.sh`: all four images built and tagged `:test`
   (`build.log`). The first attempt was stopped by the agent's 1-hour background
   limit while cargo downloaded crates (the network ran at about 30-70 KB/s); the
   second attempt reused the cached layers and finished with exit 0.
3. `docker compose -f compose.test.yml --profile full up -d --wait`:
   - **Attempt 1** (`up-attempt1-stale.log`, `seed-attempt1-stale.log`): project
     `toolaah-test` already held two exited Postgres containers from 9 days earlier,
     created from the main checkout (`/mnt/c/toolaah/tests/.secrets/*` mounts) with
     their old `pgdata_t` volume. Compose reused them, so `toolaah_app`'s stored
     password did not match this worktree's new secret and the seed step failed
     with `password authentication failed`. Removed with
     `docker compose -f compose.test.yml --profile full down -v`
     (`down-attempt1-stale.log`; project `toolaah-test` only).
   - **Attempt 2** (`up.log`): fresh volumes. Exit 1:
     `service "toolaah-db-seed" didn't complete successfully: exit 3`.
4. Recorded `ps.txt` (`docker compose -f compose.test.yml --profile full ps -a`),
   `health.txt` (host curl of the four URLs) and `logs.txt` (all service logs).
5. Extra checks while the stack was up, all in project `toolaah-test`:
   - `core-secret-check.txt` (requirement 9): as 65532 the bind-mounted 0600 host
     secret is `Permission denied`. After the `core_entrypoint` copy step the two
     files in `/run/secrets` are `400 65532:65532` and readable by uid 65532.
     Core never runs as root past that step (`setpriv --reuid=65532 --regid=65532
     --clear-groups`); the host files stay 0600 and nothing is baked into an image.
   - `core-run.txt`: `up -d --no-deps toolaah-core` against the DB as the seed step
     left it; core exited 4 (D-605). Getting to exit 4 also shows that
     `tests/site/stack.toml` passes `config::load` (otherwise exit 2) and that the
     secrets are readable (otherwise exit 3).
6. `pin-check.log`: `pin-check.sh` on the four test Dockerfiles exits 0, and
   `deploy/images/test/test.sh` prints four PASS lines and exits 0.
7. `docker compose -f compose.test.yml --profile full down -v` (`down.log`, exit 0).

## Shared daemon (`after-down.txt`)

After `down -v`, `docker compose -p toolaah-test ps -a` is empty and no
`toolaah-test` volume is left. `docker ps` lists the same eight containers of the
other projects as before the run (`bullion-wa-pg`, the six `rakazo-*`, and
`toolaah-rsc-pg`). No `docker stop`, `rm`, `rmi` or prune was run.

## No secret values

`tests/.secrets/` is ignored by `.gitignore:29` (`secrets-check.txt`). For each of
the four files, `grep -rF "$(cat <file>)" evidence/CR-124 deploy/images/test
compose.test.yml tests/site` found nothing (exit 1 for all four), run after every
file here was written.

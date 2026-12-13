# CR-126 evidence: D-606 bridge test image entry point

All output here comes from real runs on 2026-12-13 (WSL2 Ubuntu 24.04, Docker 29.1.3). Only
Compose project `toolaah-test` was touched.

## Test stack (`--profile full`)

| File | Command | Result |
|---|---|---|
| `build.log` | `bash deploy/images/test/build.sh` | all four `:test` images built, exit 0 |
| `up.log` | `docker compose -f compose.test.yml --profile full up -d --wait` (after `bash tests/stack-secrets.sh`) | exit 1, only because `toolaah-db-seed` exits 3 (`permission denied to create role`, defect D-607, out of scope); `toolaah-wa-bridge` started |
| `ps.txt` | `docker compose -f compose.test.yml ps` | `toolaah-test-toolaah-wa-bridge-1 ... Up 43 seconds (healthy)   127.0.0.1:18082->8080/tcp` |
| `health.txt` | `curl` `GET /healthz` and `POST /v1/test/clock {"advance_ms":1000}` on :18082 | `200`, `204` |
| `logs.txt` | `docker compose -f compose.test.yml logs toolaah-wa-bridge` | `toolaah-wa-bridge test listener on 0.0.0.0:8080`; no `Cannot find module` |
| `down.log` | `docker compose -f compose.test.yml --profile full down -v` | exit 0; containers, volumes and network of `toolaah-test` removed |

D-606 (`Error: Cannot find module '/app/dist/main.js'`) is fixed: the rebuilt
`toolaah-wa-bridge:test` starts the listener from `dist/main.js` with `--role test` and is
`healthy` on :18082. `toolaah-core` did not start because it waits for the seed (D-607).

## Bridge suite, Linux and Windows

`bash evidence/CR-126/run.sh <os> 2>&1 | tee evidence/CR-126/<os>.log` runs `npm ci`, `npm test`
(tap), checks no `dist/` is left behind, builds, runs `dist/main.js` for `--role test`,
`--role primary` and no flags, runs `build:prod` and greps `src/main.ts`.

| File | Host | Result |
|---|---|---|
| `linux.log` | WSL2 Ubuntu 24.04, Node 22 | PASS, 192 tests, 0 fail |
| `windows.log` | native Windows node.exe (Node 24) under Git for Windows bash, clone of the pushed branch | PASS, 191 pass, 1 skipped (SIGTERM exit 0 case, skipped on `win32` where signals are forced kills) |

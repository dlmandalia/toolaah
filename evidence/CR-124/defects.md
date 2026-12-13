# CR-124 defects (D-605..D-607)

Found in the `--profile full` run of 13-12-2026 (`README.md`). Each one stops a
service for a reason outside this CR's owned paths. None was worked around: no
product code, contract SQL or entry point was changed, and no healthcheck was
weakened. Log lines are quoted from `logs.txt` and `core-run.txt`.

| ID | ATs affected | Steps | Expected | Actual | Owner |
|---|---|---|---|---|---|
| D-605 | all ten notes ATs (core :18080) | `docker compose -f compose.test.yml --profile full up -d --no-deps toolaah-core` after the seed step failed (`core-run.txt`; the DB holds 0001..0013) | Core loads `tests/site/stack.toml`, reads its two secrets, connects, and serves `/readyz` 200 | Core passes config (no exit 2), secrets (no exit 3), DB connect and fence probe, then exits 4: `toolaah-core-1  \| toolaah-core-bin: Deps needs settings (M04), outbox (M21) and ledger (M02) impls; none is wired on this base`. `crates/toolaah-core-bin/src/app.rs` `serve_prod` always passes `deps: None` (the D-601 remainder). `curl http://127.0.0.1:18080/readyz` gets `Failed to connect ... 000` | core-bin integrator |
| D-606 | all ten notes ATs (bridge :18082, test clock) | `docker compose -f compose.test.yml --profile full up -d --wait` | `toolaah-wa-bridge:test` starts the CR-123 test listener and answers `/healthz` 200 | Exits 1 at once: `toolaah-wa-bridge-1 \| Error: Cannot find module '/app/dist/main.js'` ... `code: 'MODULE_NOT_FOUND'`. `toolaah-wa-bridge/src/` has no `main.ts`, so `npm run build` emits no `dist/main.js`; the bridge README lists the entry point that starts `src/fake/test_listener.ts` as a follow-up to CR-123. `curl http://127.0.0.1:18082/healthz` gets `Failed to connect ... 000` | bridge (CR-123 follow-up) |
| D-607 | all ten notes ATs (blocks core start in the compose order) | `toolaah-db-seed` applies `contracts/sql/NNNN_*.sql` in name order as `toolaah_app` (CR-124 requirement 7) | Every migration and `tests/site/seed.sql` apply; the step exits 0 and core starts | 0001..0013 apply; 0014 fails and the step exits 3: `psql:/seed/sql/0014_grants_roles.sql:20: ERROR:  permission denied to create role` / `DETAIL:  Only roles with the CREATEROLE attribute may create roles.` / `CONTEXT:  SQL statement "create role toolaah_ro login"`. The file's own header says "Applied by a superuser or owner role, never by toolaah_app" (0110 says the same), so the migrations cannot be applied as `toolaah_app`. The seed SQL never ran. Core stays `Created` (`ps.txt`) because it waits on `service_completed_successfully` | operator / CR author: decide which role applies the contract SQL in the test stack |

The ai-adapter (:18081) and gowa stub (:18083) were healthy with 200 on `/healthz`.
The ai-adapter also logged `openai:gpt-6-luna warm-up: Error after 251 ms: cli not
signed in`: no CLI credentials are mounted in the test stack, and `/healthz` still
answers 200, so this is not recorded as a defect.

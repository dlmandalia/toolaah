# CR-125 evidence: prod `DepPorts` from the `PgDb` (D-605)

- **Date:** 2026-12-13, 07:31-08:44 UTC
- **Host:** WSL2 (Linux 6.6.87.2-microsoft-standard-WSL2, x86_64), the Windows PC's WSL2 Docker daemon
- **Branch:** `factory/365-cr-125-d-605` (base `origin/main` `a427b7bb`)

## Result

`toolaah-core:test` now gets past the old generic exit 4. It reaches the prod deps builder
(`crates/toolaah-core-bin/src/deps_prod.rs`) and exits 4 there, naming the M02 ledger:

```
toolaah-core-1  | toolaah-core-bin: ledger (M02): no Postgres `Ledger` impl is reachable from core-bin (`toolaah-ledger` is not a core-bin dependency); settings (M04) is built over the ledger, so prod cannot start
```

`curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:18080/readyz` gives `000` (connection
refused, curl exit 7): core exits before step 10 binds (`core-run.txt` C).

The settings (M04, `SettingsStore` over `PgSettingRows`) and outbox (M21, `Queue` over
`PgOutboxStore`) halves are real and pass against the `toolaah-test` Postgres primary with its
`vps` sync standby (`app_deps.txt`: `test result: ok. 4 passed`, no `SKIP db`).

## What still stops `/readyz` 200

1. **M02 ledger (this CR's named exit 4).** No Postgres `Ledger` exists in the workspace, and
   `toolaah-ledger` (which has `append_event` over the `AppendStore` seam) is not a dependency of
   `toolaah-core-bin`. `SettingsStore` needs the ledger for `setting.set` events, so prod cannot
   build `DepPorts`. **Follow-up:** a CR that adds `toolaah-ledger` to
   `crates/toolaah-core-bin/Cargo.toml` and a Postgres `AppendStore` / `impl Ledger` (the single
   M02 impl). That CR fills `deps_prod::prod_ledger`; `prod_deps_with` already takes the ledger.
2. **D-607 (seed).** `toolaah-db-seed` still exits 3 at `0014_grants_roles.sql` (`permission
   denied to create role` as `toolaah_app`), so `up --wait` fails and core only starts with
   `--no-deps`, on a DB holding 0001..0013 (`core-run.txt` B3).
3. **Unset prod port slots (next exit 4).** With a ledger in place, `StateBuilder::build(Mode::Prod)`
   would exit 4 next. A one-off probe (not committed) ran `app::start` in `Mode::Prod` through the
   real `PgConnector` on a `full_db` schema of this stack's primary, with `prod_deps_with` over the
   `SeqLedger` test double standing in for the ledger, and got:

   ```
   exit 4 prod needs a real impl for every port: Ledger (unset), Units (unset), DoService (unset), VaultDelivery (unset), Recon (unset), Asks (unset), Notify (unset), WaParse (unset), WaFlow (unset), Read (unset), Sheet (unset), Ingest (unset), AiAdapter (unset), Metrics (unset), SettleService (unset)
   ```

   These slots are outside this CR (see evidence/U2.00z/remaining.md for owners). The bridge
   seams `wa_outbox` and `bridge_auth` live on the api state, not in the `PORTS` slots, so they are
   not in that list; both are also still unset (`app::api_state`).
4. **D-606 (bridge).** Unchanged: `toolaah-wa-bridge` exits 1, no `/app/dist/main.js` (`logs.txt`).
   It does not stop core's `/readyz`, but the full stack is not healthy without it.

## Steps run (from the worktree root)

1. `bash tests/stack-secrets.sh`: created the four git-ignored files in `tests/.secrets/`
   (names only printed).
2. `bash deploy/images/test/build.sh`: all four images built and tagged `:test`, exit 0
   (`build.txt`; `core-run.txt` A). The build context was the worktree at `a427b7bb` plus this
   CR's `deps_prod.rs` / `app.rs` / `app_deps.rs`, before the `allow(clippy::result_large_err)`
   line and the test mutex were added; neither changes the binary's behaviour.
3. `docker compose -f compose.test.yml --profile full up -d --wait` (`core-run.txt` B):
   - Attempt 1 failed to bind `127.0.0.1:55432`: a `TIME_WAIT` socket from an ephemeral port held
     it (`/proc/net/tcp`, no listener). Waited for it to clear.
   - Attempt 2 reused attempt 1's containers; the seed step could not resolve `toolaah-postgres`
     (exit 2). Removed with `docker compose -f compose.test.yml --profile full down -v`.
   - Attempt 3, fresh volumes: Postgres pair healthy, seed exits 3 at 0014 (D-607), ai-adapter and
     gowa stub healthy, bridge exits 1 (D-606). `ps.txt` and `logs.txt` recorded here.
4. `docker compose -f compose.test.yml --profile full up -d --no-deps toolaah-core` against the DB
   as the seed step left it: exit 4 with the `ledger (M02)` line above; `/readyz` `000`
   (`core-run.txt` C).
5. `cargo test -p toolaah-core-bin --test app_deps -- --nocapture` with `TOOLAAH_TEST_DB_URL` on the
   stack primary `127.0.0.1:55432/toolaah_test` as `postgres` (password read from
   `tests/.secrets/pg_super_password` into the variable, never printed). The `postgres` role is
   needed because `full_db` applies every `contracts/sql` file, including 0014 (D-607).
   4 passed, 0 failed, no `SKIP db` (`app_deps.txt`). Each test works on its own `u2_01_cr125_*`
   schema and drops it.
6. The probe in "What still stops" item 3, then deleted from the worktree.
7. `docker compose -f compose.test.yml --profile full down -v` (`core-run.txt` D, exit 0).

## Shared daemon (`after-down.txt`)

After `down -v`, `docker compose -p toolaah-test ps -a` is empty and no `toolaah-test` volume is
left. `docker ps` lists the same eight containers of other projects as before the run. Only project
`toolaah-test` was touched: no `docker stop`, `rm`, `rmi` or prune.

## No secret values

For each of the four files in `tests/.secrets/`, `grep -rF "$(cat <file>)" evidence/CR-125` found
nothing (exit 1 for all four), run after every file here was written:

```
pg_app_password: grep exit 1
pg_mon_password: grep exit 1
pg_repl_password: grep exit 1
pg_super_password: grep exit 1
```

No URL with a password is in any file here; `app_deps.txt` shows the DB URL with the password as
`<tests/.secrets/pg_super_password>`.

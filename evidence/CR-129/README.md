# CR-129 evidence: test-stack boot mode with 503 placeholders for unset ports (D-609)

- **Date:** 2026-12-13, 13:24-16:12 UTC
- **Host:** WSL2 (Linux 6.6.87.2-microsoft-standard-WSL2, x86_64, Ubuntu 24.04.4), the Windows
  PC's WSL2 Docker daemon. WSL2 counts as the Windows host.
- **Branch:** `factory/369-cr-129-d-609` at `4cf64410` (base `origin/main` `f85a1c2f`, which has
  CR-128 / D-608 `PgLedger`)

## Result

A `test-clock` core with `site = "test"` now boots on the `toolaah-test` stack in `Mode::Test`.
Every port slot still unset after `wire_all` gets an explicit placeholder that answers 503 `3004`
`port <name> not wired in the test stack`, and core prints one WARN line for each:

```
toolaah-core-1  | toolaah-core-bin: WARN port Ledger not wired in the test stack; placeholder answers 503
toolaah-core-1  | toolaah-core-bin: WARN port Units not wired in the test stack; placeholder answers 503
toolaah-core-1  | toolaah-core-bin: WARN port DoService not wired in the test stack; placeholder answers 503
toolaah-core-1  | toolaah-core-bin: WARN port VaultDelivery not wired in the test stack; placeholder answers 503
toolaah-core-1  | toolaah-core-bin: WARN port Recon not wired in the test stack; placeholder answers 503
toolaah-core-1  | toolaah-core-bin: WARN port Asks not wired in the test stack; placeholder answers 503
toolaah-core-1  | toolaah-core-bin: WARN port Notify not wired in the test stack; placeholder answers 503
toolaah-core-1  | toolaah-core-bin: WARN port WaParse not wired in the test stack; placeholder answers 503
toolaah-core-1  | toolaah-core-bin: WARN port WaFlow not wired in the test stack; placeholder answers 503
toolaah-core-1  | toolaah-core-bin: WARN port Read not wired in the test stack; placeholder answers 503
toolaah-core-1  | toolaah-core-bin: WARN port Sheet not wired in the test stack; placeholder answers 503
toolaah-core-1  | toolaah-core-bin: WARN port Ingest not wired in the test stack; placeholder answers 503
toolaah-core-1  | toolaah-core-bin: WARN port AiAdapter not wired in the test stack; placeholder answers 503
toolaah-core-1  | toolaah-core-bin: WARN port Metrics not wired in the test stack; placeholder answers 503
toolaah-core-1  | toolaah-core-bin: WARN port wa_outbox not wired in the test stack; placeholder answers 503
toolaah-core-1  | toolaah-core-bin: WARN port bridge_auth not wired in the test stack; left unset, /wa/* and /asks/* answer 401
```

`curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:18080/v1/readyz` gives `200`
(`core-run.txt` E). `GET /v1/dashboard` gives 503 with `"code_num":3004` and
`"detail":"port Read not wired in the test stack"`. `POST /v1/wa/outbox` with no bearer gives 401
(`bridge_auth` unset, fail closed). No `WARN ledger (M02): test-stack test double` line was
printed: with CR-128 merged, `prod_ledger` returns the real `PgLedger`, so the double is not used.

## Placeholders printed vs the CR-125 unset list

| CR-125 item 3 (unset, on its base) | Live run here | Ignored PG test (`full_db` schema) |
|---|---|---|
| Ledger | placeholder | placeholder |
| Units | placeholder | placeholder |
| DoService | placeholder | placeholder |
| VaultDelivery | placeholder | placeholder |
| Recon | placeholder | placeholder |
| Asks | placeholder | placeholder |
| Notify | placeholder | placeholder |
| WaParse | placeholder | placeholder |
| WaFlow | placeholder | placeholder |
| Read | placeholder | placeholder |
| Sheet | placeholder | placeholder |
| Ingest | placeholder | placeholder |
| AiAdapter | placeholder | placeholder |
| Metrics | placeholder | placeholder |
| SettleService | **real** (wired) | placeholder |
| api `wa_outbox` | placeholder | placeholder |
| api `bridge_auth` | WARN only, left unset | WARN only, left unset |

The placeholder list is the set of slots `wire_all` left unset, never a fixed list. On the live
stack `tests/site/seed.sql` sets the `fr60_bullion_jid` setting, so `wire/notes.rs` wires the real
`SettleService` and no placeholder is filled for it. The PG test's `full_db` schema has no such
setting, so `SettleService` stays unset there and is filled. In both runs the printed list equals
the unset list (`linux.txt`: `unset after wire_all` = `placeholders`).

## Cargo runs (`linux.txt`, script `run.sh`)

`bash evidence/CR-129/run.sh "linux (WSL2, the Windows host)"`, with `TOOLAAH_REQUIRE_PG=1` and
`TOOLAAH_TEST_DB_URL=postgres://postgres:<tests/.secrets/pg_super_password>@127.0.0.1:55432/toolaah_test`
on the `toolaah-test` primary (`--profile db`; password read into the variable, never printed).
`result: PASS`.

| Command | Result |
|---|---|
| `cargo test --locked -p toolaah-core-bin --test test_mode` | 1 passed (prod exit 4 names each unset slot) |
| `cargo test --locked -p toolaah-core-bin --test test_mode --features test-clock` | 7 passed, 1 ignored (the PG test) |
| `cargo test --locked -p toolaah-core-bin --features test-clock` | every suite ok, `test_clock.rs` included |
| `cargo clippy --locked -p toolaah-core-bin --all-targets -- -D warnings` | exit 0 |
| `cargo clippy --locked -p toolaah-core-bin --all-targets --features test-clock -- -D warnings` | exit 0 |
| `cargo test ... --test test_mode --features test-clock -- --include-ignored --nocapture` | 8 passed, no `SKIP db`; `/v1/readyz: 200` |
| `cargo build --locked -p toolaah-core-bin --release` | exit 0 |
| `grep -c "not wired in the test stack" target/release/toolaah-core-bin` | `0` |
| `git diff --stat origin/main` | only `src/app.rs`, `src/test_mode.rs`, `tests/test_mode.rs` (+ this folder) |

## Steps run for the live stack (from the worktree root)

1. `tests/.secrets/` already held the four git-ignored files from `bash tests/stack-secrets.sh`.
2. `bash deploy/images/test/build.sh` (`build.txt`). A first attempt stalled for 29 min at
   `info: downloading 3 components` inside the core image build and was stopped (only this job's
   own `docker build` client). The retry built and tagged `toolaah-core:test` (from `4cf64410`,
   `--features test-clock`, 39m 50s) and `toolaah-wa-bridge:test`; it was then stopped by the
   session's background time limit during `toolaah-ai-adapter:test`. The core run needs only
   `toolaah-core:test` and `postgres:16`; the older `ai-adapter` / `gowa-stub` `:test` images were
   left as they were and not started.
3. `docker compose -f compose.test.yml --profile db down -v` for fresh volumes, then
   `docker compose -f compose.test.yml --profile full up -d toolaah-core` without `--wait`
   (the core healthcheck path is wrong, `defects.md` 1). The host load average was ~50 from
   other jobs; the standby's base backup took ~6 min and missed its first health deadline, so
   this `up` hit its 600 s timeout. The standby then turned healthy and the seed exited 0
   (`0001..0226` + `seed.sql`, `db-seed: done`; `core-run.txt` A-B).
4. A second `up -d toolaah-core` and a `compose start toolaah-core` both re-ran the one-shot seed
   on the seeded DB (exit 3, `relation "unit" already exists`) and so refused to start core; an
   `up -d --no-deps` hung under the load. Core, already created in project `toolaah-test`, was
   started with `docker start toolaah-test-toolaah-core-1` (`core-run.txt` C-D).
5. `/v1/readyz` was 200 about 10 s later; the curl checks are in `core-run.txt` E,
   `docker compose -f compose.test.yml --profile full logs toolaah-core` is in `logs.txt` and
   `docker compose -p toolaah-test ps -a` in `ps.txt`.
6. `docker compose -f compose.test.yml --profile full down -v` (`core-run.txt` F, exit 0).

## Shared daemon (`after-down.txt`)

After `down -v`, `docker compose -p toolaah-test ps -a` is empty and no `toolaah-test` volume is
left. `docker ps` lists the same eight containers of other projects as before the run. Only project
`toolaah-test` (and this job's own image builds) was touched: no `docker stop`, `rm`, `rmi` or
prune.

## No secret values

For each of the four files in `tests/.secrets/`, `grep -rF "$(cat <file>)" evidence/CR-129` found
nothing (exit 1 for all four), run after every file here was written:

```
pg_app_password: grep exit 1
pg_mon_password: grep exit 1
pg_repl_password: grep exit 1
pg_super_password: grep exit 1
```

No URL with a password is in any file here; the DB URL is shown with the password as
`<tests/.secrets/pg_super_password>`.

## Defects

See `defects.md`: the `compose.test.yml` core healthcheck curls `/readyz` (404) where the router
serves `/v1/readyz`, and the image build refetches the toolchain components and crates each time.
Both are outside the CR-129 owned paths and not fixed here.

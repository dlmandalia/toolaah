# CR-186 (D-666): U3.02c live run with the product-triggered re-allot, core on the real clock

## Run
- Commit: `dc8d5925` on `factory/426-cr-186-d-666` (base `origin/main` `40839e95` at run time, which includes CR-185).
- Host: WSL2 Ubuntu 24.04 on the Windows PC (`Linux 6.6.87.2-microsoft-standard-WSL2`), Docker 29.1.3. Started 2026-12-20T19:21:40Z. 1-min load 4.39 and 28 GB available RAM just before the start (CLAUDE.md ramp limits: load not over 14, at least 8 GB free).
- Command: `bash evidence/CR-186/run.sh 2>&1 | tee evidence/CR-186/run.log`. The script is a copy of `evidence/CR-184/run.sh`, with the same driver command, `U302C_*` env, lock, log capture and trap. It:
  - takes `flock /home/dipen/.toolaah-factory/live-u322.lock`;
  - runs `bash tests/stack-secrets.sh` and `bash deploy/images/test/build.sh` (build exit 0);
  - edits `compose.test.yml` for the run only: `name: toolaah-cr186`, the two lines that publish `127.0.0.1:55432` removed, and `environment: - TOOLAAH_TEST_REAL_CLOCK=1` on `toolaah-core`. `ss -ltn | grep -c ':55432 '` printed `0`;
  - runs `docker compose -p toolaah-cr186 -f compose.test.yml --profile full up -d --wait` (exit 0);
  - exports `TOOLAAH_REPLAY_DB_ADDR` = the scratch `toolaah-postgres` container address (`172.26.0.4:5432`), inserts one `legal_entity` row by SQL (id 1), seeds the stock (below), and runs `cargo test -p toolaah-e2e latency_ui::ui::live -- --ignored --test-threads=1 --nocapture` with the `U302C_*` variables;
  - after the run prints the `reallot` outbox checks (below).
- **Stock seed.** The CR-184 seed with 440 bars instead of 220: the supplier party `U302C-SUPPLIER` under legal entity 1 with `party_role` `supplier`, the silver buy seed trade `U302C-SEED` (`qty` 132000000, `qty_packages` 440, `source 'ui'`), one receipt on it, and 440 bars from `generate_series(1, 440)`: commodity 1, `weight` 300000, lot `U302C-LOT` seq 1..440, `bar_no` `U302C-001`..`U302C-440`, brand `U302C`. No `allocation` row is inserted. `run.log` shows `BEGIN`, `INSERT 0 440`, `COMMIT` and `seed exit: 0`, then `free silver bars (30 kg, no live allocation): 440` and `allocation rows: 0`. 440, not the issue's 220: since CR-185 every API trade takes one bar on its create's re-allot, and the save flow's 200 creates plus the re-allot flow's 200 creates need 400. 440 keeps CR-184's 10% headroom.
- **Real clock on.** `toolaah-core.log` holds the boot line once: `toolaah-core-bin: WARN clock: TOOLAAH_TEST_REAL_CLOCK=1, the test stack runs on the real SystemClock; POST /v1/test/clock has no effect on it` (`boot line count: 1` in `run.log`).
- **Re-allot trigger.** The product's own (CR-185): a trade create and a trade edit each write a `reallot` outbox row in the save transaction and wake the worker. The driver writes nothing to the DB (no `insert`, `update` or `delete` under `tests/e2e/latency/ui/`); it only reads `metric_latency` `path = 'reallot'` rows. Neither the script nor the driver calls the test clock endpoint.
- **Logs and teardown.** The core, bridge, ai-adapter and stub logs were captured before `docker compose -p toolaah-cr186 ... down -v` (`down exit: 0`). Then the trap ran `git checkout -- compose.test.yml`. After that, `git status --porcelain -- compose.test.yml` printed nothing, `docker compose -p toolaah-cr186 ps -a` listed no container, and `docker volume ls --filter label=com.docker.compose.project=toolaah-cr186 -q` printed nothing. No command named the shared `toolaah-test` project.

## Create re-allot handling
The create-row wait was used, not version matching. `metric_latency` has no trade or version column (`contracts/sql/0013_setting_metric.sql`), so a row cannot be matched to a PATCH; the driver runs one re-allot at a time and takes the multiset difference against a baseline. Since CR-185 the throwaway trade's create also re-allots, so each attempt reads baseline A, sends the POST, waits for exactly one new `ok` row (the create's re-allot, which takes the trade's bar), and only then re-reads the trade with `GET /v1/trades/{id}` (`reallot_state` `DONE`). The re-read is needed because an applied re-allot bumps `trade.version` (`BUMP_TRADE`), so the POST's version would be stale for the PATCH's `If-Match`. Then it reads baseline B, sends the PATCH with the GET's version, and takes the one new row against B as the sample. Without the wait the create's row could land after baseline B and be taken for the PATCH's.

## Results
**U3.02c passes. `summary.json` has `"pass": true`, with save, dashboard and re-allot each at 200 valid samples and no incomplete attempt.**

| flow | attempts | valid n | incomplete | p50 | p95 | p99 | max |
|---|---|---|---|---|---|---|---|
| Save | 200 | 200 | 0 | 9955 us | 12484 us | 16634 us | 29491 us |
| Dashboard | 200 | 200 | 0 | 2925 us | 4722 us | 6693 us | 13227 us |
| Re-allot | 200 | 200 | 0 | 20433 us | 24704 us | 29468 us | 37162 us |

Re-allot hop p95 (`summary.json`), pickup included: pickup 9366 us, snapshot 4538 us, solve 215 us, alloc txn 7071 us, fanout 4850 us; sum 26040 us.

- **The pickup is the product path now.** CR-184's pickup p95 was 993227 us: the driver's outside insert fired no in-process wake, so the worker saw it only on its 1 s recheck. With the product's own row and wake (CR-185) the pickup p95 is 9366 us, and the re-allot p95 (24704 us) is far under the 700000 us limit.
- **Every re-allot flow row was `ok`.** All 200 attempts passed the create step (exactly one new `ok` row) and gave one `ok` PATCH row, so the re-allot flow produced 400 `ok` rows. The save-flow re-allots never leaked into a baseline: a leaked row would have made a create step or a sample see two new rows and fail, and incomplete is 0.
- Save and dashboard are client-side request-to-response times, as in CR-173 to CR-184. Both are well inside their gates.
- `toolaah-core.log` has no `error`, `panic` or `infeasible` line. It has 425 `allotment_bar_cap_hit=1` lines (free bars above the 128 cap), harmless here as in CR-184, because one bar fills a one-peti trade.

## Outbox check
The after-run section of `run.log`:

| check | value | reading |
|---|---|---|
| `reallot` outbox rows | 800 | `DONE \| 800`; no row left NEW or CLAIMED |
| API trades (`ref <> 'U302C-SEED'`) | 400 | 200 save flow + 200 re-allot flow, each created once and PATCHed once |
| duplicate `(trade_id, version)` rows | 0 | no row repeats a product row, so nothing was inserted from outside |
| most `reallot` rows for one trade | 2 | one create, one edit |

800 = 400 creates + 400 successful PATCHes: one product row per write and nothing else. `metric_latency` holds `reallot | ok | 600` and `reallot | noop | 42` : 642 rows for 800 outbox rows. The re-allot flow accounts for 400 `ok` rows, one per outbox row. The other 242 (200 `ok`, 42 `noop`) belong to the save flow's 400 outbox rows. The worker writes one row per coalesced trade, and only the save flow lets a create's and a PATCH's rows be pending together, because nothing waits between them. The `noop` rows are outside the measured flows and were not examined further. Allocations are `COMMITTED | 400` with 40 of 440 bars free: one bar per API trade.

## Files
- `run.sh`: the run script. `run.log`: its full output.
- `summary.json`: the live test's `summary_json()`, `"pass": true`; copied byte for byte to `evidence/U3.02c/summary.json`.
- `toolaah-core.log`, `toolaah-wa-bridge.log`, `toolaah-ai-adapter.log`, `toolaah-gowa-stub.log`: the service logs, taken before `down -v`. The ai-adapter logged nothing.
- `linux.log`, `windows.log`: `cargo test --locked -p toolaah-e2e latency_ui::ui::real_clock` (33 `real_clock_*` tests, all passing) on Linux and from the Windows host.

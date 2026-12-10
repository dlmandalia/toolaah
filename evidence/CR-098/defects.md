# CR-098 defects: tests excluded from `rust-pg-all`

Every test below is passed to the toolaah-core-bin run of `rust-pg-all` as `--skip <name>`, and the
set ends with `--exact` (`.github/workflows/ci.yml`, the `case` in the last step). No other crate has
an exclusion. Each one was seen failing in a local run of the job's commands against a single fresh
`postgres:16` (`README.md`, "How the logs were made"); the failure column is the panic line from
that run. All of them except the CR-092 list (`e2e_boot_flow`, `AT_FR_79_a`, `at_fr_15_a`,
`wire_stock_alloc_smoke`, kept as is) and `kinds::ac6_each_worker_claims_only_its_kind` are
`#[ignore]` tests that `--include-ignored` now runs.

| Test | Crate / target | Failure seen | Owner |
|---|---|---|---|
| `e2e_boot_flow` | toolaah-core-bin `e2e` | `QUORUM_LOST` (CR-092 list) | PR #672 (U2.00q) |
| `AT_FR_79_a` | toolaah-core-bin `wire_docs` | `QUORUM_LOST` (CR-092 list) | PR #672 (U2.00q) |
| `at_fr_15_a` | toolaah-core-bin `wire_stock_alloc` | `QUORUM_LOST` (CR-092 list) | PR #672 (U2.00q) |
| `wire_stock_alloc_smoke` | toolaah-core-bin `wire_stock_alloc` | `QUORUM_LOST` (CR-092 list) | PR #672 (U2.00q) |
| `kinds::ac6_each_worker_claims_only_its_kind` | toolaah-core-bin `e2e` | `render row failed back: CLAIMED 1` (kinds.rs:149), after 210 s | U2.00q defect 7 (U2.02 / M21 worker-loop follow-up) |
| `wire_docs` | toolaah-core-bin `wire_docs` | precondition receipt 503 `QUORUM_LOST` (wire_docs.rs:284) | PR #672 (U2.00q); ignore reason #616 follow-up |
| `wire_docs_do_delivery_smoke` | toolaah-core-bin `wire_docs` | precondition receipt 503 `QUORUM_LOST` (wire_docs.rs:284) | PR #672 (U2.00q); ignore reason #616 follow-up |
| `AT_FR_26_a` | toolaah-core-bin `wire_docs` | precondition receipt 503 `QUORUM_LOST` (wire_docs.rs:284) | PR #672 (U2.00q); ignore reason CR-110 defect 3 |
| `AT_FR_99_a` | toolaah-core-bin `wire_docs` | precondition receipt 503 `QUORUM_LOST` (wire_docs.rs:284) | PR #672 (U2.00q); ignore reason CR-110 defect 3 |
| `AT_FR_100_a` | toolaah-core-bin `wire_docs` | precondition receipt 503 `QUORUM_LOST` (wire_docs.rs:284) | PR #672 (U2.00q); ignore reason M04 DO-number Settings key |
| `wire_stock_alloc` | toolaah-core-bin `wire_stock_alloc` | `POST /receipts` 503 `QUORUM_LOST` (wire_stock_alloc.rs:418) | PR #672 (U2.00q); ignore reason CR-110 defect 4 |
| `at_fr_22_a` | toolaah-core-bin `wire_stock_alloc` | 503 `QUORUM_LOST` (wire_stock_alloc.rs:598) | PR #672 (U2.00q); ignore reason CR-110 defect 1 |
| `at_nfr_24_a` | toolaah-core-bin `wire_stock_alloc` | 503 `QUORUM_LOST` (wire_stock_alloc.rs:656) | PR #672 (U2.00q); ignore reason CR-110 defect 2 |
| `wire_admin` | toolaah-core-bin `wire_admin` | `recon eod:` assertion (wire_admin.rs:295) | U2.07 defect (evidence/U2.07/defects.md) |
| `at_fr_28_a` | toolaah-core-bin `wire_admin` | status assertion (wire_admin.rs:373) | U2.07 defect |
| `at_fr_5_a` | toolaah-core-bin `wire_admin` | `Asks is wired` (wire_admin.rs:401) | U2.07 defect |
| `at_fr_96_a` | toolaah-core-bin `wire_admin` | `Asks is wired` (wire_admin.rs:456) | U2.07 defect |
| `at_fr_122_a` | toolaah-core-bin `wire_admin` | status assertion (wire_admin.rs:508) | U2.07 defect |
| `wire_recon_asks_settings_vaults_smoke` | toolaah-core-bin `wire_admin` | `p.recon.is_some() && p.asks.is_some() ...` (wire_admin.rs:536) | U2.07 defect |
| `wire_read` | toolaah-core-bin `wire_read` | `start failed: exit 4: the api router needs the Read and Settings port slots` | U2.09 defect (evidence/U2.09/defects.md) |
| `wire_read_sse_smoke` | toolaah-core-bin `wire_read` | same `start failed: exit 4` | U2.09 defect |
| `at_fr_33_a` | toolaah-core-bin `wire_read` | same `start failed: exit 4` | U2.09 defect |
| `at_fr_62_a` | toolaah-core-bin `wire_read` | same `start failed: exit 4` | U2.09 defect |
| `at_nfr_2_a` | toolaah-core-bin `wire_read` | same `start failed: exit 4` | U2.09 defect |
| `at_fr_13_a_wire_wa_ai_client_extract_deadline` | toolaah-core-bin `wire_wa` | `blocked: no AiClient in wire/wa.rs (D5, D6)` (wire_wa.rs:133) | U2.08 defect D5, D6 (evidence/U2.08/defects.md) |
| `wire_wa_ai_client_reuses_connection` | toolaah-core-bin `wire_wa` | `blocked: no AiClient in wire/wa.rs (D5, D6)` | U2.08 defect D5, D6 |
| `wire_wa_no_io_at_wire_time_closed_ai_url` | toolaah-core-bin `wire_wa` | `blocked: no AiClient in wire/wa.rs (D5, D6)` | U2.08 defect D5, D6 |
| `wire_wa_routes_contract_status` | toolaah-core-bin `wire_wa` | `blocked: no AiClient in wire/wa.rs (D5, D6)` | U2.08 defect D1-D7 |
| `at_nfr_17_a_wire_wa_replay_same_key_returns_first_result` | toolaah-core-bin `wire_wa` | `blocked: no AiClient in wire/wa.rs (D5, D6)` | U2.08 defect D1-D7 |
| `at_fr_11_a_wire_wa_holding_enqueued_45s` | toolaah-core-bin `wire_wa` | `blocked: no AiClient in wire/wa.rs (D5, D6)` | U2.08 defect D1-D7 |
| `wire_wa_inbound_outbox_extract_client_smoke` | toolaah-core-bin `wire_wa` | `blocked: no AiClient in wire/wa.rs (D5, D6)` | U2.08 defect D1-D7 |
| `wire_wa_route_timeout_classes` | toolaah-core-bin `wire_wa` | 401 `UNAUTHORIZED` "bridge bearer check not wired" (wire_wa.rs:912) | U2.08 defect D7, D8 |
| `at_fr_7_a` | toolaah-core-bin `wire_trades` | 503 `BUSY` "port not wired for this route" (wire_trades.rs:448) | CR-115 (evidence/CR-115/defects.md) |
| `at_fr_105_a` | toolaah-core-bin `wire_trades` | create party 503 `BUSY` "port not wired for this route" (wire_trades.rs:156) | CR-115 |
| `env_guard_feature_matrix` | toolaah-core-bin `env_guard` | `--features gowa-prod,fake-transport must not build` (env_guard.rs:41), after nested `cargo check` builds | U2.49 (env guard) |

## Side effect of `--exact` on a shared name

libtest applies `--skip` to every test binary of the crate. `at_fr_22_a` is also the name of a
passing test in toolaah-core-bin `workers` (`tests/workers.rs:748`), so that test is skipped too.
It is the only collision: every other name above matches exactly one test in
`cargo test -p toolaah-core-bin --features postgres -- --list --include-ignored`.
`workers::at_fr_22_a` uses a mock `AllocService` and no PostgreSQL, and it still runs in full in the
`rust` job's `cargo test --workspace` (it is not `#[ignore]`). Renaming either test is a
`crates/**` change and out of scope here.

## `kinds::ac6_each_worker_claims_only_its_kind` failed two ways

- In a discovery run of toolaah-core-bin alone on a fresh container (not the job order) it failed
  with `23505 duplicate key ... pg_authid_rolname_index (toolaah_app)`: two tests applied
  `contracts/sql/0014_grants_roles.sql` at the same time and both ran `create role toolaah_app`.
  In the job order toolaah-alloc runs first and creates the role.
- In a full run of the job's commands it failed with `render row failed back: CLAIMED 1`, the race
  that evidence/U2.00q/defects.md item 7 describes (shutdown can commit a claim nobody handles until
  the lease ends). That second failure is why it is excluded. It is not `#[ignore]`, so it still runs
  in the `rust` job, where there is no URL and it returns early.

## Deferred by intake
- Issue item 2 (the compose-stack `tests/e2e` step with `docker compose up` and
  `cargo nextest run -p toolaah-e2e --run-ignored all`) is deferred to a follow-up.
- Issue item 3 (the Windows self-hosted job, `.github/workflows/ci-win-selfhosted.yml`) is deferred to
  a follow-up. This branch does not change that file.

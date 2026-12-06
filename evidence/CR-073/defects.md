# CR-073 defects and open items

Built to `spec.md` of job 308 (issue #619, intake rescope: answer 3 fallback). #508 / PR #623 (U2.00z) is on
`origin/main` (d8c9720): `Deps.pg: Option<Arc<PgDb>>` and core-bin's `postgres` feature exist, so the report store is
built from that handle. Each item below stays open after this PR.

- **(a) Live WA inbound follow-up CR.** `WaReport` (`crates/toolaah-core-bin/src/wire/wa.rs`) is built and tested
  with fakes, but nothing routes `/v1/wa/inbound` text to it. `WaFlow`, `WaParse`, `Notify`, `BridgeAuth` and
  `WaOutboxSource` still have no non-test impl in core-bin. Proposed follow-up CR (one line): "wire `WaFlow`,
  `BridgeAuth` and the WA outbox source into core-bin and dispatch the pending-delivery tokens from
  `/v1/wa/inbound` to `wire::wa::WaReport` built from `AppState.pending_delivery`". The nine WA and mixed e2e tests in
  `tests/e2e/pending_delivery/tests.rs` (R15, R9-R11b, the PRD fixture, the WA 3007) wait on it.
- **(b) R7/R8 ignore reason.** `tests/e2e/pending_delivery/tests.rs` is under `tests/**` (protected), so this branch
  cannot change the `#[ignore = "CR-073 #619: report route + WA wiring"]` on R7 and R8. The holdout lane (ADR-024) or
  a human has to move them to the follow-up's number or drop the ignore once the compose core boots. Their
  assertions are covered here against a real `PgDb` by `pending_delivery_route_real_pg_2026` (11b).
- **(c) R7/R8 fail on the compose stack.** Run with `--ignored` (linux.log, windows.log): all three fail with
  `toolaah-core not healthy: ... connection refused`. Cause: there is no `toolaah-core:test` image, and the core binary
  still exits 2 at `load_config` (`app.rs` step 1, #460), so the `full` profile core cannot start. Not this unit.
- **(d) No production names seam; no per-commodity grand.** `ReportNames` has only a test impl: no port on main
  returns a party display name or a commodity name and unit code by id. `toolaah_read::Report.grand` is per side
  summed across commodities, which ADR-007 forbids showing, so the WA body's grand totals are left empty (the
  `*Grand totals*` heading prints with no lines). Both need store work in M26/M05 (U2.55 defects (a), U2.54 (h)).
- **(e) `READ_DEADLINE` vs 3007.** The route sits inside `edge::wrap`, whose GET deadline is `READ_DEADLINE` (3 s).
  A 2 s permit wait plus a 2 s statement timeout can pass 3 s, so the edge can answer its own deadline error before
  the report's 3007. Neither value is changed here (out of scope).
- **(f) Separate edge limiter.** The report route has its own `edge::wrap` instance, so its 64-request
  `ConcurrencyLimit` is separate from the `toolaah-api` router's. Sharing one needs a `toolaah-api` change. M26's
  own semaphore of 2 still bounds DB load.
- **(g) Duplicate command matchers.** `toolaah_read::pending_delivery::is_report_command` (used by
  `PendingDelivery::wa`) and `toolaah_notify::pending_delivery::is_pending_delivery_command` both exist (U2.55
  defects (d)). `WaReport` uses only the first, through `PendingDelivery::wa`. Removing one is out of scope.
- **(h) Path dependencies.** `toolaah-read` and `toolaah-notify` are not in the root `[workspace.dependencies]`, and
  the root `Cargo.toml` is outside `owned_paths`, so core-bin names them by `path`. A later CR may move them to
  `workspace = true`.
- **(i) FR-2 action names.** The ledger actions `pending_delivery_actor_denied` and `pending_delivery_timeout`, with
  `object_type` `report` and `object_id` `pending-delivery`, are this unit's choice (the LLD names no action). The
  approver may treat them as a contract choice.
- **(j) HTTP route has no actor scope.** Like sibling GETs, `GET /v1/reports/pending-delivery` needs no actor
  header and serves every party (staff / dashboard, api.md §1); access relies on the tailnet-only rule.

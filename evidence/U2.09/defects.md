# U2.09 defects: ports left unset and tests ignored under Requirement 5

`wire/read.rs` sets no port. The impls and routes below are not available to core-bin on this base
(origin/main 9be2fe7). Each port stays unset: a mock in test mode, exit 4 in prod (02-w2-core-bin §1
step 7). U2.09 must not edit the files that would fix them (spec Requirement 6, "Out of scope").

| # | Port / route / item | What is missing | Owner | Tests ignored |
|---|---|---|---|---|
| 1 | `Read` (M26) | `toolaah-read` is not in `crates/toolaah-core-bin/Cargo.toml`. Its impl `views::ReadViews<S: ReadStore, P: Read>` also needs a Db-backed `ReadStore` (only `MemStore` exists) and a `Read` provider for `status` and `events`; `status_sse::StatusReader<S: StatusStore>` needs a Db-backed `StatusStore` (none exists). Both module docs say the Postgres store "belongs to U2.09", but U2.09 owns only `wire/read.rs`, and a persistence adapter in core-bin is outside a wire fn (02-w2-wiring §1, U2.06 feedback-1 #2). No impl serves `Read::events` over `event`. | M00 CR for the core-bin dependency; W1 M26 crate owner or U2.00 for the Db-backed `ReadStore`, `StatusStore` and events provider | `wire_read`, `at_fr_33_a`, `at_fr_62_a`, `at_nfr_2_a` |
| 2 | `Metrics` (M35) | `toolaah-metrics` is not a core-bin dependency, and `metrics::MetricsRecorder<S: MetricsStore>` has no Db-backed `MetricsStore` (sql/0013 `metric_latency`, `ai_attempt`, `metric_rss`). | M00 CR for the core-bin dependency; W1 M35 crate owner or U2.00 for the store | none (no route of this unit calls `Metrics`) |
| 3 | Route `GET /v1/trades/{id}/events` | `toolaah_api::router::router` merges only `read::routes()` and `settings::routes()`. `routes/trades.rs` serves the stream with its own `TradesState` and a `TradeEvents` seam, is not mounted, and no `TradeEvents` impl sits over the `AppState` SSE hub. The path is 404 (not problem+json) today, so the unknown-trade 1003 check cannot run. | CR-045 (#470) / W1 M25 `toolaah-api` router, plus U2.01 `app::api_state` | `wire_read`, `wire_read_sse_smoke` |
| 4 | SSE event id and `Last-Event-ID` replay through `AppState` | U2.02's hub behind `AppState.sse` has `publish(topic, event, data)`: no event id or seq, no replay history, and no topic naming rule for a trade. So `id: <trade_id>:<seq>` and replay after `Last-Event-ID` cannot come from a publish through `AppState`. `toolaah_read::status_sse::SseHub` has both (frame `event: reallot`, `id: <trade_id>:<seq>`, `retry: 2000`, replay depth 8) but is not the `AppState` hub. The test publishes on topic `trade:<id>`; pick one hub and one topic rule. | U2.01 / U2.02 (`state::SseHub`, `workers/sse_hub.rs`), merger | `wire_read_sse_smoke` |
| 5 | Timeout classes `read` 5 s and `sse` none | `toolaah-api/src/edge/deadline.rs` gives every GET 3 s. The read views get 3 s, not 5 s, and an SSE stream behind the edge would be cut at 3 s. The wire unit sets no class (no `StateBuilder` setter for one). | W1 M25 `toolaah-api` edge (CR-045 #470 or a follow-up) | none |

Readiness: every `/readyz` case the spec names (vps not streaming, flush lag 51 ms, streaming with
lag 0 and 50 ms) can be driven through U2.01's `Readiness` setters, and `wire_read_readyz` runs them.
No readiness case is left out.

## Notes

- The ignored tests carry `#[ignore = "D: ..."]` naming the missing port or route. They were seen
  failing on a real test database (red.log section 2: `start failed: exit 4: the api router needs
  the Read and Settings port slots`). Once rows 1, 3 and 4 close, run them with
  `TOOLAAH_TEST_DB_URL=... cargo nextest run -p toolaah-core-bin --test wire_read --run-ignored all`.
  Without a test database they print `SKIP db` and return.
- The DB-backed tests apply sql/0100 and sql/0105 without their `grant` lines: the roles they name
  are created only by sql/0014, which needs a superuser the test role is not.
- The `at_fr_33_a` fixture totals were checked against `v_dashboard_party_period` directly with
  psql (red.log).
- These run now: `wire_read_leaves_unmerged_ports_unset` and `wire_read_in_wire_all` (no slot set,
  no `Db` call, prod refuses with exit 4 naming Read and Metrics), `wire_read_routes_over_mock_read`
  (the four views 200 `{items, next_cursor}`, `limit=201` 422/1001, `/healthz` 200, over a `Read`
  mock set after `wire_all`), `wire_read_busy_3004` (503, 3004, `retry_after_ms`) and
  `wire_read_readyz` (3001).

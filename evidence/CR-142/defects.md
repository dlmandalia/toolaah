# CR-142 defects: what the core-bin Read / Metrics wiring leaves open

CR-142 adds `toolaah-metrics` (with its `postgres` feature) to `crates/toolaah-core-bin/Cargo.toml`
and sets two slots in the new `crates/toolaah-core-bin/src/wire/read_metrics.rs` (ORDER 62) when
`Deps.pg` is present: `Read` = `ReadViews<PgReadStore, StatusProvider<PgStatusStore>>` on the
`PgDb` reads pool, `Metrics` = `pg_metrics` on the writes pool. Without `Deps.pg` both stay unset.

Result of `cargo nextest run -p toolaah-core-bin --test wire_read --run-ignored all` against the
compose.test.yml Postgres (`linux.log`, `windows.log`): of the 5 formerly ignored cases,
`at_fr_33_a`, `at_fr_62_a` and `at_nfr_2_a` pass; `wire_read` and `wire_read_sse_smoke` fail. No
`permission denied` on `v_trade_position` or any other view showed in either run (the test schema
applies sql/0100 and 0105 without their `grant` lines, as `wire_read.rs` does), so no grant defect
is recorded. Nothing below is worked around: no `#[ignore]` is removed and no test is changed.

| # | Gap | Evidence | Owner |
|---|---|---|---|
| 1 | **`wire_read.rs::wire_read` still fails on `/v1/events`.** The wired `Read` answers `events` through CR-133's `StatusProvider::events`, which returns a port error ("events not served"); the router maps it to 500 / 9001. Real failure: `thread 'wire_read' (916052) panicked at crates/toolaah-core-bin/tests/wire_read.rs:101:5:` / `assertion \`left == right\` failed: /v1/events: {"code":"INTERNAL","code_num":9001,"detail":"events not served",...}` / `left: 500` / `right: 200`. `/v1/dashboard`, `/v1/status` and `/v1/pending` pass the same loop first (it asserts them in that order). | `linux.log:95-98`, `windows.log:99-102` (live DB `wire_read` section); `crates/toolaah-read/src/status_sse/provider.rs:73` (`not_served("events not served")`); `evidence/CR-133/defects.md` | M26 (`Read::events` store over the ledger / `/v1/events`), then nothing in core-bin: the slot already carries it |
| 2 | **`/v1/trades/{id}/events` for an unknown trade is not 404 / 1003.** Since CR-115 the trades router is mounted (row 3 of `evidence/U2.09/defects.md` is closed: `wire_read_sse_smoke` gets 200 `text/event-stream` and `retry: 2000` from it, row 3 here). But core-bin's `TradeEvents` (`wire/trades.rs:95`, `subscribe(_id, _after_seq)`) ignores the id and opens a stream for any trade, so the last assertion of `wire_read` (`/v1/trades/{id+1000}/events` 404 / 1003) cannot pass either. The run does not reach it (row 1 fails first); this row is from the code, not a log line. | `crates/toolaah-core-bin/src/wire/trades.rs:95-110`; `crates/toolaah-api/src/routes/trades.rs` `stream_trade_events` (`subscribe` result mapped by `attempt!`) | CR-115 owner (`wire/trades.rs`): check the trade exists before subscribing |
| 3 | **`wire_read.rs::wire_read_sse_smoke` fails: no event id or `Last-Event-ID` replay through the `AppState` hub.** The stream opens (status 200 and `retry: 2000` are read), but `app.state.publish("trade:<id>", "reallot", ...)` never reaches it: core-bin's `TradeEvents::subscribe` holds an empty channel not fed by the `AppState` hub, and the hub has no event id or seq. Real failure: `thread 'wire_read_sse_smoke' (916059) panicked at crates/toolaah-core-bin/tests/wire_read.rs:455:29:` / `no "id: 1:3" within 5 s: D` / `retry: 2000`. | `linux.log:103-105`, `windows.log:104-106`; `evidence/U2.09/defects.md` row 4; `crates/toolaah-core-bin/src/wire/trades.rs:95-110` | U2.02 hub owner (event id / seq, replay history, trade topic) + CR-115 owner (`TradeEvents` over the hub); U2.09 row 5 (sse timeout class) after that |
| 4 | **Doc drift in files CR-142 does not own.** (a) `crates/toolaah-core-bin/src/wire/read.rs:3-6`: "Both stay unset ... `toolaah-read` and `toolaah-metrics` are not core-bin dependencies"; both are set now (by `wire/read_metrics.rs`) whenever `Deps.pg` is present. (b) `crates/toolaah-core-bin/tests/wire_read.rs`: the messages at lines 126 and 130 ("not a core-bin dependency"), the doc comment above `wire_read_leaves_unmerged_ports_unset`, and the ignore reasons at lines 375, 480, 544, 605 and 645 ("Read impl missing (toolaah-read not a core-bin dependency ...)", "/v1/trades/{id}/events not mounted"); `at_fr_33_a`, `at_fr_62_a` and `at_nfr_2_a` now pass and could be un-ignored, `wire_read` / `wire_read_sse_smoke` keep rows 1-3 as their reasons. (c) `evidence/U2.09/defects.md` rows 1-2 (`Read`, `Metrics` not core-bin dependencies, no Db-backed store) and row 3 (trades events route not mounted) are closed by CR-133 / CR-132 / CR-142 and CR-115. | the cited lines | `wire/read.rs` and `tests/wire_read.rs` owner (U2.09); `evidence/U2.09/**` owner (merger) |

## Notes

- `Metrics` is only set; no route or worker calls it yet (spec "Out of scope").
- `wire/read_metrics.rs` runs at ORDER 62, after `wire/read.rs` (60), which sets nothing. Tests that
  set a `MockRead` / `MockMetrics` in `wire_extra` still end up with their mock (the setters
  overwrite and `wire_extra` runs after the registry); the AC5 targets pass (`linux.log`, "no
  database" section).
- Prod: with `Deps.pg` the `build(Mode::Prod)` error no longer names `Read (unset)` or `Metrics
  (unset)` (`wire_read_mount::pg_sets_read_and_metrics_with_no_io`); other slots, e.g.
  `VaultDelivery`, can still be unset and belong to other CRs.

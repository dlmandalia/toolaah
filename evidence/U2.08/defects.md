# U2.08 defects: ports left unset and tests blocked

Base: origin/main 6009f31. U2.08 owns only `crates/toolaah-core-bin/src/wire/wa.rs`,
`crates/toolaah-core-bin/tests/wire_wa.rs` and `evidence/U2.08/**`; nothing below is fixed in a
shared file (spec Requirement 9).

`wire/wa.rs` sets `Outbox` from `Deps.outbox` (the M21 impl `Deps` already holds). The other ports
of the unit row stay unset: a mock in test mode, exit 4 in prod (02-w2-core-bin §1 step 7).

| # | Port / item | File outside the owned paths and what is missing | Owner | Tests blocked |
|---|---|---|---|---|
| D1 | `WaFlow` (M24) | `crates/toolaah-core-bin/Cargo.toml` has no `toolaah-wa-flow`. Its `inbound_flow::InboundFlow` implements `WaFlow`, but `InboundFlow::new` needs real `Idem`, `WaParse`, `Notify` (D2-D4) and an `ApplyDeal` that nothing in core-bin provides. | M00 CR (core-bin dependency) + U2.00 (`ApplyDeal` over `Deps`) | `wire_wa_routes_contract_status`, `at_nfr_17_a_wire_wa_replay_same_key_returns_first_result`, `at_fr_11_a_wire_wa_holding_enqueued_45s`, `wire_wa_inbound_outbox_extract_client_smoke` |
| D2 | `WaParse` (M23) | `crates/toolaah-wa-parse/src/**` has no type that implements `toolaah_ports::WaParse`, and the crate is not in `crates/toolaah-core-bin/Cargo.toml`. | W1 M23 crate owner + M00 CR | as D1 |
| D3 | `Notify` (M22) | `crates/toolaah-notify/src/**` has no type that implements `toolaah_ports::Notify`, and the crate is not in `crates/toolaah-core-bin/Cargo.toml`. | W1 M22 crate owner + M00 CR | as D1 |
| D4 | `Idem` (M03) | `crates/toolaah-idem/src/idem/store.rs` has only the in-memory `MemStore` as a `ClaimStore`; there is no Postgres `ClaimStore` (also evidence/U2.01/defects.md item 4). `IdemService` over `MemStore` would pass the prod exit-4 check while losing every claim on restart, so it is not wired. | W1 M03 (U1.4) Postgres `ClaimStore` | as D1 |
| D5 | `AiClient` HTTP client | `crates/toolaah-core-bin/Cargo.toml` has no HTTP client dependency. The workspace declares `hyper` (client, http1, http2), but core-bin does not depend on it; `hyper-util` and `http-body-util` are only transitive in `Cargo.lock`. The spec forbids adding a dependency or hand-rolling the client, so `AiClient` is not defined and the `AiAdapter` slot stays unset. | M00 CR (core-bin `hyper` + `hyper-util` client deps) | `at_fr_13_a_wire_wa_ai_client_extract_deadline`, `wire_wa_ai_client_reuses_connection`, `wire_wa_no_io_at_wire_time_closed_ai_url`, and every test under D1 (their stand-in adapter goes through the client) |
| D6 | `ai_adapter.url` in `Deps` | `crates/toolaah-core-bin/src/config.rs` parses `SiteConfig.ai_adapter.url`, but `crates/toolaah-core-bin/src/state.rs` `Deps` has no field for it and `crates/toolaah-core-bin/src/app.rs` `start` does not pass it, so a wire file cannot address the adapter. | U2.01 / U2.03 follow-up (merger) | as D5 |
| D7 | Routes `/v1/wa/inbound`, `/v1/wa/outbox`, `/v1/wa/outbox/{id}/ack` | `crates/toolaah-api/src/router.rs` merges only `read::routes()` and `settings::routes()`; `routes/wa.rs` (`WaState`) is not mounted and `edge::AppState` carries no `WaState`. Core-bin has no `WaOutboxSource` over the M21 outbox (the `Outbox` port has only `enqueue`) and no `BridgeAuth` over the bridge-token secret file, and `app::api_state` passes no wa state. All three routes return 404 today. | W1 M25 (`toolaah-api` router/`AppState`) + U2.01 (`app::api_state`, `BridgeAuth` from secrets) + M21 (`WaOutboxSource`) | `wire_wa_routes_contract_status`, `wire_wa_if_match_not_applicable`, `at_nfr_17_a_wire_wa_replay_same_key_returns_first_result`, `at_fr_11_a_wire_wa_holding_enqueued_45s`, `wire_wa_inbound_outbox_extract_client_smoke`, `wire_wa_route_timeout_classes` |
| D8 | Timeout classes `wa_in` 1 s and `poll` 30 s | `crates/toolaah-api/src/edge/deadline.rs` has two classes only: GET/HEAD 3 s and any other method 1.5 s. `POST /v1/wa/inbound` would get 1.5 s, not 1 s, and `GET /v1/wa/outbox?wait_ms=25000` would be cut at 3 s. | W1 M25 `toolaah-api` edge | `wire_wa_route_timeout_classes` |

## Notes

- Every blocked test carries `#[ignore = "blocked: ..."]` naming the defects above. They were run
  with `--run-ignored all` and fail for exactly those reasons (red.log): the `ai_client` helper
  panics with "blocked: no AiClient" (D5, D6), and the route tests get 404 (D7).
- `ai_client(url)` in `tests/wire_wa.rs` is the one place to switch once D5 and D6 close: it then
  returns `Arc::new(wire::wa::AiClient::new(..))`, and `wa_app` should take the URL from `Deps`
  instead of setting the `AiAdapter` slot itself.
- The DB-backed tests use `tests/common/mod.rs` `test_db` (`TOOLAAH_TEST_DB_URL`) and print
  `SKIP db` without one. Once D1-D7 close, run them with
  `cargo nextest run -p toolaah-core-bin --test wire_wa --run-ignored all` against a test database
  and check the `msg_claim.key` match (`LIKE '%<msg_id>%'`) and the holding payload's `claim_key`
  against the merged M03/M21 impls.
- `wire_wa_sets_outbox_from_deps_no_io`, `wire_wa_in_wire_all` and
  `wire_wa_stand_in_counts_connections_and_hits` run now: `Outbox` is `Deps.outbox`, the five
  blocked slots stay unset, `wire` makes no `Db` call (`MockDb` with no expectations), `wire_all`
  runs the file, and the stand-in counts connections and requests as the AiClient tests need.

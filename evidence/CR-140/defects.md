# CR-140 defects: what the hub and the edge classes still do not close

CR-140 gives the `AppState` SSE hub a per-topic rising seq, an 8-event replay history per topic
(at most 1024 topics) and `subscribe(topic, after_seq)` on `state::SseHub` and `AppState`. It also
gives the edge deadline the wiring-doc classes `read` 5 s, `save` 1.5 s, `wa_in` 1 s, `poll` 30 s
and `sse` none. This closes evidence/U2.09/defects.md rows 4-5 and evidence/U2.08/defects.md D8 at
the hub and edge level. The rows below stay open; each is outside the CR-140 owned paths.

| # | Item | What is missing | Why it is not built here | Owner |
|---|---|---|---|---|
| 1 | Serve `GET /v1/trades/{id}/events` from the `AppState` hub | `wire/trades.rs` sets `trade_events` to `OpenTradeEvents`, which holds an empty channel open until shutdown and never reads the hub. No `TradeEvents` impl over `AppState::subscribe` exists, so no published event or replay reaches the route yet (evidence/U2.09/defects.md rows 3-4). | Needs an edit to `wire/trades.rs` (or a new core-bin file); CR-140 owns only `src/workers/sse_hub.rs` and `src/state.rs` in core-bin. | Owner of `wire/trades.rs` (U2.04 / CR-115 follow-up) |
| 2 | `wire_read_sse_smoke` stays `#[ignore]`; its topic is `trade:<id>` | The test publishes on `trade:<id>`, while `workers/reallot.rs` publishes on the plain trade id and the hub doc now states that rule. Un-ignoring it needs row 1 and the test's topic changed to `id.to_string()`. | `crates/toolaah-core-bin/tests/**` is not owned. | Owner of `tests/wire_read.rs` (U2.09) |
| 3 | `wire_wa_route_timeout_classes` stays `#[ignore]` | The edge now has `wa_in` 1 s and `poll` 30 s, but the test is also blocked on the `/v1/wa/*` routes not being mounted (evidence/U2.08/defects.md D7). Its doc line still says "the 3 s read class". | `crates/toolaah-core-bin/tests/**` is not owned; D7 is outside this CR. | Owner of `tests/wire_wa.rs` (U2.08) |
| 4 | Doc drift on the read deadline | 04-lld/00-contracts-api.md §1 says "reads hard 3 s (ASSUME)"; 04-lld/02-w2-wiring.md §1 says `read` 5 s. The edge now follows the wiring doc. | `04-lld/**` is read-only for this CR. | LLD owner (doc fix in 00-contracts-api.md §1) |

## Lines this is based on

```
$ grep -n "trade:\|fn topic" crates/toolaah-core-bin/tests/wire_read.rs
467:fn topic(trade_id: i64) -> String {
469:    format!("trade:{trade_id}")

$ sed -n 480p crates/toolaah-core-bin/tests/wire_read.rs
#[ignore = "D: /v1/trades/{id}/events not mounted and the AppState SseHub has no event id or replay, see evidence/U2.09/defects.md"]

$ grep -n "s.publish" crates/toolaah-core-bin/src/workers/reallot.rs
179:                s.publish(&t.to_string(), EVENT, &data);

$ sed -n 884,887p crates/toolaah-core-bin/tests/wire_wa.rs
/// 3003; the outbox long-poll may wait past the 3 s read class up to `wait_ms` inside `poll` 30 s.
#[tokio::test]
#[ignore = "blocked: /v1/wa/* routes not mounted (D7) and no wa_in / poll timeout class (D8), see evidence/U2.08/defects.md"]
async fn wire_wa_route_timeout_classes() {

$ grep -n "set_trade_events\|TradeEvents for" crates/toolaah-core-bin/src/wire/trades.rs
71:        b.set_trade_events(Arc::new(OpenTradeEvents(b.shutdown())));
94:impl TradeEvents for OpenTradeEvents {

$ grep -n "reads hard 3 s" 04-lld/00-contracts-api.md
8:- **Server deadlines (F7)**: claim+202 budget 300 ms; UI save target p95 300 ms, hard 1.5 s; re-allot hard 3 s; reads hard 3 s (ASSUME). 504 `DEADLINE` before BEGIN only; never after BEGIN (see ledger §3).

$ grep -o "\`read\` 5 s.*\`sse\` none" 04-lld/02-w2-wiring.md
`read` 5 s, `file` 60 s, `long` 30 s, `wa_in` 1 s, `poll` 30 s (wait_ms <= 25 s), `sse` none
```

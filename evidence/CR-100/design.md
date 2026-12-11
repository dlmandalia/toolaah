# CR-100 design note: REST replay with DONE in the business txn (2026-12-09)

This note is evidence for the human decision in spec A1. It recommends a design; it is not an ADR and
does not reopen ADR-028. The readable record of ADR-028 is `04-lld/12-delta-v061-data.md`
§ idempotency_key and `evidence/CR-108/defects.md`.

What exists after CR-100: `IdemService::claim_rest(key, &hash, t0) -> RestClaim` and
`rest_request_hash(method, path, actor, body)` in `toolaah-idem`; `PgClaimStore` on `idempotency_key`
with `finish` through the caller's `Tx` (CR-108). No route calls any of it (`routes.md`).

## 1. Why route-level finish is unsafe

The routes in `crates/toolaah-api/src/routes/{do,trades,stock,settings,asks}.rs` call a service port
(`DoService::pack`, `TradeService::create`, `StockService::receipt`, `Settings::set`,
`Asks::answer`) that opens **and commits** its own `Tx`, and only then build the response JSON and
ETag. A route that claims and then writes DONE has two choices, both wrong:

- **DONE after the business commit, in a second txn.** Between the business COMMIT and the DONE
  COMMIT the row is still `CLAIMED`. If the process dies, the pool times out, or the DONE statement
  fails in that window, the business row exists but the claim does not say so. After 62.85 s the
  retry takes over the stale claim (`RestClaim::Run`) and runs the service again: a second DO, trade
  or receipt. That is the exact NFR-17 failure the table exists to stop. Before the 62.85 s, every
  retry gets 202 `IN_PROGRESS` for a request that already succeeded.
- **No claim fence at all, only a replay lookup.** Two concurrent duplicates (double tap, bridge
  retry racing the first request) both miss the lookup, both run the service, and both commit. The
  `INSERT ... ON CONFLICT DO NOTHING` claim stops this only if the loser then waits (`InProgress`)
  instead of running; and the winner's DONE must commit with its business write, or the first bullet
  applies.

So the DONE update has to run in the service's own txn, before its COMMIT. `PgClaimStore::finish`
already runs through the caller's `Tx` and never commits; what is missing is a way for the service to
get the key and attempt, and to produce the stored body itself.

## 2. Smallest port and service change for in-txn DONE

Follow `crates/toolaah-delivery/src/delivery_net/flow.rs`: claim before BEGIN, build the
`StoredResult` inside the service, `idem.finish(&mut tx, key, attempt_id, stored)` as the last
statement before `tx.commit()`.

**2a. How the key and attempt reach the service.** Add one optional field to the
`#[non_exhaustive]` `WriteCtx` (`contracts/ports/src/dto.rs`):

```rust
/// The REST claim this write finishes (CR-100): key and attempt from `claim_rest` `Run`.
pub claim: Option<ClaimTicket>,
```

with `ClaimTicket { key: String, attempt_id: i32 }` (`#[non_exhaustive]`, a `new`). `WriteCtx::new`
sets `None`, so every existing caller and test keeps building. A service that gets `Some(ticket)`
must call `idem.finish(&mut tx, &ticket.key, ticket.attempt_id, stored)` before COMMIT; a
`CLAIM_LEASE_LOST` from `finish` rolls the business txn back (as `delivery_net` does). A service with
`None` (WA path, workers, tests) behaves as today. Each `Pg*Service` gets an `Arc<dyn Idem>` at
construction from core-bin (the same `PgClaimStore`-backed `IdemService` CR-108 already builds in
`wire/trades.rs`).

**2b. The route side.** `toolaah-api` gets a port it can call, because it does not depend on
`toolaah-idem`: a `RestIdem` trait in `contracts/ports` with `claim_rest(key, &[u8; 32], t0) ->
Result<RestClaim, Error>` and `release(key) -> Result<(), Error>`, and `RestClaim` moved into
`contracts/ports` (re-exported by `toolaah-idem`, so CR-100's type stays one type). `AppState` gets an
optional `rest_idem` slot; one helper in `crates/toolaah-api/src/routes/` (for example
`routes/idem.rs`) does, for every write route:

1. read `Idempotency-Key`, `X-Actor`, the method, the path (no query) and the raw body; hash with
   `rest_request_hash`;
2. `claim_rest`: `Replay(stored)` -> answer `stored.http_status` with `stored.result` and
   `Idempotent-Replay: true` (no service call); `InProgress` -> 202 `IN_PROGRESS` (the contract's
   component); `Err` 1001 -> 422 problem; `Run { attempt_id }` -> set `ctx.claim` and call the
   service.

**2c. How the stored body is produced before COMMIT.** The service renders it, as `delivery_net`
`stored_result` does: each service gets one `fn stored_result(&Dto) -> StoredResult` that writes the
contract's response JSON (status and body, `core-v1.yaml` schemas). The route then answers **the
same `StoredResult`** on the live path as on the replay path, instead of rendering the DTO a second
time. That keeps one renderer per response, so a live answer and its replay are byte-identical. The
port methods return the DTO unchanged; the stored body travels back alongside it (for example a
`StoredResult` field on the returned DTO, or a `(Dto, StoredResult)` return on the CR-100a port
revision). The JSON rendering that lives in the routes today moves into the service crates (or a
small shared schema module in `contracts/ports`), never into a second copy.

**2d. ETag on a replay.** The ETag is `W/"<version>"` of the written resource. `StoredResult` holds only a status and a body (no headers, and
0223 has no column for one), so the version has to be in the stored body. Each route-group CR checks
that its response schema carries `version`; where one does not, its `stored_result` adds it. The
replay helper derives the ETag from the stored body's `version` field; it is the value the first response had, because
DONE commits with the write that produced that version. A replay never reads the current row: if the
resource was edited since, the replay still answers the first result and its ETag, and the client's
next `If-Match` gets the normal version conflict. Routes with no version (`/asks/{id}/answer`) send
no ETag on either path.

**2e. Errors release the claim.** When the service returns `Err`, its txn rolled back and DONE never
committed, so the row is still `CLAIMED` and a retry would get 202 for 62.85 s. The route helper
therefore calls `release(key)` on every `Err` from a `Run` call: `PgClaimStore::release_own` sets
`created_at = now() - LEASE`, so the retry's `claim_rest` takes the row over at once and runs again.
This writes no DONE and stores no error: a 4xx (validation, version conflict) is answered to this
request only, and the client's corrected retry with the same key runs fresh. Release is not fenced
by attempt (CR-108 D2), so a release can only make another live attempt's row stale early; that
costs liveness, never exactly-once, because a second runner still needs `finish` on a `CLAIMED` row
and only the first to commit wins. A crash after BEGIN and before COMMIT needs nothing: the row
stays `CLAIMED` and the retry takes it over after 62.85 s, as the pg test
`claim_rest_after_rollback_and_backdate_runs_on_the_same_row` shows.

## 3. Crates each follow-up touches

| change | crates |
|---|---|
| `WriteCtx.claim`, `ClaimTicket`, `RestIdem`, `RestClaim` in ports | `contracts/ports`; `crates/toolaah-idem` (implements `RestIdem`, re-exports `RestClaim`) |
| route helper, `AppState.rest_idem`, `Cargo.toml` unchanged (ports only) | `crates/toolaah-api` (`edge/mod.rs`, `routes/idem.rs`) |
| slot wiring, service construction with `Arc<dyn Idem>` | `crates/toolaah-core-bin` (`state.rs`, `wire/*.rs`) |
| in-txn `finish` + `stored_result` per resource | `toolaah-do`, `toolaah-stock`, `toolaah-trade`, `toolaah-settings`, `toolaah-asks`, `toolaah-party`, `toolaah-alloc`, `toolaah-delivery`, `toolaah-notes`, `toolaah-outbox`, `toolaah-docs` |

## 4. Proposed CR split

Ports first; then one CR per route group, each with its replay tests through the real router on a
fresh cluster (same key twice -> one row and `Idempotent-Replay: true`; other body -> 422; rollback ->
`CLAIMED`, retry after backdate succeeds; error -> release, retry runs at once).

| CR | scope | owned paths |
|---|---|---|
| CR-100a | `WriteCtx.claim`, `ClaimTicket`, `RestIdem` + `RestClaim` in ports; `IdemService` implements `RestIdem`; `AppState.rest_idem` + `routes/idem.rs` helper (unused by routes); core-bin sets the slot | `contracts/ports/**`, `crates/toolaah-idem/**`, `crates/toolaah-api/src/edge/**`, `crates/toolaah-api/src/routes/idem.rs`, `crates/toolaah-core-bin/src/state.rs`, `crates/toolaah-core-bin/src/wire/trades.rs`, `evidence/CR-100a/**` |
| CR-100b | `/dos`, `/dos/{id}/approve` | `crates/toolaah-do/**`, `crates/toolaah-api/src/routes/do.rs`, `crates/toolaah-core-bin/src/wire/docs.rs`, `evidence/CR-100b/**` |
| CR-100c | `/receipts`, `/bars/{id}`, `/bars/{id}/same-distinct` | `crates/toolaah-stock/**`, `crates/toolaah-api/src/routes/stock.rs`, `crates/toolaah-core-bin/src/wire/stock_alloc.rs`, `evidence/CR-100c/**` |
| CR-100d | `/trades*` (after the `trade_reader`/`trade_events` seams make them live; then `STILL_3004` shrinks) | `crates/toolaah-trade/**`, `crates/toolaah-api/src/routes/trades.rs`, `crates/toolaah-core-bin/src/wire/trades.rs`, `evidence/CR-100d/**` |
| CR-100e | `PATCH /settings/{key}`, `POST /asks/{id}/answer` (asks needs `set_asks` and `bridge_auth` wired first) | `crates/toolaah-settings/**`, `crates/toolaah-asks/**`, `crates/toolaah-api/src/routes/{settings,asks}.rs`, `crates/toolaah-core-bin/src/wire/**` (asks slot only), `evidence/CR-100e/**` |
| CR-100f | `/parties*`, `/parties/{id}/contacts`, `/parties/{id}/send-switch` (contacts DELETE starts requiring the key) | `crates/toolaah-party/**`, `crates/toolaah-api/src/routes/parties.rs`, `crates/toolaah-core-bin/src/wire/contacts.rs`, `evidence/CR-100f/**` |
| CR-100g | `/allotments/run`, `/allotments/manual`, `/deliveries` | `crates/toolaah-alloc/**`, `crates/toolaah-delivery/**`, `crates/toolaah-api/src/routes/{alloc,delivery}.rs`, `evidence/CR-100g/**` |
| CR-100h | core-bin wire write routes once mounted: notes, outbound settings/gate/held, booking posts, invoices, query escalate, dest-jid (invoices, escalate and dest-jid start requiring the key) | `crates/toolaah-notes/**`, `crates/toolaah-outbox/**`, `crates/toolaah-docs/**`, `crates/toolaah-core-bin/src/wire/{notes,outbound,booking_post,invoice,query_escalate}.rs`, `crates/toolaah-core-bin/src/app.rs` (mount only), `evidence/CR-100h/**` |

CR-100b, c and d are intake's critical path (NFR-17 on `/dos`, `/trades`, `/stock/receipts`); e is
intake's "settings and asks at least one replay test each". f, g and h close the audit in `routes.md`.
Each group is cross-crate and touches money or stock writes, so each is a high-risk job with its own
model check of the claim/commit order.

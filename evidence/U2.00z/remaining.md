# U2.00z remaining: what this unit did not land

Ruling: Lakshmana for Dipen, 06-12 07:20 IST (job 271 `feedback-1.md`): **option B, split U2.00z**.
This branch lands the `postgres` features, the `PgDb` handle on `Deps`/`Connected`/`AppState`, the
`PartyService`, `ExcessLedger`, `Series` and `DocStore` slots, the Postgres `HoldingStore` with the
live holding worker, a DB-backed boot test (`tests/pg_boot.rs`) and the un-ignore of `at_fr_74_a`.
Everything else is listed below, one row each, with its owner.

**The full DB boot e2e (receipt -> allotment run -> DO -> handover on a fresh schema, spec
requirement 9, AC3, AC10) and the full AC6 (outbox and reallot workers each claim only their kinds)
are MANDATORY before G7. This job does NOT waive them. They belong to U2.00q (#617).** U2.00 (#139)
and G7 start only after U2.00q merges. AC3 and AC10 as written in the spec are NOT met by this job.

## Port slots still unset or mock in the boot path

With the `PgDb` handle present (`PgConnector`), `wire_all` sets `Settings`, `Outbox`,
`AliasMatcher`, `Tax`, `AllocEngine`, `Render`, `TemplateStore`, `PartyService`, `ExcessLedger`,
`DocStore` and `Series`. The rest:

| Slot | Blocker | Owner |
|---|---|---|
| `StockService` (M10) | CR-067 (#612) merged `PgReceiptStore::context`/`save` and `LazyPgStockService` (round 3 rebase); core-bin does not set the slot yet. | core-bin wiring U2.00q (#617) |
| `AllocService` (M12) | CR-068 (#613) merged `PgAskStore` for `Asks` (round 3 rebase). `PgAllocService::new` still needs an `Ingest` adapter (evidence/CR-068/defects.md a) and `Units` (`toolaah-commodity` is not a core-bin dependency). | `Ingest`: follow-up CR or U2.00q (#617); core-bin wiring U2.00q (#617) |
| `DoService` (M16) | CR-068 (#613) merged `PgAskStore` (round 3 rebase); core-bin does not set the slot yet. The DO-invoice link stays fail-closed (evidence/CR-068/defects.md b). | core-bin wiring U2.00q (#617) |
| `DeliveryService` (M18) | CR-069 (#614) merged `PgExtraShortStore` and the Settings-fed `PgCarrySettleAskHook` (round 3 rebase); core-bin does not set the slot yet. Open gaps in evidence/CR-069/defects.md. | core-bin wiring U2.00q (#617) |
| `VaultDelivery` (M17) | CR-071 (#616) merged `VaultSender` (round 3 rebase); core-bin does not build the three `PackSender`s or set the slot yet. | core-bin wiring U2.00q (#617) |
| `TradeService` (M09) | `PgTrade::new` needs `Idem`; the only `ClaimStore` is the in-memory `MemStore`. | U2.00q (#617) |
| `Idem` (M03) | No Postgres `ClaimStore`/`Idem` impl. | U2.00q (#617) |
| `Pricing` (M07) | No `Pricing` port impl exists. | U2.00q (#617) |
| `Units` (M06) | Only impl is `toolaah_commodity::CommodityUnits`; `toolaah-commodity` is not a core-bin dependency. | U2.00q (#617) |
| `Ledger` (M02) | `Deps.ledger` exists but no wire file sets the slot; prod `DepPorts` is `None` (U2.07 defect 6). | #460 for `DepPorts`; slot owner not named (defects.md D2) |
| `Recon` (M19) | No port impl; crate not a core-bin dependency. | evidence/U2.07/defects.md 1 (defects.md D2) |
| `Asks` (M20) | No port impl or Postgres `AskStore`. | evidence/U2.07/defects.md 2 (defects.md D2) |
| `Sheet` (M27) | No port impl; crate not a core-bin dependency. | evidence/U2.07/defects.md 3 (defects.md D2) |
| `Read` (M26) | `toolaah-read` not a core-bin dependency; no Db-backed `ReadStore`. Tests set it as a marked mock. | evidence/U2.09/defects.md 1 (defects.md D2) |
| `Metrics` (M35) | `toolaah-metrics` not a core-bin dependency; no Db-backed `MetricsStore`. | evidence/U2.09/defects.md 2 (defects.md D2) |
| `WaFlow` (M24) | No impl buildable from `Deps`. | evidence/U2.08/defects.md D1 (defects.md D2) |
| `WaParse` (M23) | No port impl. | evidence/U2.08/defects.md D2 (defects.md D2) |
| `Notify` (M22) | No port impl. | evidence/U2.08/defects.md D3 (defects.md D2) |
| `AiAdapter` (AiClient) | No HTTP client dependency; no `ai_adapter.url` in `Deps`. | evidence/U2.08/defects.md D5, D6 (defects.md D2) |
| `Ingest` (M28) | No `serve_stdio()` / port impl. | evidence/U2.02/defects.md 6 (defects.md D2) |
| `NoteService` (M38) | `wire/notes.rs` builds no store-backed impl. | evidence/U2.28/defects.md (b)-(d) (defects.md D2) |
| `SettleService` | As `NoteService`. | evidence/U2.28/defects.md (b)-(d) (defects.md D2) |
| api seams `trade_reader`, `trade_events` | No impl; the `trades` router needs both with `TradeService`. | U2.00q (#617); evidence/U2.09/defects.md 3 |
| api seams `wa_outbox`, `bridge_auth` | No impl; `/wa/*` and `/asks/*` answer 401 without `bridge_auth`. | evidence/U2.08/defects.md D7; constant-time compare #515 |
| `PartyService`, `DocStore` pool class | Wired on `PgDb::reads()`; `PgDb` exposes no writes pool. | defects.md D1 |

## Workers and scheduler jobs still idle or `None`

| Worker / job | Blocker | Owner |
|---|---|---|
| `outbox` worker (`render`, `vault_deliver`, `sheet_mirror`, `digest`, `reminder`) | `PgOutboxStore::claim` claims every due row whatever its kind; a queue over it would take other workers' rows. Idles. | CR-070 (#615); core-bin wiring and full AC6 U2.00q (#617) |
| `reallot` worker | Same kind-scoped claim; `AllocService` unset. Idles. | CR-070 (#615); core-bin wiring and full AC6 U2.00q (#617) |
| scheduler `digest` | No Postgres `DigestSource` (evidence/U2.00j/defects.md (a)). `None`. | defects.md D4; core-bin wiring U2.00q (#617) |
| scheduler `reminders` | No Postgres `AwaitingPremium`. `None`. | defects.md D4; core-bin wiring U2.00q (#617) |
| scheduler `asset_gc` | No owner (evidence/U2.02/defects.md 5). `None`; logs "asset gc: no owner yet". | M17/M28 per evidence/U2.02/defects.md 5 |
| scheduler `recon` | Runs from the state, but the `Recon` slot is unset, so the nightly pass has nothing to call. | as `Recon` above |

The `holding` worker is live on `PgHoldingStore` when the state holds a `PgDb`; its queue only
enqueues and calls `holding_done`, never claims (`tests/holding_pg.rs`, `tests/pg_boot.rs`).

## Tests not landed

| Test | Blocker | Owner |
|---|---|---|
| Full DB boot e2e `crates/toolaah-core-bin/tests/e2e/` (receipt -> allotment run -> DO -> handover, SQL checks, 3004 sweep with every router filled) | Every step above: `StockService`, `AllocService`, `DoService`, `DeliveryService`. **Mandatory before G7; not waived.** | U2.00q (#617) |
| Full AC6 (one `reallot`, `render` and `holding` row; each worker claims only its kind) | Kind-scoped claim. **Mandatory before G7; not waived.** | CR-070 (#615), U2.00q (#617) |
| AC4 boot test for `trade_service`, `stock_service`, `alloc_service`, `do_service`, `vault_delivery`, `delivery_service` | Slots unset (above); `tests/pg_boot.rs` asserts them unset. | U2.00q (#617) |

## Tests still `#[ignore]`d

| Test | Remaining blocker | Owner |
|---|---|---|
| `wire_trades.rs` `wire_trades` | `TradeService`, `Pricing` | U2.00q (#617) |
| `wire_trades.rs` `at_fr_7_a` | `TradeService`, `Pricing` | U2.00q (#617) |
| `wire_trades.rs` `at_fr_10_a` | `TradeService`, `Pricing` | U2.00q (#617) |
| `wire_trades.rs` `at_fr_105_a` | `TradeService`, `Pricing` | U2.00q (#617) |
| `wire_trades.rs` `wire_trades_parties_smoke` | `TradeService`, `Pricing` | U2.00q (#617) |
| `wire_stock_alloc.rs` `wire_stock_alloc` | `StockService` (core-bin wiring), `AllocService` | `Ingest` adapter (evidence/CR-068/defects.md a), U2.00q (#617) |
| `wire_stock_alloc.rs` `at_fr_15_a` | `StockService` (core-bin wiring) | U2.00q (#617) |
| `wire_stock_alloc.rs` `at_fr_22_a` | `StockService` (core-bin wiring), `AllocService` | `Ingest` adapter (evidence/CR-068/defects.md a), U2.00q (#617) |
| `wire_stock_alloc.rs` `at_nfr_24_a` | `StockService` (core-bin wiring), `AllocService` | `Ingest` adapter (evidence/CR-068/defects.md a), U2.00q (#617) |
| `wire_stock_alloc.rs` `wire_stock_alloc_smoke` | `StockService` (core-bin wiring), `AllocService` | `Ingest` adapter (evidence/CR-068/defects.md a), U2.00q (#617) |
| `wire_docs.rs` `wire_docs` | `DoService`, `VaultDelivery` (core-bin wiring), `DeliveryService` | U2.00q (#617) |
| `wire_docs.rs` `AT_FR_25_a` | `DoService` | U2.00q (#617) |
| `wire_docs.rs` `AT_FR_26_a` | `DoService` | U2.00q (#617) |
| `wire_docs.rs` `AT_FR_79_a` | `DoService`, `DeliveryService` | U2.00q (#617) |
| `wire_docs.rs` `AT_FR_99_a` | `DoService` | U2.00q (#617) |
| `wire_docs.rs` `AT_FR_100_a` | M04 DO-number Settings key | evidence/U2.06/defects.md |
| `wire_docs.rs` `wire_docs_do_delivery_smoke` | `DoService`, `VaultDelivery` (core-bin wiring), `DeliveryService` | U2.00q (#617) |
| `wire_read.rs` (5 tests) | `Read` impl, `/v1/trades/{id}/events` seams, SSE event id/replay | evidence/U2.09/defects.md |
| `wire_wa.rs` (9 tests) | `AiClient` (D5, D6), `WaFlow`/`Idem`/`WaParse`/`Notify` (D1-D4), `/v1/wa/*` seams (D7), `wa_in`/poll timeout class (D8) | evidence/U2.08/defects.md |
| `wire_admin.rs` (6 tests) | `Recon`, `Asks`, `Sheet` impls; vaults route | evidence/U2.07/defects.md |
| `env_guard.rs` (1 test) | Nested cargo builds; run with `--ignored` (not a missing impl) | U2.49 |

## Routes still answering 503 `3004`

Pinned in `tests/pg_boot.rs` `STILL_3004`; the test fails if this set drifts.

| Paths (`/v1`) | Missing slot | Owner |
|---|---|---|
| `/trades`, `/trades/{id}`, `/trades/{id}/events`, `/trades/{id}/fix`, `/trades/{id}/cancel`, `/trades/{id}/side-fix`, `/trades/{id}/premium` | `TradeService`, `trade_reader`, `trade_events` | U2.00q (#617) |
| `/receipts`, `/bars/{id}`, `/bars/{id}/same-distinct` | `StockService` | U2.00q (#617) |
| `/allotments/run`, `/allotments/manual`, `/allotments/impact` | `AllocService` | `Ingest` adapter (evidence/CR-068/defects.md a), U2.00q (#617) |
| `/deliveries` | `DeliveryService` | U2.00q (#617) |
| `/dos`, `/dos/{id}/approve` | `DoService` | U2.00q (#617) |

`/wa/inbound`, `/wa/outbox`, `/wa/outbox/{id}/ack` and `/asks/{id}/answer` answer 401 (no
`bridge_auth`) before any 503; also pinned in `tests/pg_boot.rs`. `/parties*` and
`/docs/{id}/v/{n}/file` are live.

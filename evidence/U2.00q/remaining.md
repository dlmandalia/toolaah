# U2.00q remaining: what is still open in the boot path

Issue #617, follows evidence/U2.00z/remaining.md. Base origin/main 5712ef4b (round 4: CR-085 #679,
CR-086 #699 and CR-087 #700 merged, Ruling-1213; round 3: CR-082 merged, ruling-1030; CR-070 merged
as 90a18638, ruling-0108 option (a)). Each row is either **done** or carries `owner:` and an issue
number. A CR that has not been filed is named "new CR (not filed)" with the issue it is escalated on.

**Any open item below blocks G7.** The full DB boot e2e (`tests/e2e/main.rs` `e2e_boot_flow`) is
**green** in round 4: steps 1-4 pass over HTTP (step 3 presents the authority letter and a matching
collector, ADR-026 / CR-086), every row check passes (including the DO's `do_collector` row and the
CR-082 invoice stamp), the extra-billed leg returns CR-069's `EXTRA_BILLING_CLOSED` through the
wired slot with the CR-085 `Units` snapshot, and the 3004 sweep matches its pinned list. Nothing is
ignored, pinned or seeded around (spec requirement 9).

## Port slots in the boot path (with the `PgDb` handle, `PgConnector`)

| Slot | State | Owner |
|---|---|---|
| `StockService` (M10) | done: CR-067 `LazyPgStockService` on the reads pool | done |
| `AllocService` (M12) | done: `PgAllocService` (same `Solver`, `ExcessLedger`, `ExactAliasMatcher`, `PassIngest`) with the CR-085 `Units` snapshot `app::start` loads (`Deps.units`, defects.md 15) | done |
| `DoService` (M16) | done: `PgDoService` with `OpenAnswer<PgAskStore>` on the `default_issuer`; e2e step 3 green (CR-082 link, CR-086 collector). Settings keys `default_issuer`, `fr60_delivery_jid` and `do.number.default_format` are not seeded by any migration (the e2e's Settings double carries them) | Settings seed: owner: M04 / M00 (evidence/U2.06/defects.md, #508 D2), defects.md 8 and 16; allotment amount placeholder: owner: Dipen via Lakshmana (CR-082 defect (b), #667), defects.md 1b |
| `DeliveryService` (M18) | done: `PgDelivery` over `PgExtraShortStore` (with the CR-085 `Units` snapshot) and `PgCarrySettleAskHook`; `handover` green; the EXTRA_BILLED leg fails closed with CR-069's fixed reason | EXTRA_BILLED leg owner: U2.61 (#591) |
| `VaultDelivery` (M17) | unset: no real `MailTransport` for the email sender | owner: CR-071 follow-up (#616), defects.md 5 |
| `TradeService` (M09) | done: `PgTradeService` over `PgTrade` with the Postgres `Idem`, set with a `PgDb` (CR-108, #709); `/trades*` still need the api seams (row 34) | done (CR-108) |
| `Idem` (M03) | done: `IdemService` over `PgClaimStore` on `idempotency_key` (0223, ADR-028), route `/v1`, set with a `PgDb` (CR-108, #709). `/wa/*` (`msg_claim`) has no Postgres store yet | done (CR-108); WA `Idem` over `msg_claim`: owner: follow-up CR (not filed; evidence/CR-108/defects.md) |
| `Pricing` (M07) | done: CR-109 `PriceCalc` (pure, set unconditionally in `wire/trades.rs`); OUTRIGHT returns `BadPricingType`, escalated in evidence/CR-109/defects.md | done |
| `Units` (M06) | snapshot loaded by `app::start` (CR-085 `PgUnits`) and passed to `AllocService` and `PgExtraShortStore`; the `Units` port slot itself stays unset (nothing in `src` or `toolaah-api` reads it) | done |
| `Ledger` (M02) | `Deps.ledger` only; prod `DepPorts` is `None` | owner: #460 (`DepPorts`); slot owner per evidence/U2.00z/defects.md D2 (#508) |
| `Recon` (M19), `Asks` (M20), `Sheet` (M27) | unset | owner: U2.07 follow-ups, evidence/U2.07/defects.md 1-3 (#508 D2) |
| `Read` (M26), `Metrics` (M35) | unset (tests use a marked `Read` mock) | owner: evidence/U2.09/defects.md 1-2 (#508 D2) |
| `WaFlow` (M24), `WaParse` (M23), `Notify` (M22), `AiAdapter` | unset | owner: evidence/U2.08/defects.md D1-D6 (#508 D2) |
| `Ingest` (M28) slot | unset (`PassIngest` is passed to `AllocService` only) | owner: evidence/U2.02/defects.md 6 (#508 D2) |
| `NoteService`, `SettleService` (M38) | unset | owner: evidence/U2.28/defects.md (b)-(d) (#508 D2) |
| api seams `trade_reader`, `trade_events` | done: set with a `PgDb` in `wire/trades.rs` (non-`PORTS` slots); the events stream is open-only (no replay source, no not-found check, evidence/CR-115/defects.md D2) | done: CR-115 (#739) |
| `InvoiceApi` impl and `/v1/invoices` mount (the e2e seeds its invoice by SQL meanwhile) | none | owner: U2.53 follow-up (not filed; evidence/U2.53/defects.md D3, escalated on #617), defects.md 14 |
| api seams `wa_outbox`, `bridge_auth` | none | owner: evidence/U2.08/defects.md D7; #515 |
| Pool class of the U2.00z/U2.00q slots | reads pool (`PgDb` has no `writes()`) | owner: M01 toolaah-db CR (not filed; evidence/U2.00z/defects.md D1, #508) |

## Workers and scheduler jobs

| Worker / job | State | Owner |
|---|---|---|
| `outbox` (`render`, `vault_deliver`, `sheet_mirror`, `digest`, `reminder`) | done: live on `PgOutboxStore::for_kinds(PgDb::outbox(), KINDS)` (AC6 green). `render`, `vault_deliver`, `digest` and `reminder` rows fail and back off: no payload contract (evidence/U2.02/defects.md) | payload contracts: owner: evidence/U2.02/defects.md (#508 D2) |
| `reallot` | done: live on `for_kinds(.., ["reallot"])` with the wired `AllocService` (AC6 green) | done |
| `holding` | done: queue moved onto `for_kinds(.., ["holding"])` (AC6 green) | done |
| scheduler `digest` | `None`: no Postgres `DigestSource` | owner: evidence/U2.00z/defects.md D4 (#508) |
| scheduler `reminders` | `None`: no Postgres `AwaitingPremium` | owner: evidence/U2.00z/defects.md D4 (#508) |
| scheduler `asset_gc` | `None`: no owner | owner: M17/M28 per evidence/U2.02/defects.md 5 (#508 D2) |
| scheduler `recon` | runs, but the `Recon` slot is unset | owner: as `Recon` above |

## Tests

| Test | State | Owner |
|---|---|---|
| `tests/e2e/main.rs` `e2e_boot_flow` (full DB boot e2e) | done (green on Linux and Windows) | done |
| `tests/e2e/kinds.rs` AC6 | done (green) | done |
| `tests/pg_slots.rs` AC4 | done (green) | done |
| `wire_trades.rs` `wire_trades`, `at_fr_10_a`, `wire_trades_parties_smoke` | done: on the `PgConnector` full DB boot (green) | done: CR-115 (#739) |
| `wire_trades.rs` `at_fr_7_a`, `at_fr_105_a` (ignored) | the bodies the contract refuses: no `counterparty_id` (and `/v1/pending` on the `Read` mock); `legal_entity_id` on `TradeCreate` | owner: contract CR (not filed; evidence/CR-115/defects.md D4) |
| `wire_stock_alloc.rs` `at_fr_15_a`, `wire_stock_alloc_smoke` | done: on the `PgConnector` full DB boot with the CR-067 receipt body (green) | done: CR-110 (#711) |
| `wire_stock_alloc.rs` `at_fr_22_a` (ignored) | ported to the `PgConnector` boot (CR-110, #711); `PATCH /bars/{id}` refuses an allotted bar (409/2003), FR-22 | owner: evidence/CR-110/defects.md 1 |
| `wire_stock_alloc.rs` `at_nfr_24_a` (ignored) | ported to the `PgConnector` boot (CR-110, #711); a second run of an allotted bar is 422/1001, not 409/2003 | owner: evidence/CR-110/defects.md 2 |
| `wire_stock_alloc.rs` `wire_stock_alloc` (ignored) | ported to the `PgConnector` boot (CR-110, #711); same-distinct has no duplicate bar to resolve (422 `no_duplicate`), then the 2003 step of defect 2 | owner: evidence/CR-110/defects.md 4, 2 |
| `wire_docs.rs` `AT_FR_25_a`, `AT_FR_79_a` | done: on the `PgConnector` full DB boot (green) | done: CR-110 (#711) |
| `wire_docs.rs` `AT_FR_26_a`, `AT_FR_99_a` (ignored) | ported to the `PgConnector` boot (CR-110, #711); no route edits an issued DO (409/2007 on the edit) | owner: evidence/CR-110/defects.md 3 |
| `wire_docs.rs` `wire_docs`, `wire_docs_do_delivery_smoke` (ignored) | ported to the `PgConnector` boot (CR-110, #711); `VaultDelivery` unset | owner: `VaultDelivery` CR-071 follow-up (#616) |
| `wire_docs.rs` `AT_FR_100_a` (ignored) | M04 DO-number Settings key | owner: evidence/U2.06/defects.md (#508 D2) |
| `wire_read.rs` (5 ignored) | `Read` impl, `/v1/trades/{id}/events` seams, SSE event id/replay | owner: evidence/U2.09/defects.md (#508 D2) |
| `wire_wa.rs` (9 ignored) | `AiClient`, `WaFlow`/`Idem`/`WaParse`/`Notify`, `/v1/wa/*` seams, `wa_in`/poll timeout class | owner: evidence/U2.08/defects.md (#508 D2) |
| `wire_admin.rs` (6 ignored) | `Recon`, `Asks`, `Sheet` impls; vaults route | owner: evidence/U2.07/defects.md (#508 D2) |
| `env_guard.rs` (1 ignored) | nested cargo builds; run with `--ignored` (not a missing impl) | owner: U2.49 (#508 D2) |

## Paths still answering 503 `3004`

Pinned in `tests/e2e/main.rs` and `tests/pg_boot.rs` `STILL_3004`; both fail if the set drifts. The
list is empty since CR-115.

| Paths (`/v1`) | Missing slot | Owner |
|---|---|---|
| `/trades`, `/trades/{id}`, `/trades/{id}/events`, `/trades/{id}/fix`, `/trades/{id}/cancel`, `/trades/{id}/side-fix`, `/trades/{id}/premium` | done: live since CR-115 (`trade_reader`, `trade_events` set with a `PgDb`); `/trades/{id}/events` is checked apart from the sweep (`200`, `text/event-stream`, `retry: 2000`) | done: CR-115 (#739). The `/trades` claim/replay step and its replay test stay a CR-108 follow-up (not filed; evidence/CR-108/defects.md D6) |

`/receipts`, `/bars/*`, `/allotments/*`, `/deliveries`, `/dos*`, `/parties*`, `/docs/{id}/v/{n}/file`
and `/settings/{key}` are live: done. `/wa/inbound`, `/wa/outbox`, `/wa/outbox/{id}/ack` and
`/asks/{id}/answer` answer 401 (no `bridge_auth`) before any 503.

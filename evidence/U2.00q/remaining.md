# U2.00q remaining: what is still open in the boot path

Issue #617, follows evidence/U2.00z/remaining.md. Base origin/main fac604f2 (round 3: CR-082
merged, ruling-1030; CR-070 merged as 90a18638, ruling-0108 option (a)). Each row is either **done** or carries `owner:` and an issue
number. A CR that has not been filed is named "new CR (not filed)" with the issue it is escalated on.

**Any open item below blocks G7.** In particular the full DB boot e2e (`tests/e2e/main.rs`
`e2e_boot_flow`) is **red**: steps 1, 2 and 4 pass for real. Step 3 (`POST /v1/dos`) now links
its invoice through CR-082 (`invoice_unlinked` is gone; rules 6-8 pass) and answers
`422 BLOCKED_DO collector_mismatch` (rule 9, no collector on main), and the extra-billed leg answers
`NOT_FOUND` solely for lack of an M06 `Units` loader (defects.md 1, 1b, 2). The assertions are
unchanged; nothing is ignored, pinned or seeded around (spec requirement 9). Ruling-1030: this PR
stays open until the e2e is green.

## Port slots in the boot path (with the `PgDb` handle, `PgConnector`)

| Slot | State | Owner |
|---|---|---|
| `StockService` (M10) | done: CR-067 `LazyPgStockService` on the reads pool | done |
| `AllocService` (M12) | done: `PgAllocService` (same `Solver`, `ExcessLedger`, `ExactAliasMatcher`, `PassIngest`), with an **empty** `CommodityUnits`, so `impact` and `path_b` fail closed `NOT_FOUND` | `Units` loader: owner: new CR M06 Units snapshot loader (not filed; escalated on #617), defects.md 2 |
| `DoService` (M16) | done: `PgDoService` with `OpenAnswer<PgAskStore>` on the `default_issuer`; the CR-082 invoice link resolves, then `checks` fails `collector_mismatch` (rule 9) for every DO | collector contract: owner: M00 CR (U2.00f defect (c); not filed; escalated on #617), defects.md 1; allotment amount for rule 8: owner: Dipen via Lakshmana (CR-082 defect (b), #667), defects.md 1b |
| `DeliveryService` (M18) | done: `PgDelivery` over `PgExtraShortStore` and `PgCarrySettleAskHook`; `handover` green; every `extra_short` fails closed `NOT_FOUND` (empty `Units`) | owner: new CR M06 Units snapshot loader (not filed; escalated on #617), defects.md 2; EXTRA_BILLED leg owner: U2.61 (#591) |
| `VaultDelivery` (M17) | unset: no real `MailTransport` for the email sender | owner: CR-071 follow-up (#616), defects.md 5 |
| `TradeService` (M09) | unset: no Postgres `ClaimStore` for `Idem` (the in-memory `MemStore` is never the prod `Idem`) | owner: new CR M03 Postgres `ClaimStore` (not filed; escalated on #617), defects.md 3 |
| `Idem` (M03) | unset, as `TradeService` | owner: new CR M03 Postgres `ClaimStore` (not filed; escalated on #617) |
| `Pricing` (M07) | unset: M07 exports no impl | owner: new CR M07 `Pricing` impl (not filed; escalated on #617), defects.md 4 |
| `Units` (M06) | unset as a slot; core-bin builds an empty snapshot for `AllocService` and `PgExtraShortStore` | owner: new CR M06 Units snapshot loader (not filed; escalated on #617) |
| `Ledger` (M02) | `Deps.ledger` only; prod `DepPorts` is `None` | owner: #460 (`DepPorts`); slot owner per evidence/U2.00z/defects.md D2 (#508) |
| `Recon` (M19), `Asks` (M20), `Sheet` (M27) | unset | owner: U2.07 follow-ups, evidence/U2.07/defects.md 1-3 (#508 D2) |
| `Read` (M26), `Metrics` (M35) | unset (tests use a marked `Read` mock) | owner: evidence/U2.09/defects.md 1-2 (#508 D2) |
| `WaFlow` (M24), `WaParse` (M23), `Notify` (M22), `AiAdapter` | unset | owner: evidence/U2.08/defects.md D1-D6 (#508 D2) |
| `Ingest` (M28) slot | unset (`PassIngest` is passed to `AllocService` only) | owner: evidence/U2.02/defects.md 6 (#508 D2) |
| `NoteService`, `SettleService` (M38) | unset | owner: evidence/U2.28/defects.md (b)-(d) (#508 D2) |
| api seams `trade_reader`, `trade_events` | none | owner: with `TradeService`, new CR (not filed; escalated on #617); evidence/U2.09/defects.md 3 |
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
| `tests/e2e/main.rs` `e2e_boot_flow` (full DB boot e2e) | **red**: step 3 `BLOCKED_DO collector_mismatch` (and its DO row and invoice-stamp checks), extra-billed leg `NOT_FOUND`; steps 1, 2, 4, the other row checks and the 3004 sweep pass | owner: M00 collector CR (U2.00f defect (c); not filed; escalated on #617); new CR M06 Units snapshot loader (not filed; escalated on #617; draft in defects.md) |
| `tests/e2e/kinds.rs` AC6 | done (green) | done |
| `tests/pg_slots.rs` AC4 | done (green) | done |
| `wire_trades.rs` `wire_trades`, `at_fr_7_a`, `at_fr_10_a`, `at_fr_105_a`, `wire_trades_parties_smoke` (ignored) | `TradeService`, `Pricing` | owner: new CRs M03 `ClaimStore` and M07 `Pricing` (not filed; escalated on #617) |
| `wire_stock_alloc.rs` `wire_stock_alloc`, `at_fr_15_a`, `at_fr_22_a`, `at_nfr_24_a`, `wire_stock_alloc_smoke` (ignored) | `FakeConnector` boot (no `PgDb`), pre-CR-067 receipt body | owner: new CR, port to the `PgConnector` boot (not filed; escalated on #617), defects.md 12 |
| `wire_docs.rs` `wire_docs`, `AT_FR_25_a`, `AT_FR_26_a`, `AT_FR_79_a`, `AT_FR_99_a`, `wire_docs_do_delivery_smoke` (ignored) | `FakeConnector` boot (no `PgDb`); `VaultDelivery` for `wire_docs` and the smoke | owner: new CR, port to the `PgConnector` boot (not filed; escalated on #617); `VaultDelivery` CR-071 follow-up (#616) |
| `wire_docs.rs` `AT_FR_100_a` (ignored) | M04 DO-number Settings key | owner: evidence/U2.06/defects.md (#508 D2) |
| `wire_read.rs` (5 ignored) | `Read` impl, `/v1/trades/{id}/events` seams, SSE event id/replay | owner: evidence/U2.09/defects.md (#508 D2) |
| `wire_wa.rs` (9 ignored) | `AiClient`, `WaFlow`/`Idem`/`WaParse`/`Notify`, `/v1/wa/*` seams, `wa_in`/poll timeout class | owner: evidence/U2.08/defects.md (#508 D2) |
| `wire_admin.rs` (6 ignored) | `Recon`, `Asks`, `Sheet` impls; vaults route | owner: evidence/U2.07/defects.md (#508 D2) |
| `env_guard.rs` (1 ignored) | nested cargo builds; run with `--ignored` (not a missing impl) | owner: U2.49 (#508 D2) |

## Paths still answering 503 `3004`

Pinned in `tests/e2e/main.rs` and `tests/pg_boot.rs` `STILL_3004`; both fail if the set drifts.

| Paths (`/v1`) | Missing slot | Owner |
|---|---|---|
| `/trades`, `/trades/{id}`, `/trades/{id}/events`, `/trades/{id}/fix`, `/trades/{id}/cancel`, `/trades/{id}/side-fix`, `/trades/{id}/premium` | `TradeService`, `trade_reader`, `trade_events` | owner: new CR M03 Postgres `ClaimStore` and the trades seams (not filed; escalated on #617) |

`/receipts`, `/bars/*`, `/allotments/*`, `/deliveries`, `/dos*`, `/parties*`, `/docs/{id}/v/{n}/file`
and `/settings/{key}` are live: done. `/wa/inbound`, `/wa/outbox`, `/wa/outbox/{id}/ack` and
`/asks/{id}/answer` answer 401 (no `bridge_auth`) before any 503.

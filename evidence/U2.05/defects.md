# U2.05 defects: ports left unset under Requirement 4

Ruling (feedback-1, Lakshmana for Dipen, 04-12 13:45 IST): wire every real impl that exists, skip
the setter for the rest, and `#[ignore]` each test that needs an unmerged impl or an unmounted
route. AC 2/5/6/8 are amended to that set.

`wire/stock_alloc.rs` sets only `AllocEngine` (`toolaah_alloc_engine::solve::Solver`). The ports and
routes below are not available on this base (b3ba9b8). Each one stays unset: a mock in test mode,
exit 4 in prod (02-w2-core-bin §1 step 7). U2.05 must not edit the files that would fix them (spec
"Out of scope").

| # | Port / route | What is missing | Owner | Tests ignored |
|---|---|---|---|---|
| 1 | `StockService` (M10) | `toolaah-stock` has `ReceiptService<S: ReceiptStore>` and `DupBarService<S>` but no `impl StockService for` and no Db-backed `ReceiptStore` buildable from `Deps`. | U2.00 (wave integrator) | `wire_stock_alloc`, `at_fr_15_a`, `at_fr_22_a`, `at_nfr_24_a`, `wire_stock_alloc_smoke` |
| 2 | `AllocService` (M12) | `toolaah-alloc` has `Committer<S: CommitStore>`, `PathBService`, `FutureGate`, `Reallot` but no `impl AllocService for` and no Db-backed store. When it lands, it must take the same `Arc<Solver>` that is set as `AllocEngine` (Requirement 2). | U2.00 | `wire_stock_alloc`, `at_fr_22_a`, `at_nfr_24_a`, `wire_stock_alloc_smoke` |
| 3 | `ExcessLedger` (M13) | `ExcessLedgerService<S: ExcessStore>` implements the port, but the only `ExcessStore` impls are test fakes in `crates/toolaah-excess/tests/`. No Db-backed store is buildable from `Deps`. | U2.00 | none directly (used by AllocService) |
| 4 | Routes `/v1/receipts`, `/v1/bars/{id}/same-distinct`, `/v1/allotments/run`, `/v1/allotments/manual` | `toolaah_api::router::router` merges only `read::routes()` and `settings::routes()`; `routes/stock.rs` and `routes/alloc.rs` are not mounted, and `edge::AppState` has no stock/alloc port slots. All return 404 today (red.log). | CR-045 (#470) | `wire_stock_alloc`, `at_fr_15_a`, `at_fr_22_a`, `at_nfr_24_a`, `wire_stock_alloc_smoke` |
| 5 | Routes `PATCH /v1/bars/{id}`, `GET /v1/allotments/impact` | Not defined in `toolaah-api` at all. | CR-045 (#470) | `wire_stock_alloc`, `at_fr_22_a`, `wire_stock_alloc_smoke` |
| 6 | Path B xlsx fixture | No allotment xlsx fixture exists outside the protected `tests/**` tree; `wire_stock_alloc` posts an empty zip as a placeholder for `POST /v1/allotments/manual`. | U2.00 (when un-ignoring) | `wire_stock_alloc` |
| 7 | Receipt declared weight on the wire | `paths/stock.yaml` bar items carry only `bar_no` and `weight`; the M10 tolerance check is on declared minus received. The ignored tests send a `declared` Qty next to `weight`. | M00 contracts / U2.00 (check against the final DTO) | `wire_stock_alloc`, `at_fr_15_a`, `at_fr_22_a`, `at_nfr_24_a`, `wire_stock_alloc_smoke` |
| 8 | DB-backed app in tests | `tests/common` `test_db` gives a schema but `startup()` connects through `FakeConnector` with `MockDb`; there is no hook to run the app on the test DB (needed for AT-NFR-24-a's `allocation_bar_live_uq`). | U2.00 (test harness) | `at_nfr_24_a`, `at_fr_22_a` |

## Notes

- The ignored tests carry `#[ignore = "D: ..."]` naming the missing impl or route. They were seen
  failing with 404 (red.log). Once the items above land, run them with
  `cargo nextest run -p toolaah-core-bin --test wire_stock_alloc --run-ignored all`.
- `wire_stock_alloc_sets_alloc_engine` and `wire_all_sets_alloc_engine` run now. They show the
  `AllocEngine` slot is the real M11 `Solver` (GC-04a gives the FIFO least-excess plan) both from
  `wire::stock_alloc::wire` alone and from the app built through `wire_all`, and that the other
  three ports stay unset. Shapes stay at or under 100 bars until CR-044 (#469) raises the ceiling.

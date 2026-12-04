# U2.04 defects: ports left unset under Requirement 4

Ruling: feedback-1 (Lakshmana for Dipen, 2026-12-04 13:45 IST; 02-shared-files §5.2, 02-w2-wiring §1).
`wire/trades.rs` sets the two port impls that exist on this base (b3ba9b8): `AliasMatcher` =
`toolaah_party::numbers_alias::ExactAliasMatcher` and `Tax` = `toolaah_tax::tax::TaxCalc`. The
ports and routes below are not on main. Each stays unset: a mock in test mode, exit 4 in prod
(02-w2-core-bin §1 step 7). U2.04 must not edit the files that would fix them (spec "Out of scope").

| # | Port / route | What is missing | Owner | Tests ignored |
|---|---|---|---|---|
| 1 | `TradeService` (M09) | No `impl TradeService` in `toolaah-trade`; `create`, `fix_cancel` and `total_more` say the impl and its Db-backed store live with the wave integrator. | U2.00 (wave integrator) | `wire_trades`, `at_fr_7_a`, `at_fr_10_a`, `at_fr_105_a`, `wire_trades_parties_smoke` |
| 2 | `PartyService` (M05) | No `impl PartyService` in `toolaah-party`; `party_service/mod.rs` says the Postgres store and the impl live with the wave integrator. | U2.00 | `wire_trades`, `at_fr_10_a`, `at_fr_74_a`, `at_fr_105_a`, `wire_trades_parties_smoke` |
| 3 | `Pricing` (M07) | No `impl Pricing` in `toolaah-pricing` (`round_inr` refers to "the single `impl Pricing`", not yet written). | U2.00 | `wire_trades`, `at_fr_7_a`, `at_fr_10_a`, `at_fr_105_a`, `wire_trades_parties_smoke` |
| 4 | Routes `/v1/trades*`, `/v1/parties*` | `toolaah_api::router::router` mounts only `read::routes()` and `settings::routes()`, and `edge::AppState` has no TradeService/PartyService slot; `app::api_state` passes none. All these routes return 404 today. | CR-045 (#470) | every ignored test above |
| 5 | `AliasMatcher` snapshot | `ExactAliasMatcher` is built once from `(alias, party)` pairs. Wiring does no I/O, so it starts empty and matches nothing. Loading `party_alias` and rebuilding the matcher on a new alias is not a wiring job. | U2.00 (with the PartyService store) | none |
| 6 | AT-FR-7-a request shape | `TradeCreate` in `core-v1.yaml` requires `counterparty_id`, so "no counterparty" cannot be sent as written. The test sends the body without it and expects 201 + INCOMPLETE per FR-7. | M00 contracts | `at_fr_7_a` |
| 7 | AT-FR-105-a request shape | `TradeCreate` has no field to pick a party GST company. The test sends `legal_entity_id` as the pick; the field name must be checked when the contract adds it. | M00 contracts | `at_fr_105_a` |

## Notes

- The ignored tests carry `#[ignore = "needs impl ... (U2.00) and route mount (CR-045 #470), ..."]`.
  They were seen failing (red.log). Once rows 1 to 4 land, run them with
  `cargo nextest run -p toolaah-core-bin --test wire_trades --run-ignored all`.
- The ignored tests run against the `tests/common` harness, whose connector hands out a `MockDb`. A
  Db-backed connector for the DB test setup is U2.01's (`tests/common/mod.rs`) and must exist
  before they can pass.
- These run now: `wire_trades_sets_merged_impls` (the real `ExactAliasMatcher` and `TaxCalc` are in
  their slots; TradeService, PartyService and Pricing are unset), `wire_trades_in_wire_all` (the
  started app holds both via `wire_all`), and `wire_trades_error_map` (each U2.04 row code renders
  with its 00-error-codes status and `code_num` through `toolaah_api::edge::Problem`).

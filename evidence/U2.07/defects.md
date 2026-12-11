# U2.07 defects: ports left unset under Requirement 4

`wire/admin.rs` sets only `Settings`. The ports and routes below are not available to core-bin on
this base (b4adc7e). Each one stays unset: a mock in test mode, exit 4 in prod (02-w2-core-bin §1
step 7). U2.07 must not edit the files that would fix them (spec "Out of scope").

| # | Port / route | What is missing | Owner | Tests ignored |
|---|---|---|---|---|
| 1 | `Recon` (M19) | `toolaah-recon` is not in `crates/toolaah-core-bin/Cargo.toml`. It also exports no type that implements `toolaah_ports::Recon`: it has only the generic `eod::Eod<R: UploadReader, S: DayStore>` and `nightly::Nightly<S: NightlyStore>` with no DB-backed reader or store and no `XImpl::new(deps...)` constructor (02-w2-wiring §1). | W1 M19 crate owner (port impl over `Deps.db`), plus an M00 CR for the core-bin dependency | `wire_admin`, `at_fr_28_a`, `wire_recon_asks_settings_vaults_smoke` |
| 2 | `Asks` (M20) | `toolaah-asks` is not a core-bin dependency and exports no `toolaah_ports::Asks` impl: it has only `open_answer::OpenAnswer<S: AskStore>` with no DB-backed `AskStore`. | W1 M20 crate owner, plus an M00 CR for the core-bin dependency | `wire_admin`, `at_fr_5_a`, `at_fr_96_a`, `wire_recon_asks_settings_vaults_smoke` |
| 3 | `Sheet` (M27) | `toolaah-sheet` is not a core-bin dependency and exports no `toolaah_ports::Sheet` impl: it has only `mirror::Mirror<S>`, `import::HistoryImport<S, St>`, `rollback::Rollback<C, S>` and `shadow_diff` over seam traits. | W1 M27 crate owner, plus an M00 CR for the core-bin dependency | `wire_recon_asks_settings_vaults_smoke` |
| 4 | Routes `/v1/recon/eod`, `/v1/asks/{id}/answer`, `/v1/vaults`, `/v1/issuers`, `/v1/templates` | `toolaah_api::router::router` mounts only `read::routes()` and `settings::routes()`, and `edge::AppState` carries only `Read`, `Settings`, `Db` and `Clock`. `routes/asks.rs` has its own `AsksState` and is not merged into the router. No recon, vaults, issuers or templates route exists. All five return 404 today. | W1 M25 (`toolaah-api` router and `AppState`), plus U2.01 (`app::api_state` passes the port slots to the api) | `wire_admin`, `at_fr_28_a`, `at_fr_5_a`, `at_fr_96_a`, `at_fr_122_a`, `wire_recon_asks_settings_vaults_smoke` |
| 5 | Vault list with template and method (FR-122) | `toolaah-vault` has no port impl behind a `/v1/vaults` route, and `paths/vaults.yaml` has no template or delivery-method fields ("Delivery method fields are not on the wire yet (open with Dipen)"). | M00 contracts (vaults.yaml), W1 M17 crate owner, U2.06 for the `VaultDelivery`/`TemplateStore` wiring | `at_fr_122_a` |
| 6 | `Deps.settings` in prod | `Settings` is wired from `Deps.settings`. Prod passes `deps: None` and exits 4 until a core-bin `Cargo.toml` CR adds `toolaah-settings` and `run_prod` builds `DepPorts` (evidence/U2.01/defects.md item 3). | merger / M00 CR (U2.01 follow-up) | none (tests inject `Deps.settings`) |

## Notes

- The ignored tests carry `#[ignore = "D: ..."]` naming the missing port or route. They were seen
  failing (red.log). Once the items above land, run them with
  `cargo nextest run -p toolaah-core-bin --test wire_admin --run-ignored all`.
- The request bodies for `/v1/recon/eod` and the vault template and method fields are not pinned in
  the OpenAPI contracts (`recon.yaml` says "EOD recon input, per HLD", and `vaults.yaml` has no
  template or method). When rows 1, 4 and 5 close, the ignored tests must be checked against the
  final DTOs.
- `wire_admin_settings` and `wire_admin_sets_settings_from_deps` run now. They cover the `Settings`
  part of `wire_admin`: 200 with `ETag`, PATCH with the current `If-Match`, 404/1003, 422/1001,
  428/1006 without `If-Match`, and 409/2001 with a stale `If-Match` and 0 writes. They use an
  in-test versioned `Settings` impl as `Deps.settings`, because the M04 `SettingsStore` is not a
  core-bin dependency (row 6).

# U2.00f defects: contracts missing for the M16 Postgres stores

Base: origin/main d92d023 (U2.00p merged: `sqlx` optional dep and `postgres` feature on
`toolaah-do`). Each gap below is handled fail-closed or by a documented sentinel inside
`crates/toolaah-do/src/pg/`; nothing outside the owned paths was edited.

| # | Gap | Owner |
|---|---|---|
| a | No DO-to-invoice link on main (`0206_invoice.sql`, 04-lld/09-delta-v048-data.md §1). `PgDoStore::invoice_no` returns `None` without a query and `PgDoFactsLookup::facts` returns `invoice: None`, so `DoService::pack` and `DoService::checks` return `BLOCKED_DO` (`invoice_unlinked`) on main. | CR-032 / U2.50 invoice unit |
| b | No trade-issuer column and no logistics-firm column. `TradeFacts` carries `TRADE_ISSUER_SENTINEL` (`IssuerId 0`) and `LOGISTICS_FIRM_SENTINEL` (`LogisticsFirmId 0`) for every trade, so rules 1 (`mixed_issuer`) and 3 (`mixed_logistics`) cannot fire yet. | M00 |
| c | No collector / Aadhaar-last-4 column, and no allotment amount column. `facts` returns `expected_collector: None`, `presented_collector: None` and `allotment.totals.amount = 0`. | M00 |
| d | `default_issuer` and the `do.number.format` / `do.number.default_format` keys are missing from `contracts/schemas/settings.schema.json`. The DO series reads `default_issuer` (as `toolaah-notes` does) and `DoIssuer` reads the format keys; neither is seeded or validated by M04. | M00/M04 |
| e | `do_number.n` is an `int`, so a DO number from a custom format with literal text (for example `DO-77`) cannot be stored. `PgDoStore` accepts only `<n>` and `<n>-R<k>` and returns `VALIDATION` ("DO number does not fit do_number") for anything else. | M00/M16 |
| f | `do_number` and `asset` are not in `contracts/sql/lock_order.txt` / `LOCK_ORDER`. The stores lock `do_number` after `series` (as `note_number` after `note`) and write `asset` in its own txn before the doc txn. | M00 |
| g | The seam doc comments in `crates/toolaah-do/src/issue/mod.rs`, `src/approve/{mod,store}.rs` and `src/checks/run.rs` still say the Postgres impl belongs to the wave integrator; it is now `toolaah_do::pg`. Not edited here (out of the owned paths). | U2.00z / doc-drift |
| h | U2.00p manifest: no gap found. `sqlx` (optional), `postgres = ["dep:sqlx"]` and the dev-deps `toolaah-ports` (`mock`) and `tokio` were enough; `async-trait` stays a dev-dependency, so `impl DoService` and the `Settings` newtype are written in the expanded `async_trait` form. | none |
| i | The DO series is resolved from the Settings issuer and the Clock FY at the time of each call (D-631 fallback), not from the series of the DO's existing number. A `reissue_do` in a later FY than the original issue finds no `ISSUED` row to burn in the new FY's series and returns `SERIES_CONFLICT`. Resolved once the invoice issuer link (a) gives each DO a fixed series. | M16 / CR-032 |

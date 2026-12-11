# U2.16 defects: sheet_dry_run on this base (9465127)

U2.16 must not edit `crates/toolaah-sheet/Cargo.toml`, `src/import/**` or anything else outside its
owned paths (spec "Out of scope"). The items below are handed back to the merger.

| # | What is missing | Effect in this build | Fix and owner |
|---|---|---|---|
| 1 | **Runtime deps for DB validation.** `crates/toolaah-sheet/Cargo.toml` `[dependencies]` has only `toolaah-ports` and `toolaah-types`. It lacks a Postgres driver and runtime (`sqlx` with `postgres` + `runtime-tokio`, `tokio`, both already in the workspace), the M05 crate `toolaah-party` and the M09 crate `toolaah-trade`. | There is no real `DryRunTxn`. `main` uses `Unavailable`, whose `validate` fails before any DB access: after the argument and file checks pass, the binary prints `DB validation unavailable in this build: ...` on stderr, exits 3 and writes no report (no `--out` file is made). | **CR needed** (04-lld/02-shared-files.md §1: "No `[dependencies]` change without CR"; a new dep line is batched by M00, 03-hld-waves §3.4): add `sqlx`, `tokio`, `toolaah-party`, `toolaah-trade` to `toolaah-sheet` `[dependencies]`. Then a follow-up in `sheet_dry_run.rs` implements `DryRunTxn` over them: connect with `db.url` from `--config` as `toolaah_ro`, open one transaction per batch, validate through the M05/M09 impls, always roll back, and replace `Unavailable` in `start`. |
| 2 | **Read-only DB credentials in site config.** `tests/site/primary.toml` (and `contracts/schemas/site.schema.json`) give `db.url` for `toolaah_app` and `db.password_file` for that role only. `toolaah_ro` (contracts/sql/0014) has no URL or password file key. | None yet (blocked by row 1). The real `DryRunTxn` cannot connect as `toolaah_ro` from site config alone. | M00 (site schema, CR) or a ruling that the dry run takes the role from `db.url` user override. Decide before row 1's follow-up. |
| 3 | **`toolaah_sheet::import` exposes no per-row parse or validate.** `import::parse::parse_rows` / `parse_row` are `pub(super)`. The only public entry, `HistoryImport::import`, is all-or-nothing (stops at the first bad row) and needs an `ImportStore`, which has write and commit methods the dry run must not have. | The binary reuses the public `import::SheetRow` (the map target: export columns are its field names) and `import::BATCH_MAX` (batch size). Its own parse step (`parse`, `required`, `decimal`, `is_date` in `sheet_dry_run.rs`) stays private to the binary and is minimal: required fields, `buy`/`sell`, `qty` positive with at most 4 decimals, `rate` with at most 2 decimals, `date` as `YYYY-MM-DD` with month 1-12 and day 1-31 (no month-length or leap-year check, no `row_key` duplicate check). | **To switch to `import::` when U1.68 exposes it**: a public per-row `parse_row(&SheetRow) -> Result<(Option<ImportRecord>, Option<OldExcessNote>), Error>` (U1.68 owns `src/import/**`). Then delete the binary's `parse`, `required`, `decimal` and `is_date` and map the returned `Error` to the 1001 line. |
| 4 | **Map step.** The import module has no public CSV or export reader (`SheetSource` is a trait with no impl). | The binary's record reader (`read_record`, RFC 4180) and header mapping (`layout`, `classify`) stay private to the binary. | **To switch to `import::` when U1.68 exposes it** (an export reader yielding `SheetRow`s). |

## Notes

- Duplicate booking refs: the import reports them as 1001 (`booking_ref duplicate in this import`);
  the dry run reports the second occurrence as 2002 DUPLICATE_HELD, as the spec requires (LLD
  02-w2-ops §1 names 2002). Keep 2002 when switching to `import::` for row 3.
- The M27 budget (20 s / 90 s / 180 s for 20k rows, 32 MB) cannot be measured until row 1 lands:
  today the 20k-row run stops at the first batch with exit 3. The logs record the timing and peak
  RSS of that run. The pipeline reads the export one record at a time and holds at most one batch
  of `BATCH_MAX` rows, reusing its buffers. Each record is capped at `MAX_RECORD_BYTES` (4096 raw
  bytes), and an oversized record ends the run with exit 2.

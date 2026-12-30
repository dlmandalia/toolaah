# Real-data import and reconciliation (read-only)

> DRAFT for the docs owner (Valmiki) to put into final wording. Written for U4.01; U4.02 runs it
> on the production PC after G8. U4.01 itself never reads the live sheet or the production
> database and imports no real data.

## Rules

- The live sheet is only read: export it, never edit it. Do not touch row 107 or the FAIL rows.
- First a dry run that writes nothing to the database, then the import, then a reconcile.
- Keep every export and report inside the install folder's `data\import` folder.
- The input files are CSV exports only. `sheet_import` never opens a live Google Sheet or Excel
  file.

## The importer

`sheet_import` (crate `toolaah-sheet`, built with `--features postgres`) loads parties,
contacts, vault rows and bookings in one database transaction:

```
sheet_import --config <site.toml> [--parties <csv>] [--contacts <csv>] [--vaults <csv>]
             [--bookings <csv>] --report <path prefix> [--apply [--confirm-prod]]
```

- At least one input file is needed. A repeated or unknown flag, a missing value, or
  `--confirm-prod` without `--apply` is a usage error.
- Without `--apply` it is a dry run: every row is checked and imported inside the transaction, the
  reconciliation runs, and then the transaction is rolled back. Nothing is written.
- With `--apply` the transaction commits only when no row is rejected and every count and kg
  total reconciles. Otherwise nothing is committed.
- `--confirm-prod`: an `--apply` on a `site.toml` whose `site` is anything other than `test` exits
  2 with nothing written unless `--confirm-prod` is also given. Only the operator adds it; the
  wrappers never do.
- `--report P` writes `P.md` and `P.json` on every run that reaches the database, dry runs and
  failed runs included.
- The database password comes only from the file `db.password_file` in `site.toml`. The tool
  reads no environment variable, and no output holds the password.

Wrappers, run from the repository root (they pass the arguments through unchanged and have no
default config):

| Script | Runs |
|---|---|
| `ops/sheet/dry-run.sh`, `ops\sheet\dry-run.ps1` | `sheet_import` without `--apply`; an `--apply` argument exits 2 |
| `ops/sheet/import.sh`, `ops\sheet\import.ps1` | `sheet_import --apply`; `--confirm-prod` only when the operator gives it |

Exit codes:

| Code | Meaning |
|---|---|
| 0 | Clean run: a dry run with no rejected rows and matching totals, or an apply that committed. |
| 2 | Usage, config, password-file or input I/O error, or a production apply without `--confirm-prod`. |
| 3 | Database unreachable, or a database error. |
| 4 | One or more rows rejected. Nothing was committed. |
| 5 | A reconciliation mismatch. Nothing was committed. |

## Input files

Every file is CSV (RFC 4180, UTF-8, a BOM is fine, at most 4096 bytes per record). Columns are
found by their header name, in any order; cells are trimmed. A row with the wrong number of cells,
or a row key repeated in one file, is rejected. Every rejected row is listed in the report with
its file, row key, field, error code and rule.

**`parties.csv`**: `party_code,display_name,legal_entity,gstin,role,aliases,tds_rate_bp`

- `party_code`, `display_name`, `legal_entity` and `gstin` are required; codes and GSTINs are
  never invented. `role` is `client` or `supplier`. `aliases` is `|`-separated. `tds_rate_bp` is
  blank (10) or a non-negative whole number.
- A legal entity is found by its exact name and reused when it has the same GSTIN; otherwise it is
  created. The same name with another GSTIN (in the database or in two rows) rejects the row.
- A `party_code` already in the database, or an alias owned by another party, rejects the row.
  Nothing is merged. The row key is `party_code`.

**`contacts.csv`**: `party_code,number,nickname`

- `party_code` is a party from this run or already in the database. `number` is stored in the
  FR-74 normalized form (8 to 15 digits). A blank `nickname` is stored as NULL.
- The row key is `<party_code>|<normalized number>`. The send switch is never written, so every
  party stays OFF.

**`vaults.csv`**: `name,delivery_method,active`

- `name` is required. `delivery_method` is `email`, `whatsapp`, `manual` or blank. `active` is
  `true`, `false` or blank (`true`). The row key is `name`. Vault templates are not imported.

**Bookings**: the history tab export,
`row_key,booking_ref,legal_entity,party,commodity,side,qty,rate,date,old_excess`

- `booking_ref` is the sheet booking serial: a positive whole number. It becomes the trade serial.
- `rate` is the booked net rate in rupees (at most 2 decimals). A blank rate imports an INCOMPLETE
  trade with no price.
- `party` is matched by alias, else by display name, and must belong to the row's `legal_entity`.
  `commodity` is matched by code or name in any case. `qty` is in the commodity's base unit (at
  most 4 decimals), and `date` is `YYYY-MM-DD`.
- A trade with the same serial, commodity and side already in the database rejects the row.
- A non-empty `old_excess` becomes an old-excess note (FR-87) with no quantity or money effect. A
  note-only row has a blank `booking_ref`.
- `import\fixture-export.csv` in this package is a made-up example of the format; it holds no
  real data.

## Steps

1. Export the history tab of the live sheet to CSV in the bookings format above, and write
   `parties.csv`, `contacts.csv` and `vaults.csv`. Save them as
   `data\import\<name>-<YYYY-MM-DD>.csv`.
2. Dry run: `ops\sheet\dry-run.ps1 --config site.toml --parties <parties> --contacts <contacts>
   --vaults <vaults> --bookings <export> --report data\import\dry-run-<YYYY-MM-DD>`. It must exit
   0. Every rejected row in the report is fixed in the export (not in the live sheet) before going
   on.
3. Import: `ops\sheet\import.ps1` with the same files and
   `--report data\import\import-<YYYY-MM-DD>` (plus `--confirm-prod` on the production PC). The
   import is all or nothing; exit 0 means it committed.
4. Reconcile: read the import report. It lists, for parties, contacts, vaults, bookings and
   old-excess notes, the source rows, rows created, rows skipped and the rows in the database, and
   for bookings the source and database rows and kg per commodity and per party and commodity (kg
   with 11 decimal places). Every figure must match; a mismatch exits 5 and commits nothing.
   Compare the totals with the sheet's totals for the same rows and write each difference and its
   reason in the reconcile note.
5. Re-run: running the import again on the same files commits nothing new. Each imported row is
   keyed by its row key and a hash of its content: an unchanged row is skipped, and a changed row
   with the same key is rejected (exit 4).
6. Keep the export, the input files, the reports and the reconcile note in `data\import`;
   `backup.ps1` saves them with the rest of `data`.

## Open points for U4.02

- `sheet_import` is not yet in the Windows zip: adding it to `packaging/manifest.txt` and the
  package build is a follow-up. Until then run it from a source checkout with the wrappers above.

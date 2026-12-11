# Real-data import and reconciliation (read-only)

> DRAFT for the docs owner (Valmiki) to put into final wording. Written for U4.01; U4.02 runs it
> on the production PC after G8. U4.01 itself never reads the live sheet or the production
> database and imports no real data.

## Rules

- The live sheet is only read: export it, never edit it. Do not touch row 107 or the FAIL rows.
- First a dry run that writes nothing to the database, then the import, then a reconcile.
- Keep every export and report inside the install folder's `data\import` folder.

## Steps

1. Export the history tab of the live sheet to CSV with these columns, in this order:
   `row_key,booking_ref,legal_entity,party,commodity,side,qty,rate,date,old_excess`.
   `import\fixture-export.csv` in this package is a made-up example of the format; it holds no
   real data.
2. Save the export as `data\import\export-<YYYY-MM-DD>.csv`.
3. Dry run: run the sheet dry-run tool (`sheet_dry_run --config site.toml --input <export>
   --out data\import\dry-run-<YYYY-MM-DD>.csv`). It checks every row and writes only the
   report. Every rejected row in the report is fixed in the export (not in the live sheet) or
   written down as accepted, before going on.
4. Import: run the import with the same export once the dry-run report is clean or every line in
   it is accepted. The import is all or nothing.
5. Reconcile: compare toolaah's totals per party and per commodity with the sheet's totals for
   the same rows. Write each difference and its reason in the reconcile note.
6. Keep the export, the dry-run report and the reconcile note in `data\import`; `backup.ps1`
   saves them with the rest of `data`.

## Open points for U4.02

- On this base the dry-run tool reports that database validation is unavailable (exit 3), and
  the import is not yet a command in the package. U4.02 needs both before step 3.

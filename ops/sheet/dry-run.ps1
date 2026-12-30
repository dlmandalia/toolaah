# M27 sheet import dry run (CR-208; packaging/IMPORT.md). Runs sheet_import without --apply: the
# whole import and its reconciliation run in one transaction that is then rolled back, so nothing
# is written to the database. The report is <prefix>.md and <prefix>.json.
#   pwsh -File ops\sheet\dry-run.ps1 --config <site.toml> [--parties <csv>] [--contacts <csv>]
#     [--vaults <csv>] [--bookings <csv>] --report <path prefix>
# Arguments pass through unchanged; there is no default config. An --apply argument is refused
# with exit 2 (use ops\sheet\import.ps1). Exits with the binary's code: 0 clean, 2 usage, config,
# password-file or input error, 3 database error, 4 rows rejected, 5 reconciliation mismatch.
$ErrorActionPreference = 'Stop'
if ($args -contains '--apply') {
    [Console]::Error.WriteLine('dry-run.ps1: --apply is not allowed here; use ops\sheet\import.ps1')
    exit 2
}
Set-Location (Join-Path $PSScriptRoot '..\..')
cargo run -p toolaah-sheet --features postgres --bin sheet_import -- @args
exit $LASTEXITCODE

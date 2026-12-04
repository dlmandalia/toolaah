# M27 sheet import dry run (U2.16; 04-lld/02-w2-ops.md §1). Read-only: no DB writes.
#   pwsh -File ops\sheet\dry-run.ps1 --config <site toml> --input <export csv> [--out <report csv>]
# With no arguments it passes --config tests\site\primary.toml. Exits with the
# binary's code: 0 run complete, 2 usage or I/O error, 3 DB validation unavailable.
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..\..')
$pass = $args
if ($pass.Count -eq 0) {
    $pass = @('--config', 'tests\site\primary.toml')
}
cargo run -p toolaah-sheet --bin sheet_dry_run -- @pass
exit $LASTEXITCODE

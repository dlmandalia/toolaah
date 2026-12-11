# U4.01 new-secrets.ps1 (toolaah Windows package). Writes any missing generated secret (random,
# owner-only); never overwrites one.
#   powershell -NoProfile -ExecutionPolicy Bypass -File new-secrets.ps1 <options>   (options: see the usage line)
# All logic is in common.ps1.
. (Join-Path $PSScriptRoot 'common.ps1')
exit (Invoke-ToolaahEntry 'new-secrets' $args $PSScriptRoot $PSCommandPath)

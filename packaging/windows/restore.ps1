# U4.01 restore.ps1 (toolaah Windows package). Puts site.toml and data back from a backup zip; the
# service must be stopped first.
#   powershell -NoProfile -ExecutionPolicy Bypass -File restore.ps1 <options>   (options: see the usage line)
# All logic is in common.ps1.
. (Join-Path $PSScriptRoot 'common.ps1')
exit (Invoke-ToolaahEntry 'restore' $args $PSScriptRoot $PSCommandPath)

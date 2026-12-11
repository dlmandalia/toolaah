# U4.01 backup.ps1 (toolaah Windows package). Copies site.toml and data of this install into backups
# as a zip with a .sha256. Never secrets.
#   powershell -NoProfile -ExecutionPolicy Bypass -File backup.ps1 <options>   (options: see the usage line)
# All logic is in common.ps1.
. (Join-Path $PSScriptRoot 'common.ps1')
exit (Invoke-ToolaahEntry 'backup' $args $PSScriptRoot $PSCommandPath)

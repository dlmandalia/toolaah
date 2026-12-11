# U4.01 uninstall.ps1 (toolaah Windows package). Stops and deletes the service and removes the
# program files. Keeps data, backups and secrets unless --purge-data is typed in full.
#   powershell -NoProfile -ExecutionPolicy Bypass -File uninstall.ps1 <options>   (options: see the usage line)
# All logic is in common.ps1.
. (Join-Path $PSScriptRoot 'common.ps1')
exit (Invoke-ToolaahEntry 'uninstall' $args $PSScriptRoot $PSCommandPath)

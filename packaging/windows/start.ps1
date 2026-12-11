# U4.01 start.ps1 (toolaah Windows package). Starts the toolaah Windows service of an install.
#   powershell -NoProfile -ExecutionPolicy Bypass -File start.ps1 <options>   (options: see the usage line)
# All logic is in common.ps1.
. (Join-Path $PSScriptRoot 'common.ps1')
exit (Invoke-ToolaahEntry 'start' $args $PSScriptRoot $PSCommandPath)

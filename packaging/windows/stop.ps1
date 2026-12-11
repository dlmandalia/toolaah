# U4.01 stop.ps1 (toolaah Windows package). Stops the toolaah Windows service of an install. Data
# stays.
#   powershell -NoProfile -ExecutionPolicy Bypass -File stop.ps1 <options>   (options: see the usage line)
# All logic is in common.ps1.
. (Join-Path $PSScriptRoot 'common.ps1')
exit (Invoke-ToolaahEntry 'stop' $args $PSScriptRoot $PSCommandPath)

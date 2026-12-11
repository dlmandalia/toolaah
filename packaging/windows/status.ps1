# U4.01 status.ps1 (toolaah Windows package). Shows the service state and the /v1/readyz answer;
# exit 0 only when running and ready.
#   powershell -NoProfile -ExecutionPolicy Bypass -File status.ps1 <options>   (options: see the usage line)
# All logic is in common.ps1.
. (Join-Path $PSScriptRoot 'common.ps1')
exit (Invoke-ToolaahEntry 'status' $args $PSScriptRoot $PSCommandPath)

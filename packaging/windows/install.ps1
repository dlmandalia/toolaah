# U4.01 install.ps1 (toolaah Windows package). Checks the host (preflight), copies the package into
# the install dir, writes site.toml and the generated secrets, and registers the native Windows
# service. Needs an elevated PowerShell except with --dry-run; it never asks for elevation itself.
#   powershell -NoProfile -ExecutionPolicy Bypass -File install.ps1 <options>   (options: see the usage line)
# All logic is in common.ps1.
. (Join-Path $PSScriptRoot 'common.ps1')
exit (Invoke-ToolaahEntry 'install' $args $PSScriptRoot $PSCommandPath)

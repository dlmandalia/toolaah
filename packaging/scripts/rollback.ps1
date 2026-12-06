# Windows entry point for `install.sh rollback` (U4.01a). Holds no logic: maps this folder to its
# WSL path and runs packaging/scripts/install.sh there with the same arguments.
#   powershell -NoProfile -ExecutionPolicy Bypass -File rollback.ps1 [--install-dir DIR] [--project NAME] [--dry-run]
# Windows PowerShell 5.1. Paths in the arguments are read inside WSL, so give Linux paths.
$root = $PSScriptRoot
if ($root -match '^\\\\wsl(\.localhost|\$)\\[^\\]+(\\.*)?$') {
    $dir = $Matches[2] -replace '\\', '/'
} else {
    $dir = '/mnt/' + $root.Substring(0, 1).ToLower() + ($root.Substring(2) -replace '\\', '/')
}
$script = $dir + '/install.sh'
wsl -d Ubuntu -- bash $script rollback @args
exit $LASTEXITCODE

# Windows entry point for `install.sh install` (U4.01a). Holds no logic: maps this folder to its
# WSL path and runs packaging/scripts/install.sh there with the same arguments.
#   powershell -NoProfile -ExecutionPolicy Bypass -File install.ps1 --compose-file <file> [--install-dir DIR] [--project NAME] [--site-config FILE] [--dry-run]
# Windows PowerShell 5.1. Paths in the arguments are read inside WSL, so give Linux paths.
if (-not (Get-Command wsl.exe -ErrorAction SilentlyContinue)) {
    Write-Output 'install.ps1: FAIL wsl.exe not found (WSL2 with the Ubuntu distro is needed)'
    Write-Output 'fix: in a PowerShell window started as administrator, run: wsl --install -d Ubuntu (then restart Windows and re-run this script)'
    exit 3
}
$distros = (wsl.exe -l -q) -replace "`0", '' | ForEach-Object { $_.Trim() }
if ($distros -notcontains 'Ubuntu') {
    Write-Output 'install.ps1: FAIL the WSL distro Ubuntu is not installed'
    Write-Output 'fix: in a PowerShell window started as administrator, run: wsl --install -d Ubuntu (then re-run this script)'
    exit 3
}
$root = $PSScriptRoot
if ($root -match '^\\\\wsl(\.localhost|\$)\\[^\\]+(\\.*)?$') {
    $dir = $Matches[2] -replace '\\', '/'
} else {
    $dir = '/mnt/' + $root.Substring(0, 1).ToLower() + ($root.Substring(2) -replace '\\', '/')
}
$script = $dir + '/install.sh'
wsl -d Ubuntu -- bash $script install @args
exit $LASTEXITCODE

# Windows entry point for ops/promote.sh (M34 manual failover). Holds no promote
# logic: runs the shell script in WSL with the same arguments, each passed as its
# own argument; stdin passes through for the PROMOTE confirmation.
#   pwsh ops/promote.ps1 --config <promote.conf> --site-config <site.toml>
# Paths in the arguments are read inside WSL, so give Linux paths (/mnt/c/...).
# wslpath maps this script's folder for a drive (C:\...) or a WSL share
# (\\wsl.localhost\Ubuntu\...) checkout alike; --exec keeps the backslashes.
$script = wsl -d Ubuntu --exec wslpath -a -u (Join-Path $PSScriptRoot 'promote.sh')
if ($LASTEXITCODE -ne 0 -or -not $script) {
    [Console]::Error.WriteLine("promote.ps1: wslpath could not map $PSScriptRoot into WSL")
    exit 2
}
wsl -d Ubuntu -- bash $script @args
exit $LASTEXITCODE

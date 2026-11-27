# Windows entry point for ops/promote.sh (M34 manual failover). Holds no promote
# logic: runs the shell script in WSL with the same arguments, each passed as its
# own argument; stdin passes through for the PROMOTE confirmation.
#   pwsh ops/promote.ps1 --config <promote.conf> --site-config <site.toml>
# Paths in the arguments are read inside WSL, so give Linux paths (/mnt/c/...).
$root = (Resolve-Path $PSScriptRoot).Path
$script = '/mnt/' + $root.Substring(0, 1).ToLower() + ($root.Substring(2) -replace '\\', '/') + '/promote.sh'
wsl -d Ubuntu -- bash $script @args
exit $LASTEXITCODE

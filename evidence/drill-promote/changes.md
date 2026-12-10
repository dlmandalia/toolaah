# U3.10 changes to ops/promote.*

## ops/promote.ps1: map the script path with wslpath

- **What failed:** run from a checkout on a WSL share (`\\wsl.localhost\Ubuntu\...`), the wrapper built
  its Linux path from the first character of `(Resolve-Path $PSScriptRoot).Path`, which there is the
  provider prefix, not a drive letter. Run at `cb524727` with Windows PowerShell 5.1:

  ```
  PS> powershell -File \\wsl.localhost\Ubuntu\home\dipen\toolaah-wt\181-u3-10-promote-drill\ops\promote.ps1 --help
  bash: /mnt/mcrosoft.PowerShell.Core/FileSystem:://wsl.localhost/Ubuntu/home/dipen/toolaah-wt/181-u3-10-promote-drill/ops/promote.sh: No such file or directory
  exit=127
  ```

- **Fix:** ask WSL for the path: `wsl -d Ubuntu --exec wslpath -a -u (Join-Path $PSScriptRoot 'promote.sh')`.
  This maps both `C:\...` and `\\wsl.localhost\Ubuntu\...` checkouts. If wslpath fails the wrapper
  prints one line on stderr and exits 2, so `bash` is never started without a script (it would
  otherwise read the operator's stdin as commands). The `wsl -d Ubuntu -- bash $script @args` line,
  the distro name and the exit code pass-through are unchanged.
- **Shown working:** `windows.log`, `powershell -File ops\promote.ps1 --help` (exit 0) and the declined
  run (exit 4).

## ops/promote.sh

No change. The script was only run with `--help` and a declined confirmation (exit 4): the live drill
could not run (D-520, D-521), so nothing showed a change was needed. `bash ops/promote/test.sh`
passes unchanged (`linux.log`, `windows.log`).

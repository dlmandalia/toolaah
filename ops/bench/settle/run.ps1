# U3.24 settle bench, Windows entry point (native pwsh or Windows PowerShell): runs the M38
# settle bench, then the latency gate on its output, and exits with the gate's exit code
# (0 pass, 1 gate fail, 2 usage/input).
#   pwsh ops/bench/settle/run.ps1 [--out DIR] [--profile gvps|none] [--reps N] [--txns-per-rep N]
#                                 [--rtt-p99-ms N] [--fsync-p99-ms N]
# Default --out is evidence\U3.24\run-windows. Flags and output: ops/bench/settle/README.md.
$ErrorActionPreference = 'Stop'

$here = (Resolve-Path $PSScriptRoot).Path
$root = (Resolve-Path (Join-Path $here '..\..\..')).Path
$out = Join-Path $root 'evidence\U3.24\run-windows'
$rest = @()
for ($i = 0; $i -lt $args.Count; $i++) {
    if ($args[$i] -eq '--out') {
        if ($i + 1 -ge $args.Count) { Write-Error '--out needs a value' }
        $out = $args[$i + 1]
        $i++
    } else {
        $rest += $args[$i]
    }
}
New-Item -ItemType Directory -Force -Path $out | Out-Null
# cargo runs the bench from the crate directory, so pass an absolute path.
$out = (Resolve-Path $out).Path

$gate = Join-Path $root 'ops\bench\common\latency_gate.py'
if (-not (Test-Path -LiteralPath $gate)) { $gate = Join-Path $here 'latency_gate.py' }

# Under Windows PowerShell 5.1 a redirected stderr line from a native tool (cargo progress) is a
# terminating error with 'Stop'; the native calls run with 'Continue' and are judged by exit code.
$ErrorActionPreference = 'Continue'
Push-Location $root
try {
    & cargo bench -p toolaah-notes --features bench --bench settle --locked -- --out $out @rest
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}

& python $gate $out
exit $LASTEXITCODE

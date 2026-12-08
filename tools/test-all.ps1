# CR-097: full test run (07-test-plan.md section 4). Bash twin: tools/test-all.sh.
#
# Usage: pwsh -NoProfile -File tools/test-all.ps1 [-Out <dir>] [-JobId <id>]
#   -Out    output dir for windows.log and summary.json (default target/test-all)
#   -JobId  job id passed to the holdout helper (default $env:FACTORY_JOB_ID, else test-all)
#
# Same steps, order and exit rule as tools/test-all.sh: coverage, pg, coverage-gate, cov-hot, ui,
# holdout, summary. Every step runs even after an earlier one failed; exit 0 only if no step
# failed. TOOLAAH_REQUIRE_PG=1 makes a missing URL or a skipped pg test fail the pg step. The
# postgres URL is never printed: captured output shows it as <pg-url>.
param(
    [string]$Out = 'target/test-all',
    [string]$JobId = $(if ($env:FACTORY_JOB_ID) { $env:FACTORY_JOB_ID } else { 'test-all' })
)

# Native commands report through $LASTEXITCODE; a failing one marks its step and never aborts.
$ErrorActionPreference = 'Continue'
$PSNativeCommandUseErrorActionPreference = $false

$Root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Set-Location $Root
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$Out = (Resolve-Path $Out).Path

$PgUrl = if ($env:TOOLAAH_TEST_PG_URL) { $env:TOOLAAH_TEST_PG_URL } else { "$env:TOOLAAH_TEST_DB_URL" }
# Both passes see the same URL under both names (as factory/checks.sh exports them), so the
# default-run pg tests that read TOOLAAH_TEST_DB_URL do not skip.
if ($PgUrl) {
    $env:TOOLAAH_TEST_PG_URL = $PgUrl
    $env:TOOLAAH_TEST_DB_URL = $PgUrl
}

# Replace the URL, the URL without its scheme, and its password (when longer than the scheme)
# with <pg-url>.
$Secrets = @()
if ($PgUrl) {
    $scheme = if ($PgUrl.Contains('://')) { $PgUrl.Substring(0, $PgUrl.IndexOf('://')) } else { $PgUrl }
    $rest = if ($PgUrl.Contains('://')) { $PgUrl.Substring($PgUrl.IndexOf('://') + 3) } else { $PgUrl }
    $Secrets += $PgUrl, $rest
    if ($rest.Contains('@')) {
        $userinfo = $rest.Substring(0, $rest.IndexOf('@'))
        if ($userinfo.Contains(':')) {
            $pass = $userinfo.Substring($userinfo.IndexOf(':') + 1)
            if ($pass.Length -gt $scheme.Length) { $Secrets += $pass }
        }
    }
    $Secrets = @($Secrets | Where-Object { $_ })
}

$LogPath = Join-Path $Out 'windows.log'
$Log = [System.IO.StreamWriter]::new($LogPath, $false, [System.Text.UTF8Encoding]::new($false))
$Log.AutoFlush = $true

function Write-Line([string]$Text) {
    foreach ($s in $Secrets) { $Text = $Text.Replace($s, '<pg-url>') }
    [Console]::Out.WriteLine($Text)
    $Log.WriteLine($Text)
}

# Run a native command; every output line goes to the console and the log (redacted) and, when
# $Capture is given, raw to that file. Returns the exit code.
function Invoke-Step([string]$Exe, [string[]]$Arguments, [string]$Capture) {
    $raw = if ($Capture) { [System.IO.StreamWriter]::new($Capture, $true) } else { $null }
    try {
        & $Exe @Arguments 2>&1 | ForEach-Object {
            $line = "$_"
            if ($raw) { $raw.WriteLine($line) }
            Write-Line $line
        }
        $code = $LASTEXITCODE
    } finally {
        if ($raw) { $raw.Dispose() }
    }
    return $code
}

$Names = [System.Collections.Generic.List[string]]::new()
$Statuses = [System.Collections.Generic.List[string]]::new()
function Set-Step([string]$Name, [string]$Status) {
    $Names.Add($Name)
    $Statuses.Add($Status)
    Write-Line "-- ${Name}: $Status"
}
function Write-Banner([string]$Text) { Write-Line ''; Write-Line "== $Text" }

$Lcov = 'target/llvm-cov/lcov.info'
$JunitDir = 'target/nextest/ci'
# cargo-llvm-cov runs nextest in its own target dir (CARGO_LLVM_COV_TARGET_DIR, else
# <cargo target dir>/llvm-cov-target).
$CovTarget = if ($env:CARGO_LLVM_COV_TARGET_DIR) { $env:CARGO_LLVM_COV_TARGET_DIR } else {
    "$((cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).target_directory)/llvm-cov-target"
}
$CovJunit = Join-Path $CovTarget 'nextest/ci/junit.xml'
$HiddenGate = 'factory/bin/hidden-gate'
$Scratch = Join-Path ([System.IO.Path]::GetTempPath()) ("test-all-" + [System.Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $Scratch | Out-Null

# Copy the ci JUnit from the cargo-llvm-cov target dir to target/nextest/ci.
function Copy-Junit {
    if (-not (Test-Path -LiteralPath $CovJunit)) {
        Write-Line 'no JUnit written by this pass'
        return $false
    }
    New-Item -ItemType Directory -Force -Path $JunitDir | Out-Null
    Copy-Item -LiteralPath $CovJunit -Destination "$JunitDir/junit.xml" -Force
    return $true
}

function Get-Uname {
    if ($IsLinux) {
        $pretty = (Get-Content /etc/os-release | Where-Object { $_ -like 'PRETTY_NAME=*' }) -replace '^PRETTY_NAME=', '' -replace '"', ''
        return "$(uname -srm) / $pretty"
    }
    return [System.Runtime.InteropServices.RuntimeInformation]::OSDescription
}

$exitCode = 0
try {
    Write-Line 'run: windows'
    Write-Line "date: $([DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ'))"
    Write-Line "os: $(Get-Uname)"
    Write-Line "toolchain: $(cargo --version)"
    Write-Line "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current))"
    Write-Line "job-id: $JobId"
    Write-Line "pg-url: $(if ($PgUrl) { 'set' } else { 'unset' })"
    Write-Line "require-pg: $(if ($env:TOOLAAH_REQUIRE_PG) { $env:TOOLAAH_REQUIRE_PG } else { '0' })"
    $requirePg = $env:TOOLAAH_REQUIRE_PG -eq '1'

    foreach ($f in @("$JunitDir/junit.xml", "$JunitDir/junit-pg.xml", $CovJunit)) {
        Remove-Item -LiteralPath $f -Force -ErrorAction SilentlyContinue
    }

    # coverage
    Write-Banner 'coverage: cargo llvm-cov nextest --workspace --profile ci --no-report'
    Invoke-Step cargo @('llvm-cov', 'clean', '--workspace') | Out-Null
    $rc = Invoke-Step cargo @('llvm-cov', 'nextest', '--workspace', '--profile', 'ci', '--no-report',
        '--success-output', 'final') (Join-Path $Scratch 'coverage.out')
    if (-not (Copy-Junit)) { $rc = 1 }
    Set-Step 'coverage' $(if ($rc -eq 0) { 'pass' } else { 'fail' })

    # pg
    $filter = python3 -c 'import sys, tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["pg_filter"])' tools/test-all.toml
    if (-not $PgUrl) {
        Write-Banner 'pg: no TOOLAAH_TEST_PG_URL / TOOLAAH_TEST_DB_URL'
        if ($requirePg) {
            Write-Line 'TOOLAAH_REQUIRE_PG=1 and no postgres URL is set'
            $pgState = 'required-missing'
            Set-Step 'pg' 'fail'
        } else {
            $pgState = 'skipped'
            Set-Step 'pg' 'skipped'
        }
    } else {
        Write-Banner 'pg: cargo llvm-cov nextest --workspace --profile ci --no-report --features toolaah-outbox/pg-tests --run-ignored only -E <tools/test-all.toml pg_filter>'
        $pgState = 'ran'
        $defaultJunit = Join-Path $Scratch 'junit-default.xml'
        if (Test-Path -LiteralPath "$JunitDir/junit.xml") { Copy-Item -LiteralPath "$JunitDir/junit.xml" -Destination $defaultJunit }
        Remove-Item -LiteralPath $CovJunit -Force -ErrorAction SilentlyContinue
        if (-not $filter) {
            Write-Line 'tools/test-all.toml has no pg_filter'
            $rc = 1
        } else {
            $rc = Invoke-Step cargo @('llvm-cov', 'nextest', '--workspace', '--profile', 'ci', '--no-report',
                '--success-output', 'final', '--features', 'toolaah-outbox/pg-tests', '--run-ignored', 'only',
                '-E', "$filter") (Join-Path $Scratch 'pg.out')
            if (Copy-Junit) { Move-Item -LiteralPath "$JunitDir/junit.xml" -Destination "$JunitDir/junit-pg.xml" -Force } else { $rc = 1 }
        }
        if (Test-Path -LiteralPath $defaultJunit) { Copy-Item -LiteralPath $defaultJunit -Destination "$JunitDir/junit.xml" -Force }
        if ($requirePg) {
            $skips = @(Get-ChildItem -LiteralPath $Scratch -Filter '*.out' | Select-String -SimpleMatch 'SKIP pg').Count
            Write-Line "TOOLAAH_REQUIRE_PG=1: skipped-pg lines in test output: $skips"
            if ($skips -ne 0) { $rc = 1 }
        }
        Set-Step 'pg' $(if ($rc -eq 0) { 'pass' } else { 'fail' })
    }

    # coverage-gate
    Write-Banner "coverage-gate: cargo llvm-cov report --lcov --output-path $Lcov --fail-under-lines 80"
    Remove-Item -LiteralPath $Lcov -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force -Path (Split-Path $Lcov) | Out-Null
    $rc = Invoke-Step cargo @('llvm-cov', 'report', '--lcov', '--output-path', $Lcov, '--fail-under-lines', '80')
    Set-Step 'coverage-gate' $(if ($rc -eq 0) { 'pass' } else { 'fail' })
    $linePct = $null
    if (Test-Path -LiteralPath $Lcov) {
        $lf = 0; $lh = 0
        foreach ($line in [System.IO.File]::ReadLines((Join-Path $Root $Lcov))) {
            if ($line.StartsWith('LF:')) { $lf += [long]$line.Substring(3) }
            elseif ($line.StartsWith('LH:')) { $lh += [long]$line.Substring(3) }
        }
        if ($lf -gt 0) { $linePct = [math]::Round(100.0 * $lh / $lf, 2) }
        Write-Line "line coverage: $(if ($null -eq $linePct) { 'null' } else { $linePct.ToString('0.00', [Globalization.CultureInfo]::InvariantCulture) })%"
    }

    # cov-hot
    Write-Banner "cov-hot: tools/cov-hot --lcov $Lcov --min 100"
    $covHotOut = Join-Path $Scratch 'cov-hot.out'
    New-Item -ItemType File -Force -Path $covHotOut | Out-Null
    if (-not (Test-Path -LiteralPath $Lcov)) {
        Write-Line "no $Lcov (coverage-gate wrote none)"
        Set-Step 'cov-hot' 'fail'
    } else {
        $rc = Invoke-Step python3 @('tools/cov-hot', '--lcov', $Lcov, '--min', '100') $covHotOut
        Set-Step 'cov-hot' $(if ($rc -eq 0) { 'pass' } else { 'fail' })
    }
    $below = @()
    foreach ($line in Get-Content -LiteralPath $covHotOut) {
        $cols = $line -split "`t"
        if ($cols.Count -eq 4 -and $cols[3].StartsWith('BELOW')) {
            $below += [ordered]@{ name = $cols[0]; crate = $cols[1]; percent = [double]::Parse($cols[2], [Globalization.CultureInfo]::InvariantCulture) }
        }
    }

    # ui
    Write-Banner 'ui: npm ci --prefer-offline && npm test (toolaah-ui)'
    Push-Location toolaah-ui
    $rc = Invoke-Step npm @('ci', '--prefer-offline')
    if ($rc -eq 0) { $rc = Invoke-Step npm @('test') }
    Pop-Location
    Set-Step 'ui' $(if ($rc -eq 0) { 'pass' } else { 'fail' })

    # holdout
    Write-Banner "holdout: $HiddenGate <repo root> $JobId"
    $gate = Get-Item -LiteralPath $HiddenGate -ErrorAction SilentlyContinue
    if (-not $gate -or ($IsLinux -and -not ($gate.UnixFileMode -band [System.IO.UnixFileMode]::UserExecute))) {
        Write-Line 'holdout helper missing or not executable'
        Set-Step 'holdout' 'fail'
    } else {
        $rc = Invoke-Step $gate.FullName @($Root, $JobId)
        Set-Step 'holdout' $(if ($rc -eq 0) { 'pass' } else { 'fail' })
    }

    # summary
    Write-Banner "summary: $(Join-Path $Out 'summary.json')"
    if ($Statuses -contains 'fail') { $exitCode = 1 }
    $steps = @(for ($i = 0; $i -lt $Names.Count; $i++) { [ordered]@{ name = $Names[$i]; status = $Statuses[$i] } })
    $summary = [ordered]@{
        run = 'windows'
        commit = "$(git rev-parse --short HEAD)"
        steps = $steps
        line_coverage_percent = $linePct
        hot_paths_below = @($below)
        pg = $pgState
        exit = $exitCode
    }
    $json = ConvertTo-Json -InputObject $summary -Depth 5
    foreach ($s in $Secrets) { $json = $json.Replace($s, '<pg-url>') }
    [System.IO.File]::WriteAllText((Join-Path $Out 'summary.json'), $json + "`n", [System.Text.UTF8Encoding]::new($false))
    foreach ($s in $steps) { Write-Line ('  {0,-14} {1}' -f $s.name, $s.status) }
    Write-Line "  line coverage  $(if ($null -eq $linePct) { 'null' } else { $linePct.ToString('0.00', [Globalization.CultureInfo]::InvariantCulture) })%"
    Write-Line "  hot paths below 100%: $($below.Count)"
    Write-Line "  exit           $exitCode"
} finally {
    $Log.Dispose()
    Remove-Item -LiteralPath $Scratch -Recurse -Force -ErrorAction SilentlyContinue
}
exit $exitCode

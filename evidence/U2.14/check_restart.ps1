# U2.14 restart-check decision cases for ops/restart-check.ps1 (ADR-018, 03-hld-deploy.md §3),
# the same cases as evidence/U2.14/check.sh runs against ops/restart-check.sh.
#
# Usage: pwsh -File evidence/U2.14/check_restart.ps1
#        (Windows PowerShell 5.1: powershell -NoProfile -ExecutionPolicy Bypass -File ...)
# A stub psql.ps1 is put first on PATH for this process only. Reads no secret files. Prints one
# PASS/FAIL line per case; exits non-zero if any case fails.
$ErrorActionPreference = 'Stop'

$Root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$Script = Join-Path (Join-Path $Root 'ops') 'restart-check.ps1'
$Tmp = Join-Path ([IO.Path]::GetTempPath()) ('u214-' + [guid]::NewGuid().ToString('N'))
$Bin = Join-Path $Tmp 'bin'
New-Item -ItemType Directory -Path $Bin -Force | Out-Null

# The stub reads its state dir from a file next to it. Each conninfo maps to a key:
# down_<key> = connection fails, lsn_<key> = LSN it reports; fence = default_transaction_read_only;
# stuck = clearing the fence has no effect.
$stub = @'
$S = (Get-Content -LiteralPath (Join-Path $PSScriptRoot 'state')).Trim()
Add-Content -LiteralPath (Join-Path $S 'calls.log') -Value ($args -join ' ')
$conn = ''
$sqls = @()
for ($i = 0; $i -lt $args.Count; $i++) {
    if ($args[$i] -eq '-d') { $conn = $args[$i + 1]; $i++ }
    elseif ($args[$i] -eq '-c') { $sqls += $args[$i + 1]; $i++ }
}
$key = $conn -replace '[^A-Za-z0-9]', '_'
if (Test-Path -LiteralPath (Join-Path $S "down_$key")) {
    [Console]::Error.WriteLine('psql: error: connection to server failed')
    exit 2
}
$fenceFile = Join-Path $S 'fence'
foreach ($q in $sqls) {
    if ($q -like '*pg_current_wal_flush_lsn*') {
        $lsn = (Get-Content -LiteralPath (Join-Path $S "lsn_$key")).Trim()
        Write-Output ($lsn + '|' + (Get-Content -LiteralPath $fenceFile).Trim())
    } elseif ($q -like '*pg_last_wal_receive_lsn*') {
        $f = Join-Path $S "lsn_$key"
        if (Test-Path -LiteralPath $f) { Write-Output (Get-Content -LiteralPath $f).Trim() } else { Write-Output '' }
    } elseif ($q -like '*default_transaction_read_only = off*') {
        if (-not (Test-Path -LiteralPath (Join-Path $S 'stuck'))) { Set-Content -LiteralPath $fenceFile -Value 'off' }
    } elseif ($q -like '*default_transaction_read_only = on*') {
        Set-Content -LiteralPath $fenceFile -Value 'on'
    } elseif ($q -like '*pg_reload_conf*') {
        Write-Output 't'
    } elseif ($q -like '*show default_transaction_read_only*') {
        Write-Output (Get-Content -LiteralPath $fenceFile).Trim()
    } else {
        [Console]::Error.WriteLine("stub psql: unexpected sql: $q")
        exit 1
    }
}
exit 0
'@
Set-Content -LiteralPath (Join-Path $Bin 'psql.ps1') -Value $stub
$env:PATH = $Bin + [IO.Path]::PathSeparator + $env:PATH

$script:State = $null
$script:Exit = $null
$script:Last = ''
$script:Out = ''

function Setup([string]$Fence, [string[]]$Conns) {
    $s = Join-Path $Tmp ('state.' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $s -Force | Out-Null
    Set-Content -LiteralPath (Join-Path $Bin 'state') -Value $s
    Set-Content -LiteralPath (Join-Path $s 'fence') -Value $Fence
    foreach ($kv in $Conns) {
        $i = $kv.LastIndexOf('=')
        $key = $kv.Substring(0, $i) -replace '[^A-Za-z0-9]', '_'
        $v = $kv.Substring($i + 1)
        if ($v -eq 'down') { New-Item -ItemType File -Path (Join-Path $s "down_$key") | Out-Null }
        else { Set-Content -LiteralPath (Join-Path $s "lsn_$key") -Value $v }
    }
    New-Item -ItemType File -Path (Join-Path $s 'calls.log') | Out-Null
    $script:State = $s
}

function Run([hashtable]$Params) {
    if (-not (Test-Path -LiteralPath $Script)) { $script:Exit = 127; $script:Last = ''; $script:Out = "missing $Script"; return }
    $global:LASTEXITCODE = 0
    $lines = @(& $Script @Params 2>&1 | ForEach-Object { "$_" })
    $script:Exit = $global:LASTEXITCODE
    $script:Out = $lines -join "`n"
    $script:Last = if ($lines.Count) { $lines[-1] } else { '' }
}

function Expect([int]$Code, [string]$Pattern) {
    if ($script:Exit -ne $Code) { throw "exit $($script:Exit), want $Code; output [$($script:Out)]" }
    if ($script:Last -notmatch $Pattern) { throw "last line [$($script:Last)], want /$Pattern/" }
}

function Issued([string]$Text) {
    return [bool](Select-String -LiteralPath (Join-Path $script:State 'calls.log') -SimpleMatch -Pattern $Text -Quiet)
}

function FenceIs([string]$Want) {
    $got = (Get-Content -LiteralPath (Join-Path $script:State 'fence')).Trim()
    if ($got -ne $Want) { throw "fence $got, want $Want" }
}

$P = 'host=primary'
$V = 'host=vps'
$S2 = 'host=s2'
$Clear = 'default_transaction_read_only = off'
$Arm = 'default_transaction_read_only = on'

$cases = [ordered]@{
    primary_ahead = {
        Setup 'on' @("$P=0/3000000", "$V=0/2000000")
        Run @{ Primary = $P; Standby = @("vps=$V") }
        Expect 0 '^RESTART-CHECK: RESUME primary=0/3000000 max_standby=vps:0/2000000$'
        if (-not (Issued $Clear)) { throw 'fence clear not issued' }
        if (-not (Issued 'pg_reload_conf')) { throw 'pg_reload_conf not issued' }
        FenceIs 'off'
    }
    primary_equal = {
        Setup 'on' @("$P=0/3000000", "$V=0/3000000")
        Run @{ Primary = $P; Standby = @("vps=$V") }
        Expect 0 '^RESTART-CHECK: RESUME primary=0/3000000 max_standby=vps:0/3000000$'
        FenceIs 'off'
    }
    primary_behind = {
        Setup 'on' @("$P=0/2000000", "$V=0/3000000")
        Run @{ Primary = $P; Standby = @("vps=$V") }
        Expect 3 '^RESTART-CHECK: PROMOTE vps primary=0/2000000 max_standby=vps:0/3000000$'
        if (Issued $Clear) { throw 'fence clear issued' }
        FenceIs 'on'
    }
    primary_behind_fence_off = {
        Setup 'off' @("$P=0/2000000", "$V=0/3000000")
        Run @{ Primary = $P; Standby = @("vps=$V") }
        Expect 3 '^RESTART-CHECK: PROMOTE vps '
        if (-not (Issued $Arm)) { throw 'fence not set' }
        FenceIs 'on'
    }
    one_unreachable_one_behind = {
        Setup 'on' @("$P=0/2000000", "$V=down", "$S2=0/1000000")
        Run @{ Primary = $P; Standby = @("vps=$V", "s2=$S2") }
        Expect 0 '^RESTART-CHECK: RESUME primary=0/2000000 max_standby=s2:0/1000000 unreachable=vps$'
        FenceIs 'off'
    }
    promote_highest = {
        Setup 'on' @("$P=0/1000000", "$V=0/3000000", "$S2=0/2000000")
        Run @{ Primary = $P; Standby = @("s2=$S2", "vps=$V") }
        Expect 3 '^RESTART-CHECK: PROMOTE vps primary=0/1000000 max_standby=vps:0/3000000$'
    }
    no_standby_reachable = {
        Setup 'on' @("$P=0/2000000", "$V=down")
        Run @{ Primary = $P; Standby = @("vps=$V") }
        Expect 4 '^RESTART-CHECK: NO_STANDBY primary=0/2000000 max_standby=none unreachable=vps$'
        if (Issued $Clear) { throw 'fence clear issued' }
        FenceIs 'on'
    }
    fence_stuck = {
        Setup 'on' @("$P=0/3000000", "$V=0/2000000")
        New-Item -ItemType File -Path (Join-Path $script:State 'stuck') | Out-Null
        Run @{ Primary = $P; Standby = @("vps=$V") }
        Expect 5 '^RESTART-CHECK: FENCE_STUCK primary=0/3000000 max_standby=vps:0/2000000$'
    }
    already_writable = {
        Setup 'off' @("$P=0/3000000", "$V=0/2000000")
        Run @{ Primary = $P; Standby = @("vps=$V") }
        Expect 0 '^RESTART-CHECK: RESUME '
        if (Issued $Clear) { throw 'fence clear issued while already off' }
    }
    missing_primary = {
        Setup 'on' @("$V=0/2000000")
        Run @{ Standby = @("vps=$V") }
        Expect 2 ''
        if ((Get-Item -LiteralPath (Join-Path $script:State 'calls.log')).Length -gt 0) { throw 'psql called' }
    }
    primary_unreachable = {
        Setup 'on' @("$P=down", "$V=0/2000000")
        Run @{ Primary = $P; Standby = @("vps=$V") }
        Expect 2 ''
    }
    lsn_a0_vs_9f = {
        Setup 'on' @("$P=0/A0000000", "$V=0/9FFFFFFF")
        Run @{ Primary = $P; Standby = @("vps=$V") }
        Expect 0 '^RESTART-CHECK: RESUME primary=0/A0000000 max_standby=vps:0/9FFFFFFF$'
        Setup 'on' @("$P=0/9FFFFFFF", "$V=0/A0000000")
        Run @{ Primary = $P; Standby = @("vps=$V") }
        Expect 3 '^RESTART-CHECK: PROMOTE vps primary=0/9FFFFFFF max_standby=vps:0/A0000000$'
    }
    lsn_1_0_vs_0_ffffffff = {
        Setup 'on' @("$P=1/0", "$V=0/FFFFFFFF")
        Run @{ Primary = $P; Standby = @("vps=$V") }
        Expect 0 '^RESTART-CHECK: RESUME primary=1/0 max_standby=vps:0/FFFFFFFF$'
        Setup 'on' @("$P=0/FFFFFFFF", "$V=1/0")
        Run @{ Primary = $P; Standby = @("vps=$V") }
        Expect 3 '^RESTART-CHECK: PROMOTE vps primary=0/FFFFFFFF max_standby=vps:1/0$'
    }
    lsn_digit_count = {
        # String order says 0/10000000 < 0/F000000; numerically it is greater.
        Setup 'on' @("$P=0/10000000", "$V=0/F000000")
        Run @{ Primary = $P; Standby = @("vps=$V") }
        Expect 0 '^RESTART-CHECK: RESUME '
    }
}

$failed = 0
foreach ($name in $cases.Keys) {
    try {
        & $cases[$name]
        Write-Output "PASS restart_check_$name"
    } catch {
        Write-Output "FAIL restart_check_$name"
        Write-Output "  $($_.Exception.Message)"
        $failed = 1
    }
}
Remove-Item -LiteralPath $Tmp -Recurse -Force
exit $failed

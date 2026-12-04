# Unclean primary restart check (U2.14, M33): ADR-018 and 03-hld-deploy.md §3.
# Same inputs, outputs and exit codes as ops/restart-check.sh.
#
# After a crash or power loss the primary starts fenced (default_transaction_read_only = on).
# Writes resume only if the primary's WAL end LSN >= the highest flush LSN of the reachable
# standbys; otherwise the standby with the highest flush LSN must be promoted (ops/promote.*).
#
# Usage: pwsh -File ops\restart-check.ps1 -Primary <conninfo> -Standby <name>=<conninfo>[,<name>=<conninfo>...]
#   e.g. pwsh -File ops\restart-check.ps1 -Primary "host=127.0.0.1 user=postgres passfile=C:\pg\pgpass" `
#          -Standby "vps=host=toolaah-vps user=postgres passfile=C:\pg\pgpass"
# Credentials come only through libpq conninfo (for example passfile=). Reads no environment
# variables; calls psql from PATH.
#
# Primary WAL end: pg_current_wal_flush_lsn(). Standby flush LSN: pg_last_wal_receive_lsn().
# LSNs are compared as 64-bit numbers.
#
# Exit codes (the last line is "RESTART-CHECK: <OUTCOME> primary=<lsn> max_standby=<name>:<lsn>",
# plus "unreachable=<names>" when a standby could not be read):
#   0 RESUME          primary >= max reachable standby; fence cleared (ALTER SYSTEM + reload) and
#                     confirmed off from a new session, or writes were already allowed
#   3 PROMOTE <name>  primary behind; the fence is left on, or set if it was off
#   4 NO_STANDBY      no standby reachable; stays fenced
#   5 FENCE_STUCK     the fence still reads on after the clear
#   2                 usage error or primary connection error
param(
    [string]$Primary,
    [string[]]$Standby
)
$ErrorActionPreference = 'Continue'

function Fail([string]$Message) {
    [Console]::Error.WriteLine("restart-check: $Message")
    exit 2
}

if (-not $Primary -or -not $Standby -or $Standby.Count -eq 0) {
    [Console]::Error.WriteLine('usage: restart-check.ps1 -Primary <conninfo> -Standby <name>=<conninfo>[,<name>=<conninfo>...]')
    exit 2
}
$names = @()
$conns = @()
foreach ($s in $Standby) {
    if ($s -notmatch '^([A-Za-z0-9_-]+)=(.+)$') {
        [Console]::Error.WriteLine('usage: restart-check.ps1 -Primary <conninfo> -Standby <name>=<conninfo>[,<name>=<conninfo>...]')
        exit 2
    }
    $names += $Matches[1]
    $conns += $Matches[2]
}

# Q <conninfo> <sql>...: one psql session, unaligned tuples only. Returns $null on failure.
function Q([string]$Conn, [string[]]$Sql, [switch]$Quiet) {
    $a = @('-X', '-q', '-A', '-t', '-v', 'ON_ERROR_STOP=1', '-d', $Conn)
    foreach ($s in $Sql) { $a += @('-c', $s) }
    $global:LASTEXITCODE = 0
    if ($Quiet) { $out = & psql @a 2>$null } else { $out = & psql @a }
    if ($LASTEXITCODE -ne 0) { return $null }
    return ((@($out) | ForEach-Object { "$_".TrimEnd("`r") }) -join "`n")
}

function Test-Lsn([string]$Lsn) { return $Lsn -match '^[0-9A-Fa-f]{1,8}/[0-9A-Fa-f]{1,8}$' }
function ConvertTo-Lsn([string]$Lsn) {
    $hi, $lo = $Lsn.Split('/')
    return ([Convert]::ToUInt64($hi, 16) -shl 32) -bor [Convert]::ToUInt64($lo, 16)
}

$row = Q $Primary @("select pg_current_wal_flush_lsn(), current_setting('default_transaction_read_only')")
if ($null -eq $row) { Fail 'cannot read the primary' }
$pLsn, $fence = $row.Split('|', 2)
if (-not (Test-Lsn $pLsn)) { Fail "primary returned no WAL LSN: [$row]" }
Write-Output "primary: wal_flush_lsn=$pLsn default_transaction_read_only=$fence"

$maxName = $null
$maxLsn = $null
$unreachable = @()
for ($i = 0; $i -lt $names.Count; $i++) {
    $lsn = Q $conns[$i] @('select pg_last_wal_receive_lsn()') -Quiet
    if ($null -eq $lsn -or -not (Test-Lsn $lsn)) {
        Write-Output "standby $($names[$i]): unreachable or not receiving WAL"
        $unreachable += $names[$i]
        continue
    }
    Write-Output "standby $($names[$i]): flush_lsn=$lsn"
    if ($null -eq $maxLsn -or (ConvertTo-Lsn $lsn) -gt (ConvertTo-Lsn $maxLsn)) {
        $maxName = $names[$i]
        $maxLsn = $lsn
    }
}

function Result([string]$Outcome, [int]$Code) {
    $line = "RESTART-CHECK: $Outcome primary=$pLsn max_standby="
    if ($maxName) { $line += "${maxName}:$maxLsn" } else { $line += 'none' }
    if ($unreachable.Count -gt 0) { $line += ' unreachable=' + ($unreachable -join ',') }
    Write-Output $line
    exit $Code
}

if (-not $maxName) { Result 'NO_STANDBY' 4 }

if ((ConvertTo-Lsn $pLsn) -lt (ConvertTo-Lsn $maxLsn)) {
    if ($fence -ne 'on') {
        $r = Q $Primary @('alter system set default_transaction_read_only = on', 'select pg_reload_conf()')
        if ($null -eq $r) { Fail 'cannot set the fence on the primary' }
    }
    Result "PROMOTE $maxName" 3
}

if ($fence -eq 'on') {
    $r = Q $Primary @('alter system set default_transaction_read_only = off', 'select pg_reload_conf()')
    if ($null -eq $r) { Fail 'cannot clear the fence on the primary' }
    # A new session reads the reloaded value; allow the postmaster up to 2 s to process the reload.
    for ($n = 0; $n -lt 10; $n++) {
        $fence = Q $Primary @('show default_transaction_read_only')
        if ($null -eq $fence) { Fail 'cannot read the fence back' }
        if ($fence -eq 'off') { break }
        Start-Sleep -Milliseconds 200
    }
    if ($fence -ne 'off') { Result 'FENCE_STUCK' 5 }
}
Result 'RESUME' 0

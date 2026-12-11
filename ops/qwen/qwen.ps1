# Native, loopback-only Qwen for the adapter's local provider (CR-059; ops/qwen/README.md).
# Test name: qwen_native_check. Same subcommands, flags and result lines as qwen.sh.
#
# Runs a user-level llama.cpp llama-server.exe on the URL in ops\qwen\qwen.toml, which must be
# http://127.0.0.1:<port>. No Docker, no elevation, no system change, never downloads anything.
#
# Usage: powershell -ExecutionPolicy Bypass -File ops\qwen\qwen.ps1 <start|health|stop|check>
#          [-Bin PATH] [-Model PATH] [-LoadTimeoutS N] [-Log FILE]
#   (pwsh -File ops\qwen\qwen.ps1 ... works the same; flag names are case-insensitive.)
#   start   launch llama-server.exe in the background and wait for GET /health = 200
#   health  GET <url>/health once; exit 0 only on 200
#   stop    stop the PID in the PID file only, then remove the file
#   check   attach to or start the server, check it listens on 127.0.0.1 only, run the
#           ignored live test (one completion within 12 s), stop the server if this run
#           started it
#   -Bin           llama-server.exe     (default %LOCALAPPDATA%\toolaah\qwen\bin\llama-server.exe)
#   -Model         Qwen 3.5 4B Q4 GGUF  (default %LOCALAPPDATA%\toolaah\qwen\models\qwen3.5-4b-q4_k_m.gguf)
#   -LoadTimeoutS  wait for health      (default 180)
#   -Log           check's log file     (default evidence\CR-059\windows.log)
#
# PID file and server logs: %LOCALAPPDATA%\toolaah\qwen\.
# Result line: "<name>: PASS", "<name>: FAIL <reason>" or "<name>: BLOCKED <what is missing>",
# name qwen_start / qwen_health / qwen_stop / qwen_native_check.
# Exit codes: 0 PASS, 1 FAIL, 2 usage or config, 3 BLOCKED (binary or model file missing).
# Never: download, docker, elevation, system services, PATH or registry edits, kill by process
# name, or a bind address other than 127.0.0.1. check needs cargo on PATH.
# Runs on pwsh 7 and Windows PowerShell 5.1.
param(
  [Parameter(Position = 0)][string]$Command = '',
  [string]$Bin = '',
  [string]$Model = '',
  [ValidateRange(0, [int]::MaxValue)][int]$LoadTimeoutS = 180,
  [string]$Log = ''
)
$ErrorActionPreference = 'Stop'

$Root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).ProviderPath
$Config = Join-Path $Root 'ops\qwen\qwen.toml'
$UserDir = Join-Path $env:LOCALAPPDATA 'toolaah\qwen'
$PidFile = Join-Path $UserDir 'llama-server.pid'
$ServerOut = Join-Path $UserDir 'llama-server.out.log'
$ServerErr = Join-Path $UserDir 'llama-server.err.log'
if (-not $Bin) { $Bin = Join-Path $UserDir 'bin\llama-server.exe' }
if (-not $Model) { $Model = Join-Path $UserDir 'models\qwen3.5-4b-q4_k_m.gguf' }
if (-not $Log) { $Log = Join-Path $Root 'evidence\CR-059\windows.log' }

$names = @{ start = 'qwen_start'; health = 'qwen_health'; stop = 'qwen_stop'; check = 'qwen_native_check' }
if (-not $names.ContainsKey($Command)) {
  [Console]::Error.WriteLine('usage: qwen.ps1 <start|health|stop|check> [-Bin PATH] [-Model PATH] [-LoadTimeoutS N] [-Log FILE]')
  exit 2
}
$Name = $names[$Command]

$script:Logging = $false
$script:Started = $false
function Write-Log([string]$Line) { if ($script:Logging) { Add-Content -Path $Log -Value $Line -Encoding UTF8 } }
# Stops a server this run started, prints the result line, exits with Code.
function Finish([int]$Code, [string]$Result) {
  if ($script:Started) { Write-Log ('stop: ' + (Stop-Server)) }
  $line = "${Name}: $Result"
  Write-Log $line
  Write-Output $line
  exit $Code
}

# The [local] url in qwen.toml, refused unless it is http://127.0.0.1:<port>[/].
$Url = ''
$table = ''
if (Test-Path -LiteralPath $Config) {
  foreach ($l in Get-Content -LiteralPath $Config) {
    if ($l -match '^\[') { $table = $l.Trim() }
    elseif ($table -eq '[local]' -and $l -match '^\s*url\s*=\s*"([^"]*)"') { $Url = $Matches[1]; break }
  }
}
$Port = 0
if ($Url -match '^http://127\.0\.0\.1:([0-9]{1,5})/?$') { $Port = [int]$Matches[1] }
if ($Port -lt 1 -or $Port -gt 65535) {
  $shown = if ($Url) { $Url } else { 'missing' }
  Finish 2 "FAIL config: $Config [local] url $shown is not http://127.0.0.1:<port>"
}
$Url = "http://127.0.0.1:$Port"

function Get-HealthCode {
  try {
    $req = [Net.WebRequest]::Create("$Url/health")
    $req.Timeout = 3000
    $req.Proxy = $null
    $resp = $req.GetResponse()
    $code = [int]$resp.StatusCode
    $resp.Close()
    return "$code"
  } catch {
    $e = $_.Exception
    while ($e -and -not ($e -is [Net.WebException])) { $e = $e.InnerException }
    if ($e -and $e.Response) { return "$([int]$e.Response.StatusCode)" }
    return 'no connection'
  }
}

# The PID-file process if it is alive and is llama-server; else $null.
function Get-LivePid {
  if (-not (Test-Path -LiteralPath $PidFile)) { return $null }
  $text = (Get-Content -LiteralPath $PidFile -TotalCount 1)
  if ("$text" -notmatch '^\d+$') { return $null }
  $p = Get-Process -Id ([int]$text) -ErrorAction SilentlyContinue
  if ($p -and $p.ProcessName -eq 'llama-server') { return $p.Id }
  return $null
}

function Stop-Server {
  if (-not (Test-Path -LiteralPath $PidFile)) { return 'not running (no pid file)' }
  $id = Get-LivePid
  $msg = 'pid file stale, nothing stopped'
  if ($id) {
    Stop-Process -Id $id -Force -ErrorAction SilentlyContinue
    Wait-Process -Id $id -Timeout 10 -ErrorAction SilentlyContinue
    $msg = "stopped pid $id"
  }
  Remove-Item -LiteralPath $PidFile -Force
  return $msg
}

# Names the missing binary or model file, or ''.
function Get-Missing {
  $what = @()
  if (-not (Test-Path -LiteralPath $Bin -PathType Leaf)) { $what += "llama-server binary $Bin" }
  if (-not (Test-Path -LiteralPath $Model -PathType Leaf)) { $what += "model file $Model" }
  return ($what -join ' and ')
}

# Launches llama-server on 127.0.0.1 and waits for health 200. Returns '' or a FAIL reason.
function Start-Server {
  $cores = (Get-CimInstance Win32_Processor | Measure-Object -Property NumberOfCores -Sum).Sum
  $threads = [math]::Max(1, [int]$cores - 2)
  New-Item -ItemType Directory -Force -Path $UserDir | Out-Null
  $argList = @('--host', '127.0.0.1', '--port', "$Port", '-m', "`"$Model`"", '--threads', "$threads")
  Write-Log "launch: $Bin $($argList -join ' ') (server logs $ServerOut, $ServerErr)"
  $p = Start-Process -FilePath $Bin -ArgumentList $argList -WindowStyle Hidden -PassThru `
    -RedirectStandardOutput $ServerOut -RedirectStandardError $ServerErr
  Set-Content -LiteralPath $PidFile -Value $p.Id -Encoding ASCII
  $script:Started = $true
  Write-Log "started pid $($p.Id)"
  $code = 'no connection'
  for ($i = 0; $i -lt $LoadTimeoutS * 2; $i++) {
    $code = Get-HealthCode
    if ($code -eq '200') { return '' }
    if ($p.HasExited) { return "llama-server exited during load (see $ServerErr)" }
    Start-Sleep -Milliseconds 500
  }
  return "no health 200 within $LoadTimeoutS s (last $code)"
}

# Every listener on Port must be 127.0.0.1. Returns @(ok, listeners).
function Test-LoopbackOnly {
  $conns = @(Get-NetTCPConnection -State Listen -LocalPort $Port -ErrorAction SilentlyContinue)
  if ($conns.Count -eq 0) { return @($false, 'none') }
  $addrs = @($conns | ForEach-Object { "$($_.LocalAddress):$($_.LocalPort)" } | Sort-Object -Unique)
  $bad = @($conns | Where-Object { $_.LocalAddress -ne '127.0.0.1' })
  return @(($bad.Count -eq 0), ($addrs -join ' '))
}

switch ($Command) {
  'health' {
    $code = Get-HealthCode
    if ($code -eq '200') { Finish 0 "PASS $Url/health 200" }
    Finish 1 "FAIL $Url/health $code"
  }
  'stop' { Finish 0 ('PASS ' + (Stop-Server)) }
  'start' {
    $id = Get-LivePid
    if ($id) { Finish 1 "FAIL already running pid $id" }
    if ((Get-HealthCode) -eq '200') { Finish 1 "FAIL $Url already answers /health; not started" }
    $gone = Get-Missing
    if ($gone) { Finish 3 "BLOCKED $gone not found" }
    $reason = Start-Server
    if ($reason) { Finish 1 "FAIL $reason" }
    $script:Started = $false
    Finish 0 "PASS pid $(Get-Content -LiteralPath $PidFile -TotalCount 1) on $Url"
  }
}

# check
$dir = Split-Path -Parent $Log
if ($dir) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
Set-Content -Path $Log -Value $null -Encoding UTF8
$script:Logging = $true
$commit = 'unknown'
if (Get-Command git -ErrorAction SilentlyContinue) {
  $ErrorActionPreference = 'Continue'
  $c = & git -C $Root rev-parse HEAD 2>$null
  if ($LASTEXITCODE -eq 0 -and $c) { $commit = "$c" }
  $ErrorActionPreference = 'Stop'
}
Write-Log ('date: ' + [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ'))
Write-Log ('os: ' + [Environment]::OSVersion.VersionString + ' / PowerShell ' + $PSVersionTable.PSVersion)
Write-Log "commit: $commit"
Write-Log "url: $Url  bin: $Bin  model: $Model  load_timeout_s: $LoadTimeoutS"

# a Attach, or start (BLOCKED when a file is missing).
$code = Get-HealthCode
Write-Log "GET $Url/health -> $code"
if ($code -eq '200') {
  Write-Log 'attach: server already healthy, this run will not stop it'
} else {
  $gone = Get-Missing
  if ($gone) { Finish 3 "BLOCKED $gone not found" }
  if (Get-LivePid) { Finish 1 'FAIL pid file names a live llama-server that is not healthy; run stop first' }
  $reason = Start-Server
  if ($reason) { Finish 1 "FAIL $reason" }
  Write-Log "GET $Url/health -> 200"
}

# b Loopback-only listen.
$ok, $listeners = Test-LoopbackOnly
Write-Log "listen on port ${Port}: $listeners"
if (-not $ok) { Finish 1 "FAIL port $Port not bound to 127.0.0.1 only: $listeners" }
Write-Log "listen: loopback only (127.0.0.1:$Port)"

# c One completion within the 12 s cap.
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { Finish 1 'FAIL cargo not found on PATH; live test not run' }
Write-Log 'run: cargo test -p toolaah-ai-adapter --lib local::live -- --ignored --nocapture'
Push-Location $Root
try {
  $ErrorActionPreference = 'Continue'
  & cargo test -p toolaah-ai-adapter --lib local::live -- --ignored --nocapture 2>&1 |
    ForEach-Object { Write-Log "$_" }
  $rc = $LASTEXITCODE
} finally {
  $ErrorActionPreference = 'Stop'
  Pop-Location
}
if ($rc -ne 0) { Finish 1 "FAIL live test failed (exit $rc)" }

# d, e
Finish 0 'PASS'

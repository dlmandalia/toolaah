#!/usr/bin/env pwsh
# AI chain smoke on the PC (U2.13, M29): 04-lld/02-w2-wiring.md §5. PowerShell 7 twin of
# ops/smoke/ai-chain.sh: same cases a-f, same request values, same PASS/FAIL lines.
#
# Calls the adapter's POST /v1/extract (contracts/openapi/paths/extract.yaml) from the host and
# checks chain order (openai:gpt-6-luna -> claude:haiku -> local), the cloud window (5.45 s,
# s1 <= 3 s, s2 = rest >= 1 s), the local deadline, permits (cloud 2 / local 1) and the attempt_id
# fence.
#
# Usage: pwsh -File ops\smoke\ai-chain.ps1 [--config <file>]
# Needs PowerShell 7 (pwsh); exits 1 under Windows PowerShell 5.1. The host-reachable adapter URL
# is [ai_adapter] url in <file>, else in ai-chain.toml next to this script when that file exists,
# else http://localhost:8080 (ADR-014). deploy/site/pc/site.toml holds the in-Compose URL and is
# not read. Reads no environment variables. Never opens a secret file: the adapter reads its own
# keys. Inputs are fixed synthetic samples. Writes one CSV row of metadata per call (no prompt or
# response bodies) to evidence/U2.13/calls-windows.csv, overwritten each run.
#
# Prints one "PASS <case>" or "FAIL <case>: <reason>" line per check. Exit 0 when all pass, 1 when
# any fails, 2 on bad arguments or a missing --config file. When GET <url>/healthz gives no 200
# within 2 s, prints one "SKIP U2.13 ai-chain smoke: <reason>" line and exits 0.
if ($PSVersionTable.PSVersion.Major -lt 7) {
    [Console]::Error.WriteLine("ai-chain.ps1: PowerShell 7 or later is required (found $($PSVersionTable.PSVersion)). Install PowerShell 7 (pwsh) and re-run: pwsh -File ops\smoke\ai-chain.ps1")
    exit 1
}
$ErrorActionPreference = 'Stop'

$Root = (Resolve-Path (Join-Path $PSScriptRoot '..' '..')).Path
$Config = Join-Path $PSScriptRoot 'ai-chain.toml'
$DefaultUrl = 'http://localhost:8080'
$Csv = Join-Path $Root 'evidence' 'U2.13' 'calls-windows.csv'

if ($args.Count -eq 2 -and $args[0] -eq '--config') {
    $Config = $args[1]
    if (-not (Test-Path -LiteralPath $Config -PathType Leaf)) {
        [Console]::Error.WriteLine("ai-chain.ps1: config $Config not found")
        exit 2
    }
} elseif ($args.Count -ne 0) {
    [Console]::Error.WriteLine('usage: pwsh -File ops\smoke\ai-chain.ps1 [--config <file>]')
    exit 2
}

$Luna = 'openai:gpt-6-luna'
$Haiku = 'claude:haiku'
$Local = 'local'
$Chain = @($Luna, $Haiku, $Local)
$CloudWindowMs = 5450
$TaskMs = 20000
$ReserveMs = 2150
$PromptVer = 'v1'
$SchemaVer = 'v1'
$DefaultChain = '[{"provider":"openai:gpt-6-luna","cap_ms":3000},{"provider":"claude:haiku","cap_ms":null},{"provider":"local","cap_ms":null}]'
$FallChain = '[{"provider":"openai:gpt-6-luna","cap_ms":1},{"provider":"claude:haiku","cap_ms":null},{"provider":"local","cap_ms":null}]'
$LocalChain = '[{"provider":"local","cap_ms":null}]'
$Inputs = @{
    wa_intent     = @{ text = 'SMOKE 1 PETI 100000' }
    doc_extract   = @{ text = 'SMOKE INVOICE 0001 ITEM PETI QTY 1 RATE 100000' }
    allot_extract = @{ text = 'SMOKE ALLOTMENT 0001 PETI 1 LOT A' }
}

function Skip([string]$Reason) {
    Write-Output "SKIP U2.13 ai-chain smoke: $Reason"
    exit 0
}

$Url = $null
if (Test-Path -LiteralPath $Config -PathType Leaf) {
    $section = ''
    foreach ($line in Get-Content -LiteralPath $Config) {
        $t = $line.Trim()
        if ($t.StartsWith('[')) { $section = $t -replace '\s', ''; continue }
        if ($section -eq '[ai_adapter]' -and $t -match '^url\s*=\s*"?([^"]*)"?\s*$') { $Url = $Matches[1]; break }
    }
}
if (-not $Url) { $Url = $DefaultUrl }
$Url = $Url.TrimEnd('/')
try {
    $health = Invoke-WebRequest -Uri "$Url/healthz" -TimeoutSec 2 -SkipHttpErrorCheck
    if ($health.StatusCode -ne 200) { Skip "GET $Url/healthz gave no 200 within 2 s (HTTP $($health.StatusCode))" }
} catch {
    Skip "GET $Url/healthz gave no 200 within 2 s ($($_.Exception.Message))"
}

$Clock = [Diagnostics.Stopwatch]::StartNew()
$Fails = 0
function NowMs { [int64]$Clock.ElapsedMilliseconds }
function LocalDeadline([int64]$Start) { [Math]::Max(0, [Math]::Min(12000, $Start + $TaskMs - (NowMs) - $ReserveMs)) }
function Key([string]$Case) { "smoke:u2.13:ps:${Case}:$([DateTime]::UtcNow.Ticks)" }

function Build([string]$Job, [string]$ChainJson, [string]$ClaimKey, [int]$AttemptId, [int64]$CloudWindow, [int64]$LocalDeadlineMs) {
    [ordered]@{
        job = $Job; prompt_ver = $PromptVer; schema_ver = $SchemaVer; input = $Inputs[$Job]; ctx = @{}
        chain = @($ChainJson | ConvertFrom-Json); claim_key = $ClaimKey; attempt_id = $AttemptId
        cloud_window_ms = $CloudWindow; local_deadline_ms = $LocalDeadlineMs
    }
}

# One POST in its own thread job, started after DelayMs; the job returns the request, HTTP code,
# body and client wall time.
function Post($Req, [int]$DelayMs = 0) {
    Start-ThreadJob -ArgumentList $Url, $Req, $DelayMs -ScriptBlock {
        param($Url, $Req, $DelayMs)
        if ($DelayMs -gt 0) { Start-Sleep -Milliseconds $DelayMs }
        $body = $Req | ConvertTo-Json -Depth 8 -Compress
        $sw = [Diagnostics.Stopwatch]::StartNew()
        try {
            $r = Invoke-WebRequest -Uri "$Url/v1/extract" -Method Post -ContentType 'application/json' -Body $body -TimeoutSec 30 -SkipHttpErrorCheck
            $code = [int]$r.StatusCode
            $content = [string]$r.Content
        } catch {
            $code = 0
            $content = ''
        }
        [pscustomobject]@{ Req = $Req; Code = $code; Body = $content; Wall = [int64]$sw.ElapsedMilliseconds }
    }
}

function Await($Jobs) { $Jobs | Wait-Job | Receive-Job; $Jobs | Remove-Job }

function Attempts($Resp) {
    @($Resp.attempts | ForEach-Object { [pscustomobject]@{ P = [string]$_.provider; O = [string]$_.outcome; Ms = [int64]$_.ms } })
}

function AttemptsText($Resp) { (Attempts $Resp | ForEach-Object { "$($_.P):$($_.O):$($_.Ms)" }) -join '|' }

function Timing($Req, $Resp, [int64]$Wall) {
    $cw = [int64]$Req.cloud_window_ms
    $ld = [int64]$Req.local_deadline_ms
    $att = Attempts $Resp
    $cloud = [int64](($att | Where-Object { $_.P -ne $Local -and $_.O -ne 'skipped' } | Measure-Object -Property Ms -Sum).Sum)
    if ($cloud -gt $cw + 50) { return "cloud ms $cloud over window $cw + 50" }
    $s1 = [int64](($att | Where-Object { $_.P -eq $Luna } | Select-Object -First 1).Ms)
    if ($s1 -gt 3050) { return "$Luna ms $s1 over 3050" }
    if (($att | Where-Object { $_.P -eq $Haiku -and $_.O -ne 'skipped' }) -and ($cw - $s1 -lt 1000)) { return "$Haiku ran with $($cw - $s1) ms left" }
    foreach ($a in ($att | Where-Object { $_.P -eq $Local -and $_.O -ne 'skipped' })) {
        if ($a.Ms -gt $ld + 50) { return "local ms $($a.Ms) over deadline $ld + 50" }
    }
    if ($Wall -gt $cw + $ld + 200) { return "wall $Wall ms over $($cw + $ld + 200)" }
    $null
}

# Finish <case> <result> <kind>: record the CSV row and run the checks for one call.
function Finish([string]$Case, $Res, [string]$Kind) {
    $resp = $null
    if ($Res.Code -eq 200) { try { $resp = $Res.Body | ConvertFrom-Json } catch { $resp = $null } }
    if ($null -eq $resp) {
        Write-Output "FAIL ${Case}: POST /v1/extract gave HTTP $($Res.Code)"
        $script:Fails++
        return
    }
    $req = $Res.Req
    $cols = @($Case, $req.job, $req.claim_key, $req.attempt_id, $resp.status, $resp.provider, $resp.model,
        $resp.latency_ms, $resp.queue_ms, (AttemptsText $resp)) | ForEach-Object { ([string]$_) -replace ',', ';' }
    Add-Content -LiteralPath $Csv -Value ($cols -join ',')
    $att = Attempts $resp
    $pairs = @($att | ForEach-Object { "$($_.P)/$($_.O)" })
    $why = $null
    switch ($Kind) {
        'default' {
            $order = @($att | ForEach-Object { $_.P })
            if ($resp.status -ne 'ok') { $why = "status $($resp.status)" }
            elseif ($null -eq $resp.json) { $why = 'json is null' }
            elseif ($resp.provider -eq 'mock') { $why = 'provider is mock' }
            elseif ($att.Count -eq 0 -or $att.Count -gt 3 -or (($order -join ',') -ne ($Chain[0..($att.Count - 1)] -join ','))) {
                $why = "attempts not an in-order chain prefix: $(AttemptsText $resp)"
            }
        }
        'fall' {
            if ((($pairs | Select-Object -First 2) -join ',') -ne "$Luna/timeout,$Haiku/ok") { $why = "attempts $(AttemptsText $resp)" }
        }
        'local' {
            if (($pairs -join ',') -ne "$Luna/skipped,$Haiku/skipped,$Local/ok") { $why = "attempts $(AttemptsText $resp)" }
        }
        'cloudbusy' {
            if (-not ($att | Where-Object { $_.P -ne $Local -and $_.O -eq 'busy' })) { $why = "3rd call has no busy cloud attempt: $(AttemptsText $resp)" }
        }
        'localbusy' {
            if ($pairs -notcontains "$Local/busy") { $why = "2nd call local not busy: $(AttemptsText $resp)" }
        }
        'fenced' {
            if (-not ($att | Where-Object { $_.O -eq 'fenced' })) { $why = "no fenced attempt: $(AttemptsText $resp)" }
            elseif ($resp.status -eq 'ok') { $why = 'fenced call gave status ok' }
        }
    }
    if ($null -eq $why -and $Kind -ne 'fenced') { $why = Timing $req $resp $Res.Wall }
    if ($why) {
        Write-Output "FAIL ${Case}: $why"
        $script:Fails++
    } else {
        Write-Output "PASS $Case"
    }
}

New-Item -ItemType Directory -Force -Path (Split-Path $Csv) | Out-Null
Set-Content -LiteralPath $Csv -Value 'case,job,claim_key,attempt_id,status,provider,model,latency_ms,queue_ms,attempts'

# (a) Jobs A, B, C once each with the default chain.
foreach ($job in 'wa_intent', 'doc_extract', 'allot_extract') {
    $start = NowMs
    $res = Await (Post (Build $job $DefaultChain (Key "a-$job") 1 $CloudWindowMs (LocalDeadline $start)))
    Finish 'a' $res 'default'
}

# (b) Fall-through (AT-FR-120-a): step 1 cap_ms 1.
$start = NowMs
$res = Await (Post (Build 'wa_intent' $FallChain (Key 'b') 1 $CloudWindowMs (LocalDeadline $start)))
Finish 'b' $res 'fall'

# (c) Local path: cloud_window_ms 500 skips both cloud steps.
$start = NowMs
$res = Await (Post (Build 'wa_intent' $DefaultChain (Key 'c') 1 500 (LocalDeadline $start)))
Finish 'c' $res 'local'

# (d) Cloud permits: two calls, then a 3rd ~100 ms later with cloud_window_ms 1500.
$start = NowMs
$ld = LocalDeadline $start
$d1 = Post (Build 'wa_intent' $DefaultChain (Key 'd1') 1 $CloudWindowMs $ld)
$d2 = Post (Build 'wa_intent' $DefaultChain (Key 'd2') 1 $CloudWindowMs $ld)
$d3 = Post (Build 'wa_intent' $DefaultChain (Key 'd3') 1 1500 $ld) 100
Finish 'd' (Await $d1) 'none'
Finish 'd' (Await $d2) 'none'
Finish 'd' (Await $d3) 'cloudbusy'

# (e) Local permit: local-only chain, 2nd call ~100 ms later with local_deadline_ms 1500.
$start = NowMs
$e1 = Post (Build 'wa_intent' $LocalChain (Key 'e1') 1 0 (LocalDeadline $start))
$e2 = Post (Build 'wa_intent' $LocalChain (Key 'e2') 1 0 1500) 100
Finish 'e' (Await $e1) 'none'
Finish 'e' (Await $e2) 'localbusy'

# (f) Fence: attempt_id 2 on claim_key K, then attempt_id 1 on K after it returns.
$start = NowMs
$k = Key 'f'
$res = Await (Post (Build 'wa_intent' $DefaultChain $k 2 $CloudWindowMs (LocalDeadline $start)))
Finish 'f' $res 'none'
$res = Await (Post (Build 'wa_intent' $DefaultChain $k 1 $CloudWindowMs (LocalDeadline $start)))
Finish 'f' $res 'fenced'

$runMs = NowMs
if ($runMs -le 180000) {
    Write-Output "PASS run-time: $runMs ms <= 180000"
} else {
    Write-Output "FAIL run-time: $runMs ms over 180000"
    $Fails++
}

if ($Fails -gt 0) {
    Write-Output "ai-chain smoke: $Fails check(s) failed"
    exit 1
}
Write-Output 'ai-chain smoke: all checks passed'
exit 0

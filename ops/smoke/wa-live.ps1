# wa-bridge <-> core live smoke (U2.12, M31; 04-lld/02-w2-wiring.md §4). Test name: wa_bridge_core_live_smoke.
#
# Injects one code-path booking message through the GOWA stub (the stub POSTs it to the bridge
# webhook, as GOWA does), then checks the stub recorded the bridge's eyes reaction and the reply,
# with the reply within -BudgetMs of the stub's t0 (NFR-1 code path). Same behaviour as wa-live.sh.
#
# Usage: pwsh -File ops\smoke\wa-live.ps1 [-CoreUrl URL] [-GowaUrl URL] [-Chat JID] [-Text TEXT]
#                                         [-BudgetMs N] [-Log FILE]
#   -CoreUrl   core base URL, checked with GET /readyz   (default http://127.0.0.1:18080)
#   -GowaUrl   toolaah-gowa-stub base URL                (default http://127.0.0.1:18083)
#   -Chat      chat JID of the injected message          (default 919800000001@s.whatsapp.net)
#   -Text      message text, a code-path booking         (default "b 10 kg 7500")
#   -BudgetMs  t0 -> reply limit in ms                   (default 6000)
#   -Log       log file                                  (default evidence\U2.12\smoke-windows.log)
#
# Sends go only to the GOWA stub: the script uses its /test/* control routes, which a real GOWA
# does not have, so no real WhatsApp chat is reached unless such a target is passed on purpose.
# Reads no environment variables and no secret file. Runs on pwsh 7 and Windows PowerShell 5.1.
# Prints "wa_bridge_core_live_smoke: PASS" or "wa_bridge_core_live_smoke: FAIL <reason>";
# exits 0 only on PASS.
param(
  [string]$CoreUrl = 'http://127.0.0.1:18080',
  [string]$GowaUrl = 'http://127.0.0.1:18083',
  [string]$Chat = '919800000001@s.whatsapp.net',
  [string]$Text = 'b 10 kg 7500',
  [ValidateRange(0, [int]::MaxValue)][int]$BudgetMs = 6000,
  [string]$Log = 'evidence\U2.12\smoke-windows.log'
)
$ErrorActionPreference = 'Stop'
$Eyes = [char]::ConvertFromUtf32(0x1F440)

$dir = Split-Path -Parent $Log
if ($dir) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
Set-Content -Path $Log -Value $null -Encoding UTF8
function Write-Log([string]$Line) { Add-Content -Path $Log -Value $Line -Encoding UTF8 }
function Finish([string]$Result) {
  $line = "wa_bridge_core_live_smoke: $Result"
  Write-Log $line
  Write-Output $line
  if ($Result -eq 'PASS') { exit 0 } else { exit 1 }
}
function Invoke-Json([string]$Method, [string]$Uri, $Body, [int]$TimeoutSec = 3) {
  $req = @{ Method = $Method; Uri = $Uri; TimeoutSec = $TimeoutSec; UseBasicParsing = $true }
  if ($null -ne $Body) {
    $req.ContentType = 'application/json; charset=utf-8'
    $req.Body = [Text.Encoding]::UTF8.GetBytes(($Body | ConvertTo-Json -Depth 6 -Compress))
  }
  $r = Invoke-WebRequest @req
  $text = [Text.Encoding]::UTF8.GetString($r.RawContentStream.ToArray())
  return @{ Status = [int]$r.StatusCode; Raw = $text; Json = ($text | ConvertFrom-Json) }
}
# pwsh 7 turns ISO strings into DateTime while parsing JSON; 5.1 keeps strings.
function ConvertTo-Instant($Value) {
  if ($Value -is [DateTime]) { return [DateTimeOffset]$Value }
  return [DateTimeOffset]::Parse([string]$Value, [Globalization.CultureInfo]::InvariantCulture)
}

Write-Log ('date: ' + [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ'))
Write-Log ('os: ' + [Environment]::OSVersion.VersionString + ' / PowerShell ' + $PSVersionTable.PSVersion)
Write-Log "core: $CoreUrl  gowa-stub: $GowaUrl  budget_ms: $BudgetMs"

# 1 Stack up?
foreach ($probe in @("$CoreUrl/readyz", "$GowaUrl/healthz")) {
  try {
    $code = (Invoke-WebRequest -Uri $probe -TimeoutSec 3 -UseBasicParsing).StatusCode
  } catch {
    $code = 'no connection'
    if ($_.Exception.Response) { $code = [int]$_.Exception.Response.StatusCode }
  }
  Write-Log "GET $probe -> $code"
  if ("$code" -ne '200') { Finish "FAIL stack not up: $probe answered $code" }
}

# 2 Inject one message through the stub.
try {
  Invoke-WebRequest -Method Post -Uri "$GowaUrl/test/reset" -TimeoutSec 3 -UseBasicParsing | Out-Null
  $bytes = New-Object byte[] 8
  [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
  $msgId = 'SMOKE' + (($bytes | ForEach-Object { $_.ToString('X2') }) -join '')
  $payload = @{ payload = @{
      chat_id = $Chat; sender_id = $Chat
      timestamp = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
      message = @{ id = $msgId; text = $Text }
    } }
  $inject = Invoke-Json Post "$GowaUrl/test/webhook" $payload 10
} catch {
  Finish "FAIL webhook injection failed: $($_.Exception.Message)"
}
Write-Log "POST /test/webhook msg_id=$msgId -> $($inject.Raw)"
if ($inject.Json.bridge_status -ne 200) { Finish "FAIL webhook not accepted by the bridge (bridge_status=$($inject.Json.bridge_status))" }
$t0 = ConvertTo-Instant $inject.Json.t0

# 3 Wait for eyes and the reply, up to the budget plus 1 s of polling slack.
$verdict = 'WAIT'
$sendsRaw = ''
for ($i = 0; $i -lt [math]::Floor(($BudgetMs + 1000) / 250); $i++) {
  try {
    $sends = Invoke-Json Get "$GowaUrl/test/sends" $null
    $sendsRaw = $sends.Raw
    $records = @($sends.Json)
    $eyesRec = $records | Where-Object { $_.kind -eq 'reaction' -and $_.fields.message_id -eq $msgId -and $_.fields.emoji -eq $Eyes } | Select-Object -First 1
    $reply = $records | Where-Object { $_.kind -eq 'text' -and $_.fields.reply_message_id -eq $msgId } | Select-Object -First 1
    if ($eyesRec -and $reply) {
      $ms = [int]((ConvertTo-Instant $reply.received_at) - $t0).TotalMilliseconds
      if ($ms -le $BudgetMs) { $verdict = "PASS reply_ms=$ms" } else { $verdict = "FAIL reply after $ms ms > $BudgetMs ms" }
      break
    }
    $verdict = "WAIT eyes=$([bool]$eyesRec) reply=$([bool]$reply)"
  } catch {
    $verdict = 'WAIT sends not readable'
  }
  Start-Sleep -Milliseconds 250
}
Write-Log "GET /test/sends -> $sendsRaw"
Write-Log "check: $verdict"
if ($verdict -like 'PASS*') { Finish 'PASS' }
if ($verdict -like 'FAIL*') { Finish $verdict }
Finish ("FAIL no eyes and reply within $BudgetMs ms (" + ($verdict -replace '^WAIT ?', '') + ')')

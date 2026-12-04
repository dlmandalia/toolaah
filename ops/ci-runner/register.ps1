#Requires -Version 7.0
# Registers the PC as the toolaah Windows self-hosted runner (U2.20, M33; 04-lld/02-w2-ops.md §5):
# a GitHub Actions runner installed as a Windows service with label win-pc, running as a dedicated
# local user that is not an administrator. Used by .github/workflows/ci-win-selfhosted.yml.
#
# Run elevated (operator steps: evidence/U2.20/operator.md):
#   pwsh -File ops\ci-runner\register.ps1 [-ServiceUser toolaah-ci] [-RunnerRoot C:\actions-runner-toolaah]
#        [-TokenFile <path outside the repo>] [-ReadyzUrl http://127.0.0.1:8080/readyz] [-RunnerName <name>]
# The registration token and the service user password come only from -TokenFile or a
# Read-Host -AsSecureString prompt. They are never written to a file, an environment variable or
# the console, and the script never starts a transcript. A second run on a configured runner root
# (.runner present) only makes sure the service starts automatically and is running.
[CmdletBinding()]
param(
    [string]$ServiceUser = 'toolaah-ci',
    [string]$RunnerRoot = 'C:\actions-runner-toolaah',
    [string]$TokenFile,
    [string]$ReadyzUrl = 'http://127.0.0.1:8080/readyz',
    [string]$RunnerName = [Environment]::MachineName
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoUrl = 'https://github.com/dlmandalia/toolaah'
$RunnerLabel = 'win-pc'
$RunnerVersion = '2.338.2'
$RunnerSha256 = 'a1f17aa987fc8158bc7521d284912267a0d01b7c2c4684b33c86783b5e8221cc'
$RunnerZipUrl = "https://github.com/actions/runner/releases/download/v$RunnerVersion/actions-runner-win-x64-$RunnerVersion.zip"
$GuardDir = 'C:\toolaah-ci'
$GuardFile = Join-Path $GuardDir 'readyz-url.txt'
$AdministratorsSid = 'S-1-5-32-544'
$SystemSid = 'S-1-5-18'
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path

function Fail([string]$Message) {
    Write-Host "register.ps1: $Message" -ForegroundColor Red
    exit 1
}

function Test-UnderPath([string]$Path, [string]$Root) {
    $full = [IO.Path]::GetFullPath($Path).TrimEnd('\') + '\'
    $rootFull = [IO.Path]::GetFullPath($Root).TrimEnd('\') + '\'
    return $full.StartsWith($rootFull, [StringComparison]::OrdinalIgnoreCase)
}

function Test-InGitCheckout([string]$Path) {
    $dir = [IO.Path]::GetFullPath($Path)
    while ($dir) {
        if (Test-Path -LiteralPath (Join-Path $dir '.git')) { return $true }
        $dir = Split-Path -Parent $dir
    }
    return $false
}

function ConvertTo-PlainText([securestring]$Value) {
    return ConvertFrom-SecureString -SecureString $Value -AsPlainText
}

function Get-RunnerServiceName {
    $serviceFile = Join-Path $RunnerRoot '.service'
    if (Test-Path -LiteralPath $serviceFile) {
        return (Get-Content -LiteralPath $serviceFile -TotalCount 1).Trim()
    }
    $services = @(Get-Service -Name 'actions.runner.*' -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -like 'actions.runner.dlmandalia-toolaah.*' })
    if ($services.Count -ne 1) { Fail "cannot find the runner service for $RunnerRoot (.service file missing)." }
    return $services[0].Name
}

function Confirm-RunnerService {
    $name = Get-RunnerServiceName
    Set-Service -Name $name -StartupType Automatic
    if ((Get-Service -Name $name).Status -ne 'Running') { Start-Service -Name $name }
    Write-Host "Runner service $name is set to start automatically and is running."
}

# 1. Prerequisites. Nothing is changed until all of them pass.
if ($PSVersionTable.PSEdition -ne 'Core') { Fail 'run this script with PowerShell 7 (pwsh), not Windows PowerShell.' }
$principal = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Fail 'run this script from an elevated pwsh session (Run as administrator).'
}
$missing = @()
foreach ($tool in 'git', 'cargo', 'cargo-nextest', 'node', 'npm', 'docker') {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
        Write-Host "register.ps1: missing prerequisite: $tool is not on PATH." -ForegroundColor Red
        $missing += $tool
    }
}
if (-not (Get-LocalGroup -Name 'docker-users' -ErrorAction SilentlyContinue)) {
    Write-Host 'register.ps1: missing prerequisite: local group docker-users (install Docker Desktop).' -ForegroundColor Red
    $missing += 'docker-users'
}
if ($missing.Count -gt 0) { Fail "missing prerequisites: $($missing -join ', '). Nothing was changed." }

$uri = $null
if (-not [Uri]::TryCreate($ReadyzUrl, [UriKind]::Absolute, [ref]$uri) -or $uri.Scheme -notin 'http', 'https') {
    Fail "-ReadyzUrl '$ReadyzUrl' is not an absolute http(s) URL."
}
if ((Test-UnderPath $RunnerRoot $RepoRoot) -or (Test-InGitCheckout $RunnerRoot)) {
    Fail "-RunnerRoot $RunnerRoot is inside a repo checkout; use a folder outside any checkout."
}
if ($TokenFile) {
    if (-not (Test-Path -LiteralPath $TokenFile -PathType Leaf)) { Fail "-TokenFile $TokenFile does not exist." }
    if ((Test-UnderPath $TokenFile $RepoRoot) -or (Test-InGitCheckout (Split-Path -Parent ([IO.Path]::GetFullPath($TokenFile))))) {
        Fail "-TokenFile $TokenFile is inside a repo checkout; keep it outside the repo."
    }
}

# 2. Service user: a dedicated local user that must not be in Administrators.
$newUserPassword = $null
$user = Get-LocalUser -Name $ServiceUser -ErrorAction SilentlyContinue
if (-not $user) {
    $newUserPassword = Read-Host -AsSecureString "Password for the new local user $ServiceUser"
    $user = New-LocalUser -Name $ServiceUser -Password $newUserPassword -PasswordNeverExpires `
        -UserMayNotChangePassword -AccountNeverExpires -Description 'toolaah GitHub Actions runner (U2.20)'
    Write-Host "Created local user $ServiceUser."
}
$admins = @(Get-LocalGroupMember -SID $AdministratorsSid)
if ($admins | Where-Object { $_.SID -eq $user.SID }) {
    Fail "$ServiceUser is a member of the local Administrators group; jobs must not run as an administrator. Remove it from Administrators and run again."
}
if (-not (Get-LocalGroupMember -Group 'docker-users' | Where-Object { $_.SID -eq $user.SID })) {
    Add-LocalGroupMember -Group 'docker-users' -Member $ServiceUser
    Write-Host "Added $ServiceUser to docker-users."
}

# 3. Guard config outside the repo: the service user can read it but not write it.
New-Item -ItemType Directory -Path $GuardDir -Force | Out-Null
Set-Content -LiteralPath $GuardFile -Value $ReadyzUrl -Encoding ascii
& icacls $GuardDir /inheritance:r /grant:r "*${AdministratorsSid}:(OI)(CI)F" "*${SystemSid}:(OI)(CI)F" "${ServiceUser}:(OI)(CI)RX" | Out-Null
if ($LASTEXITCODE -ne 0) { Fail "icacls failed on $GuardDir." }
& icacls $GuardFile /reset | Out-Null
if ($LASTEXITCODE -ne 0) { Fail "icacls failed on $GuardFile." }
Write-Host "Wrote $GuardFile ($ReadyzUrl); $ServiceUser has read-only access."

# 4. Already registered: never configure a second runner or service.
if (Test-Path -LiteralPath (Join-Path $RunnerRoot '.runner')) {
    Confirm-RunnerService
    Write-Host "Runner in $RunnerRoot is already registered; nothing else to do."
    exit 0
}

# 5. Download the pinned runner and check its SHA-256 before extracting.
$zip = Join-Path ([IO.Path]::GetTempPath()) "actions-runner-win-x64-$RunnerVersion.zip"
Invoke-WebRequest -Uri $RunnerZipUrl -OutFile $zip -UseBasicParsing
$hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
if ($hash -ne $RunnerSha256) {
    Remove-Item -LiteralPath $zip -Force
    Fail "SHA256 mismatch for actions-runner-win-x64-$RunnerVersion.zip: got $hash, pinned $RunnerSha256. Aborted."
}
New-Item -ItemType Directory -Path $RunnerRoot -Force | Out-Null
Expand-Archive -LiteralPath $zip -DestinationPath $RunnerRoot -Force
Remove-Item -LiteralPath $zip -Force

# 6. Secrets, held in memory only for the config.cmd call.
if ($TokenFile) {
    $registration = (Get-Content -LiteralPath $TokenFile -TotalCount 1).Trim()
} else {
    $registration = ConvertTo-PlainText (Read-Host -AsSecureString 'Runner registration token (repo Settings > Actions > Runners > New self-hosted runner)')
}
if ($newUserPassword) {
    $logon = ConvertTo-PlainText $newUserPassword
} else {
    $logon = ConvertTo-PlainText (Read-Host -AsSecureString "Password of the local user $ServiceUser")
}
if (-not $registration -or -not $logon) { Fail 'the registration token and the password must not be empty.' }

# 7. Configure the runner as a Windows service logged on as the service user.
Push-Location $RunnerRoot
try {
    & .\config.cmd --unattended --url $RepoUrl --token $registration --name $RunnerName `
        --labels $RunnerLabel --work _work --runasservice `
        --windowslogonaccount ".\$ServiceUser" --windowslogonpassword $logon
    $configExit = $LASTEXITCODE
} finally {
    Pop-Location
    $registration = $null
    $logon = $null
    $newUserPassword = $null
}
if ($configExit -ne 0) { Fail "config.cmd failed with exit code $configExit." }

Confirm-RunnerService
Write-Host "Registered runner $RunnerName with label $RunnerLabel in $RunnerRoot as $ServiceUser."

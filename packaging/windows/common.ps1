# U4.01 shared logic for the Windows package scripts (M33; spec prod rules 1-8).
#
# Dot-sourced by install.ps1, start.ps1, stop.ps1, status.ps1, uninstall.ps1, backup.ps1,
# restore.ps1 and new-secrets.ps1. Runs on Windows PowerShell 5.1 and PowerShell 7, so it uses
# no 7-only syntax. Reads no env vars (ADR-014): the default install dir comes from
# [Environment]::GetFolderPath and the host name from [Environment]::MachineName.
#
# Every host fact (host names, elevation, user SID) and every call to sc.exe or icacls.exe is
# passed in by Invoke-ToolaahEntry, so ops/package/test.ps1 runs the same functions against a
# fake service manager in temp dirs: no UAC prompt and no real service in any test.
#
# Exit codes: 0 done, 2 usage, 3 preflight refused (nothing changed), 4 an action failed.

Set-StrictMode -Version 2.0

$script:ProdHosts = @('WIN-TVJFV24LUKT')
$script:G8RecordName = 'G8-GO.txt'
$script:G8RecordLine = '^G8 GO [0-9]{4}-[0-9]{2}-[0-9]{2} \S.*$'
$script:MarkerName = 'toolaah-install.json'
$script:KeptDirs = @('data', 'backups', 'secrets')
$script:GeneratedSecrets = @('pg_app_password', 'pg_mon_password', 'core_bridge_token')
$script:Pwsh7Version = '7.6.11'
$script:Pwsh7Url = 'https://github.com/PowerShell/PowerShell/releases/download/v7.6.11/PowerShell-7.6.11-win-x64.zip'
$script:Pwsh7Sha256 = '6be9b24d7675e053209e4c7a388f01524d95c8eb083523b45ee40523d91a463a'
$script:OnWindows = [Environment]::OSVersion.Platform -eq [PlatformID]::Win32NT
$script:ScNotFound = 1060

$script:Usage = @{
    'install'     = 'install.ps1 [--install-dir DIR] [--service-name NAME] [--site-config FILE] [--dry-run]'
    'start'       = 'start.ps1 [--install-dir DIR]'
    'stop'        = 'stop.ps1 [--install-dir DIR]'
    'status'      = 'status.ps1 [--install-dir DIR]'
    'uninstall'   = 'uninstall.ps1 [--install-dir DIR] [--purge-data] [--dry-run]'
    'backup'      = 'backup.ps1 [--install-dir DIR]'
    'restore'     = 'restore.ps1 --backup FILE [--install-dir DIR]'
    'new-secrets' = 'new-secrets.ps1 [--install-dir DIR]'
}
$script:Options = @{
    'install'     = @('--install-dir', '--service-name', '--site-config', '--dry-run')
    'start'       = @('--install-dir')
    'stop'        = @('--install-dir')
    'status'      = @('--install-dir')
    'uninstall'   = @('--install-dir', '--purge-data', '--dry-run')
    'backup'      = @('--install-dir')
    'restore'     = @('--install-dir', '--backup')
    'new-secrets' = @('--install-dir')
}
$script:Switches = @('--dry-run', '--purge-data')

function Get-ToolaahDefaultInstallDir {
    Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'toolaah'
}

function Read-ToolaahArgs {
    # Parses GNU-style options. Every option must be typed in full: PowerShell's own parameter
    # binding would accept a prefix such as -Purge, so the scripts take $args as-is instead.
    param([string]$Command, [string[]]$Argv)
    $Argv = @($Argv)
    $o = @{ 'install-dir' = (Get-ToolaahDefaultInstallDir); 'service-name' = 'toolaah'; 'site-config' = '';
        'backup' = ''; 'dry-run' = $false; 'purge-data' = $false }
    $allowed = $script:Options[$Command]
    $i = 0
    while ($i -lt $Argv.Count) {
        $a = $Argv[$i]
        if ($allowed -notcontains $a) { throw "unknown option: $(Format-ToolaahShown $a)" }
        if ($script:Switches -contains $a) {
            $o[$a.Substring(2)] = $true
            $i++
            continue
        }
        if ($i + 1 -ge $Argv.Count -or $Argv[$i + 1] -eq '') { throw "missing value for $a" }
        $o[$a.Substring(2)] = $Argv[$i + 1]
        $i += 2
    }
    if ($Command -eq 'restore' -and $o['backup'] -eq '') { throw 'missing --backup FILE' }
    $o
}

function Format-ToolaahShown {
    # A value as shown in a message: control characters removed.
    param([string]$Value)
    $Value -replace '[\x00-\x1f\x7f]', ''
}

function Write-ToolaahLine {
    # To the host, not the pipeline, so the functions return only their exit code.
    param([string]$Text)
    Write-Host $Text
}

function Test-ToolaahServiceName {
    param([string]$Name)
    $Name.Length -le 64 -and $Name -cmatch '^toolaah(-[a-z0-9]+)*$'
}

function Get-ToolaahSitePort {
    # The [http] port from a site.toml, or 0 when it has none.
    param([string]$Path)
    $section = ''
    foreach ($line in Get-Content -LiteralPath $Path) {
        if ($line -match '^\s*\[([^\]]+)\]\s*(#.*)?$') { $section = $Matches[1].Trim(); continue }
        if ($section -eq 'http' -and $line -match '^\s*port\s*=\s*([0-9]+)\s*(#.*)?$') { return [int]$Matches[1] }
    }
    0
}

function Test-ToolaahPortFree {
    # True when the port can be bound on both 127.0.0.1 and every address.
    param([int]$Port)
    foreach ($ip in @([Net.IPAddress]::Loopback, [Net.IPAddress]::Any)) {
        $l = New-Object Net.Sockets.TcpListener($ip, $Port)
        try { $l.Start() } catch { return $false } finally { $l.Stop() }
    }
    $true
}

function Get-ToolaahServiceState {
    # 'absent', or the state word from `sc.exe query` (RUNNING, STOPPED, ...).
    param([string]$Name, [scriptblock]$Sys)
    $r = & $Sys 'sc.exe' @('query', $Name)
    if ($r.Code -eq $script:ScNotFound) { return 'absent' }
    if ($r.Code -ne 0) { throw "sc.exe query $Name failed ($($r.Code))" }
    if ($r.Out -match 'STATE\s*:\s*[0-9]+\s+([A-Z_]+)') { return $Matches[1] }
    throw "sc.exe query $($Name): no STATE line"
}

function Test-ToolaahG8Record {
    param([string]$PackageDir)
    $f = Join-Path $PackageDir $script:G8RecordName
    if (-not (Test-Path -LiteralPath $f -PathType Leaf)) { return $false }
    $first = Get-Content -LiteralPath $f -TotalCount 1
    [bool]($first -cmatch $script:G8RecordLine)
}

function Get-ToolaahPackageFiles {
    # Reads SHA256SUMS ("<hex>  <path>", / separators) and checks every listed file.
    param([string]$PackageDir)
    $sums = Join-Path $PackageDir 'SHA256SUMS'
    if (-not (Test-Path -LiteralPath $sums -PathType Leaf)) { throw 'SHA256SUMS is missing from the package folder' }
    $files = @()
    foreach ($line in Get-Content -LiteralPath $sums) {
        if ($line -notmatch '^([0-9a-f]{64})  ([A-Za-z0-9._/-]+)$') { throw "SHA256SUMS has a bad line: $(Format-ToolaahShown $line)" }
        $hash = $Matches[1]
        $rel = $Matches[2]
        if ($rel -match '(^|/)\.\.(/|$)') { throw "SHA256SUMS names a path outside the package: $rel" }
        $p = Join-Path $PackageDir ($rel -replace '/', [IO.Path]::DirectorySeparatorChar)
        if (-not (Test-Path -LiteralPath $p -PathType Leaf)) { throw "package file missing: $rel" }
        if ((Get-FileHash -LiteralPath $p -Algorithm SHA256).Hash.ToLower() -ne $hash) { throw "package file changed: $rel" }
        $files += $rel
    }
    if ($files.Count -eq 0) { throw 'SHA256SUMS lists no files' }
    $files
}

function Get-ToolaahInstallKind {
    # 'none' (missing or empty), 'kept' (only kept data dirs and/or pwsh7), 'install' (has a
    # marker) or 'other'.
    param([string]$Dir)
    if (-not (Test-Path -LiteralPath $Dir)) { return 'none' }
    if (-not (Test-Path -LiteralPath $Dir -PathType Container)) { return 'other' }
    $names = @(Get-ChildItem -LiteralPath $Dir -Force | ForEach-Object { $_.Name })
    if ($names.Count -eq 0) { return 'none' }
    if ($names -contains $script:MarkerName) { return 'install' }
    foreach ($n in $names) { if (($script:KeptDirs + 'pwsh7') -notcontains $n) { return 'other' } }
    'kept'
}

function Read-ToolaahMarker {
    param([string]$Dir)
    $m = Get-Content -LiteralPath (Join-Path $Dir $script:MarkerName) -Raw | ConvertFrom-Json
    if (-not (Test-ToolaahServiceName $m.service)) { throw "$($script:MarkerName) names a bad service" }
    $m
}

function Invoke-ToolaahPreflight {
    # Read-only checks before install; returns a list of refusals (empty when all pass).
    param([hashtable]$Options, [string]$PackageDir, [string[]]$HostNames, [bool]$Elevated, [scriptblock]$Sys)
    $no = @()
    $prod = @($HostNames | Where-Object { $script:ProdHosts -contains $_.ToUpper() })
    if ($prod.Count -gt 0 -and -not (Test-ToolaahG8Record $PackageDir)) {
        $no += "host $($prod[0]) is the production PC: install only at the G8 step, with $($script:G8RecordName) in the package folder (CHECKLIST.md)"
    }
    $dir = $Options['install-dir']
    $kind = Get-ToolaahInstallKind $dir
    if ($kind -eq 'install') { $no += "an install already exists at $dir (run uninstall.ps1 first)" }
    if ($kind -eq 'other') { $no += "$dir exists and is not a toolaah install dir" }
    $svc = $Options['service-name']
    $state = Get-ToolaahServiceState $svc $Sys
    if ($state -ne 'absent') { $no += "the service $svc is already registered ($state)" }
    $site = $Options['site-config']
    if (-not (Test-Path -LiteralPath $site -PathType Leaf)) {
        $no += "site config not found: $site"
    } else {
        $port = Get-ToolaahSitePort $site
        if ($port -lt 1 -or $port -gt 65535) { $no += "site config has no [http] port: $site" }
        elseif (-not (Test-ToolaahPortFree $port)) { $no += "port $port (http.port in site.toml) is already in use" }
    }
    try { $null = Get-ToolaahPackageFiles $PackageDir } catch { $no += $_.Exception.Message }
    if (-not $Options['dry-run'] -and -not $Elevated) {
        $no += 'registering the service needs an elevated PowerShell: that is the one admin step, done at G8 with Dipen present (CHECKLIST.md); this script never asks for elevation itself'
    }
    $no
}

function Invoke-ToolaahStep {
    # Runs one action, or prints it as DRY-RUN.
    param([bool]$DryRun, [string]$Text, [scriptblock]$Action)
    if ($DryRun) { Write-ToolaahLine "DRY-RUN: $Text"; return }
    & $Action
}

function Invoke-ToolaahSys {
    # Runs a system tool through $Sys and throws on a non-zero exit.
    param([scriptblock]$Sys, [string]$Exe, [string[]]$Arguments)
    $r = & $Sys $Exe $Arguments
    if ($r.Code -ne 0) { throw "$Exe $($Arguments[0]) failed ($($r.Code)): $($r.Out.Trim())" }
}

function New-ToolaahSecret {
    # 32 random bytes as URL-safe base64 text (43 characters).
    $bytes = New-Object byte[] 32
    $rng = [Security.Cryptography.RandomNumberGenerator]::Create()
    try { $rng.GetBytes($bytes) } finally { $rng.Dispose() }
    [Convert]::ToBase64String($bytes).TrimEnd('=').Replace('+', '-').Replace('/', '_')
}

function Protect-ToolaahSecretDir {
    # Owner-only: on Windows the dir drops inherited ACEs and grants only the current user (by
    # SID), and its files inherit that; elsewhere (tests) mode 700.
    param([string]$Dir, [string]$UserSid, [scriptblock]$Sys)
    if ($script:OnWindows) {
        Invoke-ToolaahSys $Sys 'icacls.exe' @($Dir, '/inheritance:r', '/grant:r', "*$($UserSid):(OI)(CI)F")
    } else {
        [IO.File]::SetUnixFileMode($Dir, [IO.UnixFileMode]'UserRead, UserWrite, UserExecute')
    }
}

function Invoke-ToolaahNewSecrets {
    # Writes each generated secret that is missing; never overwrites one. Prints names only.
    param([string]$InstallDir, [bool]$DryRun, [string]$UserSid, [scriptblock]$Sys)
    $dir = Join-Path $InstallDir 'secrets'
    if (-not (Test-Path -LiteralPath $dir)) {
        Invoke-ToolaahStep $DryRun "mkdir $dir (owner-only)" {
            [void][IO.Directory]::CreateDirectory($dir)
            Protect-ToolaahSecretDir $dir $UserSid $Sys
        }
    }
    foreach ($name in $script:GeneratedSecrets) {
        $f = Join-Path $dir $name
        if (Test-Path -LiteralPath $f) { Write-ToolaahLine "secret kept: secrets/$name"; continue }
        Invoke-ToolaahStep $DryRun "write secrets/$name (owner-only)" {
            [IO.File]::WriteAllText($f, (New-ToolaahSecret), (New-Object Text.UTF8Encoding($false)))
            if (-not $script:OnWindows) { [IO.File]::SetUnixFileMode($f, [IO.UnixFileMode]'UserRead, UserWrite') }
        }
    }
}

function Get-ToolaahServiceSddl {
    # SYSTEM and Administrators as Windows sets them, interactive users may query, and the
    # installing user may also start, stop and delete: so start.ps1, stop.ps1 and uninstall.ps1
    # need no second admin step after G8.
    param([string]$UserSid)
    "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCSWLOCRRC;;;IU)(A;;CCLCSWRPWPDTLOCRSDRC;;;$UserSid)"
}

function Invoke-ToolaahInstall {
    param([hashtable]$Options, [string]$PackageDir, [string[]]$HostNames, [bool]$Elevated,
        [string]$UserSid, [scriptblock]$Sys)
    $dry = [bool]$Options['dry-run']
    if (-not (Test-ToolaahServiceName $Options['service-name'])) {
        Write-ToolaahLine "install.ps1: FAIL bad --service-name ($(Format-ToolaahShown $Options['service-name'])): toolaah or toolaah-<lowercase words>"
        return 2
    }
    if ($Options['site-config'] -eq '') { $Options['site-config'] = Join-Path $PackageDir 'site.toml' }
    $no = @(Invoke-ToolaahPreflight $Options $PackageDir $HostNames $Elevated $Sys)
    if ($no.Count -gt 0) {
        foreach ($n in $no) { Write-ToolaahLine "install.ps1: FAIL $n" }
        return 3
    }
    $dir = $Options['install-dir']
    $svc = $Options['service-name']
    $account = "NT SERVICE\$svc"
    $exe = Join-Path (Join-Path $dir 'bin') 'toolaah-service.exe'
    try {
        foreach ($sub in @('', 'data', 'backups')) {
            $p = if ($sub -eq '') { $dir } else { Join-Path $dir $sub }
            if (-not (Test-Path -LiteralPath $p)) {
                Invoke-ToolaahStep $dry "mkdir $p" { [void][IO.Directory]::CreateDirectory($p) }
            }
        }
        foreach ($rel in @(Get-ToolaahPackageFiles $PackageDir) + 'SHA256SUMS') {
            $native = $rel -replace '/', [IO.Path]::DirectorySeparatorChar
            if ($rel -eq 'site.toml') { continue }
            $to = Join-Path $dir $native
            Invoke-ToolaahStep $dry "copy $rel" {
                $parent = Split-Path -Parent $to
                if (-not (Test-Path -LiteralPath $parent)) { [void][IO.Directory]::CreateDirectory($parent) }
                [IO.File]::Copy((Join-Path $PackageDir $native), $to)
            }
        }
        $site = Join-Path $dir 'site.toml'
        Invoke-ToolaahStep $dry "write site.toml from $($Options['site-config'])" {
            $text = [IO.File]::ReadAllText($Options['site-config']).Replace('@INSTALL_DIR@', $dir)
            [IO.File]::WriteAllText($site, $text, (New-Object Text.UTF8Encoding($false)))
        }
        Invoke-ToolaahNewSecrets $dir $dry $UserSid $Sys
        $marker = Join-Path $dir $script:MarkerName
        Invoke-ToolaahStep $dry "write $($script:MarkerName)" {
            $json = @{ service = $svc; version = (Get-Content -LiteralPath (Join-Path $PackageDir 'VERSION') -TotalCount 1) } | ConvertTo-Json
            [IO.File]::WriteAllText($marker, $json, (New-Object Text.UTF8Encoding($false)))
        }
        $create = @('create', $svc, 'binPath=', "`"$exe`"", 'start=', 'auto', 'obj=', $account, 'DisplayName=', 'Toolaah')
        Invoke-ToolaahStep $dry "sc.exe $($create -join ' ')" { Invoke-ToolaahSys $Sys 'sc.exe' $create }
        $desc = @('description', $svc, 'Toolaah core (self-install package)')
        Invoke-ToolaahStep $dry "sc.exe $($desc -join ' ')" { Invoke-ToolaahSys $Sys 'sc.exe' $desc }
        $sd = @('sdset', $svc, (Get-ToolaahServiceSddl $UserSid))
        Invoke-ToolaahStep $dry "sc.exe $($sd -join ' ')" { Invoke-ToolaahSys $Sys 'sc.exe' $sd }
        # bin\ stays writable by the installing user, so the service token must hold no more
        # than that user has: only SeChangeNotifyPrivilege, never SeImpersonatePrivilege.
        $privs = @('privs', $svc, 'SeChangeNotifyPrivilege')
        Invoke-ToolaahStep $dry "sc.exe $($privs -join ' ')" { Invoke-ToolaahSys $Sys 'sc.exe' $privs }
        $sidtype = @('sidtype', $svc, 'unrestricted')
        Invoke-ToolaahStep $dry "sc.exe $($sidtype -join ' ')" { Invoke-ToolaahSys $Sys 'sc.exe' $sidtype }
        $grants = @(
            @($dir, '/grant', "$($account):(OI)(CI)RX"),
            @((Join-Path $dir 'data'), '/grant', "$($account):(OI)(CI)M"),
            @((Join-Path $dir 'secrets'), '/grant', "$($account):(OI)(CI)R"))
        foreach ($g in $grants) {
            Invoke-ToolaahStep $dry "icacls.exe $($g -join ' ')" { Invoke-ToolaahSys $Sys 'icacls.exe' $g }
        }
    } catch {
        Write-ToolaahLine "install.ps1: FAIL $($_.Exception.Message)"
        Write-ToolaahLine "install.ps1: the install is incomplete; run uninstall.ps1 --install-dir `"$dir`" to remove it"
        return 4
    }
    if ($dry) {
        Write-ToolaahLine 'install.ps1: dry run done, nothing was changed'
    } else {
        Write-ToolaahLine "install.ps1: installed in $dir as service $svc (not started)"
        Write-ToolaahLine 'next: start.ps1, then status.ps1'
    }
    0
}

function Wait-ToolaahServiceState {
    param([string]$Name, [string]$Want, [scriptblock]$Sys, [int]$Seconds = 30)
    for ($i = 0; $i -lt $Seconds; $i++) {
        if ((Get-ToolaahServiceState $Name $Sys) -eq $Want) { return $true }
        Start-Sleep -Seconds 1
    }
    $false
}

function Invoke-ToolaahUninstall {
    param([hashtable]$Options, [scriptblock]$Sys)
    $dry = [bool]$Options['dry-run']
    $dir = $Options['install-dir']
    $kind = Get-ToolaahInstallKind $dir
    if ($kind -eq 'none') { Write-ToolaahLine "uninstall.ps1: nothing installed at $dir"; return 0 }
    if ($kind -eq 'other') { Write-ToolaahLine "uninstall.ps1: FAIL $dir is not a toolaah install dir"; return 3 }
    try {
        if ($kind -eq 'install') {
            $svc = (Read-ToolaahMarker $dir).service
            $account = "NT SERVICE\$svc"
            $state = Get-ToolaahServiceState $svc $Sys
            if ($state -ne 'absent') {
                if ($state -ne 'STOPPED') {
                    Invoke-ToolaahStep $dry "sc.exe stop $svc" {
                        $r = & $Sys 'sc.exe' @('stop', $svc)
                        if (-not (Wait-ToolaahServiceState $svc 'STOPPED' $Sys)) { throw "service $svc did not stop ($($r.Code))" }
                    }
                }
                # Remove the service account's ACEs while its name still resolves.
                foreach ($p in @($dir) + @($script:KeptDirs | ForEach-Object { Join-Path $dir $_ })) {
                    if (Test-Path -LiteralPath $p) {
                        $a = @($p, '/remove:g', $account)
                        Invoke-ToolaahStep $dry "icacls.exe $($a -join ' ')" { Invoke-ToolaahSys $Sys 'icacls.exe' $a }
                    }
                }
                Invoke-ToolaahStep $dry "sc.exe delete $svc" {
                    Invoke-ToolaahSys $Sys 'sc.exe' @('delete', $svc)
                    if (-not (Wait-ToolaahServiceState $svc 'absent' $Sys)) { throw "service $svc is still registered" }
                }
            }
        }
        if ($Options['purge-data']) {
            Invoke-ToolaahStep $dry "remove $dir (with data, backups and secrets)" { Remove-Item -LiteralPath $dir -Recurse -Force }
        } else {
            foreach ($item in @(Get-ChildItem -LiteralPath $dir -Force)) {
                if ($script:KeptDirs -contains $item.Name) { continue }
                Invoke-ToolaahStep $dry "remove $($item.FullName)" { Remove-Item -LiteralPath $item.FullName -Recurse -Force }
            }
        }
    } catch {
        Write-ToolaahLine "uninstall.ps1: FAIL $($_.Exception.Message)"
        return 4
    }
    if ($dry) { Write-ToolaahLine 'uninstall.ps1: dry run done, nothing was changed'; return 0 }
    if ($Options['purge-data']) {
        Write-ToolaahLine "uninstall.ps1: removed $dir and the service"
    } else {
        Write-ToolaahLine "uninstall.ps1: removed the service and program files; kept data, backups and secrets in $dir"
        Write-ToolaahLine "to delete those as well: uninstall.ps1 --install-dir `"$dir`" --purge-data"
    }
    0
}

function Get-ToolaahInstalled {
    # The marker of an install at $Dir, or throws.
    param([string]$Dir)
    if ((Get-ToolaahInstallKind $Dir) -ne 'install') { throw "no toolaah install at $Dir" }
    Read-ToolaahMarker $Dir
}

function Invoke-ToolaahServiceCommand {
    param([string]$Command, [hashtable]$Options, [scriptblock]$Sys)
    $dir = $Options['install-dir']
    try {
        $svc = (Get-ToolaahInstalled $dir).service
        if ($Command -eq 'status') {
            $state = Get-ToolaahServiceState $svc $Sys
            Write-ToolaahLine "install dir: $dir"
            Write-ToolaahLine "service $($svc): $state"
            $port = Get-ToolaahSitePort (Join-Path $dir 'site.toml')
            $code = 0
            try {
                $code = [int](Invoke-WebRequest -Uri "http://127.0.0.1:$port/v1/readyz" -UseBasicParsing -TimeoutSec 5).StatusCode
            } catch {
                if ($_.Exception.PSObject.Properties['Response'] -and $_.Exception.Response) { $code = [int]$_.Exception.Response.StatusCode }
            }
            Write-ToolaahLine "readyz http://127.0.0.1:$port/v1/readyz: $(if ($code -eq 0) { 'no answer' } else { $code })"
            if ($state -eq 'RUNNING' -and $code -eq 200) { return 0 }
            return 1
        }
        $want = if ($Command -eq 'start') { 'RUNNING' } else { 'STOPPED' }
        if ((Get-ToolaahServiceState $svc $Sys) -eq $want) { Write-ToolaahLine "$Command.ps1: $svc is already $want"; return 0 }
        Invoke-ToolaahSys $Sys 'sc.exe' @($Command, $svc)
        if (-not (Wait-ToolaahServiceState $svc $want $Sys)) { throw "$svc did not reach $want" }
        Write-ToolaahLine "$Command.ps1: $svc is $want"
    } catch {
        Write-ToolaahLine "$Command.ps1: FAIL $($_.Exception.Message)"
        return 4
    }
    0
}

function Copy-ToolaahFileToZip {
    # Shared read, so a log file the service holds open can still be backed up.
    param($Zip, [string]$Path, [string]$Entry)
    $in = New-Object IO.FileStream($Path, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::ReadWrite)
    try {
        $out = $Zip.CreateEntry($Entry).Open()
        try { $in.CopyTo($out) } finally { $out.Dispose() }
    } finally { $in.Dispose() }
}

function Invoke-ToolaahBackup {
    # site.toml and data\ of this install into backups\toolaah-backup-<UTC>.zip (+ .sha256).
    # Never secrets, never anything outside the install dir (NFR-15).
    param([hashtable]$Options, [string]$Stamp)
    $dir = $Options['install-dir']
    try {
        $null = Get-ToolaahInstalled $dir
        Add-Type -AssemblyName System.IO.Compression
        $zipPath = Join-Path (Join-Path $dir 'backups') "toolaah-backup-$Stamp.zip"
        if (Test-Path -LiteralPath $zipPath) { throw "backup exists already: $zipPath" }
        $fs = New-Object IO.FileStream($zipPath, [IO.FileMode]::CreateNew)
        try {
            $zip = New-Object IO.Compression.ZipArchive($fs, [IO.Compression.ZipArchiveMode]::Create)
            try {
                Copy-ToolaahFileToZip $zip (Join-Path $dir 'site.toml') 'site.toml'
                $data = Join-Path $dir 'data'
                foreach ($f in @(Get-ChildItem -LiteralPath $data -Recurse -File -Force)) {
                    $rel = $f.FullName.Substring($data.Length).TrimStart('\', '/') -replace '\\', '/'
                    Copy-ToolaahFileToZip $zip $f.FullName "data/$rel"
                }
            } finally { $zip.Dispose() }
        } finally { $fs.Dispose() }
        $hash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLower()
        [IO.File]::WriteAllText("$zipPath.sha256", "$hash  toolaah-backup-$Stamp.zip`n", (New-Object Text.UTF8Encoding($false)))
    } catch {
        Write-ToolaahLine "backup.ps1: FAIL $($_.Exception.Message)"
        return 4
    }
    Write-ToolaahLine "backup: $zipPath"
    0
}

function Invoke-ToolaahRestore {
    # Puts site.toml and data\ back from a backup zip of this install. The service must be
    # stopped. The zip must match its .sha256 and hold only site.toml and data/ entries.
    param([hashtable]$Options, [scriptblock]$Sys)
    $dir = $Options['install-dir']
    $zipPath = $Options['backup']
    $stage = Join-Path $dir '.restore-staging'
    $old = Join-Path $dir '.restore-old'
    try {
        $svc = (Get-ToolaahInstalled $dir).service
        $state = Get-ToolaahServiceState $svc $Sys
        if ($state -ne 'STOPPED' -and $state -ne 'absent') { throw "service $svc is $($state): run stop.ps1 first" }
        if (-not (Test-Path -LiteralPath $zipPath -PathType Leaf)) { throw "backup not found: $zipPath" }
        $sumFile = "$zipPath.sha256"
        if (-not (Test-Path -LiteralPath $sumFile -PathType Leaf)) { throw "checksum file not found: $sumFile" }
        $want = ((Get-Content -LiteralPath $sumFile -TotalCount 1) -split '\s+')[0]
        if ((Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLower() -ne $want) { throw "backup does not match $sumFile" }
        foreach ($p in @($stage, $old)) { if (Test-Path -LiteralPath $p) { Remove-Item -LiteralPath $p -Recurse -Force } }
        Add-Type -AssemblyName System.IO.Compression
        [void][IO.Directory]::CreateDirectory((Join-Path $stage 'data'))
        $fs = [IO.File]::OpenRead($zipPath)
        try {
            $zip = New-Object IO.Compression.ZipArchive($fs, [IO.Compression.ZipArchiveMode]::Read)
            try {
                foreach ($e in $zip.Entries) {
                    $n = $e.FullName
                    if ($n -ne 'site.toml' -and ($n -notmatch '^data/[^\\:]+$' -or $n -match '(^|/)\.\.(/|$)' -or $n.EndsWith('/'))) {
                        throw "backup holds an unexpected entry: $(Format-ToolaahShown $n)"
                    }
                    $to = Join-Path $stage ($n -replace '/', [IO.Path]::DirectorySeparatorChar)
                    $parent = Split-Path -Parent $to
                    if (-not (Test-Path -LiteralPath $parent)) { [void][IO.Directory]::CreateDirectory($parent) }
                    $in = $e.Open()
                    try {
                        $out = [IO.File]::Create($to)
                        try { $in.CopyTo($out) } finally { $out.Dispose() }
                    } finally { $in.Dispose() }
                }
            } finally { $zip.Dispose() }
        } finally { $fs.Dispose() }
        if (-not (Test-Path -LiteralPath (Join-Path $stage 'site.toml'))) { throw 'backup has no site.toml' }
        [void][IO.Directory]::CreateDirectory($old)
        Move-Item -LiteralPath (Join-Path $dir 'data') -Destination (Join-Path $old 'data')
        Move-Item -LiteralPath (Join-Path $dir 'site.toml') -Destination (Join-Path $old 'site.toml')
        Move-Item -LiteralPath (Join-Path $stage 'data') -Destination (Join-Path $dir 'data')
        Move-Item -LiteralPath (Join-Path $stage 'site.toml') -Destination (Join-Path $dir 'site.toml')
        Remove-Item -LiteralPath $stage, $old -Recurse -Force
        # The new data\ only inherits RX from the install dir: give the service its write back.
        if ($state -ne 'absent') {
            Invoke-ToolaahSys $Sys 'icacls.exe' @((Join-Path $dir 'data'), '/grant', "NT SERVICE\$($svc):(OI)(CI)M")
        }
    } catch {
        if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
        Write-ToolaahLine "restore.ps1: FAIL $($_.Exception.Message)"
        return 4
    }
    Write-ToolaahLine "restore: $dir from $zipPath"
    0
}

function Invoke-ToolaahPwsh7 {
    # install.ps1 under Windows PowerShell 5.1: fetch the pinned portable PowerShell 7 LTS zip
    # into <install dir>\pwsh7 (no admin, no PATH or system change) and return pwsh.exe's path.
    param([string]$InstallDir, [bool]$DryRun)
    $to = Join-Path $InstallDir 'pwsh7'
    $zip = Join-Path $InstallDir 'pwsh7.zip'
    Invoke-ToolaahStep $DryRun "fetch $($script:Pwsh7Url) to $zip" {
        if (-not (Test-Path -LiteralPath $InstallDir)) { [void][IO.Directory]::CreateDirectory($InstallDir) }
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        Invoke-WebRequest -Uri $script:Pwsh7Url -OutFile $zip -UseBasicParsing
    }
    Invoke-ToolaahStep $DryRun "check SHA256 of $zip is $($script:Pwsh7Sha256)" {
        if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLower() -ne $script:Pwsh7Sha256) {
            Remove-Item -LiteralPath $zip -Force
            throw "PowerShell $($script:Pwsh7Version) download does not match the pinned SHA256"
        }
    }
    Invoke-ToolaahStep $DryRun "unpack $zip to $to" {
        Expand-Archive -LiteralPath $zip -DestinationPath $to
        Remove-Item -LiteralPath $zip -Force
    }
    Join-Path $to 'pwsh.exe'
}

function New-ToolaahSys {
    # sc.exe and icacls.exe from the Windows system folder (never from PATH).
    {
        param([string]$Exe, [string[]]$Arguments)
        $path = Join-Path ([Environment]::SystemDirectory) $Exe
        $out = & $path @Arguments 2>&1 | Out-String
        [pscustomobject]@{ Code = $LASTEXITCODE; Out = $out }
    }
}

function Test-ToolaahElevated {
    $p = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
    $p.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Invoke-ToolaahEntry {
    # What each .ps1 runs: parse, fill in the real host facts, run the command.
    param([string]$Command, [string[]]$Argv, [string]$PackageDir, [string]$ScriptPath)
    $name = "$Command.ps1"
    if (-not $script:OnWindows) { Write-ToolaahLine "$($name): FAIL this package runs on Windows only"; return 2 }
    try { $o = Read-ToolaahArgs $Command $Argv } catch {
        Write-ToolaahLine "$($name): FAIL $($_.Exception.Message)"
        Write-ToolaahLine "usage: $($script:Usage[$Command])"
        return 2
    }
    $sys = New-ToolaahSys
    $sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    switch ($Command) {
        'install' {
            if ($PSVersionTable.PSVersion.Major -lt 7) {
                if ($o['site-config'] -eq '') { $o['site-config'] = Join-Path $PackageDir 'site.toml' }
                $no = @(Invoke-ToolaahPreflight $o $PackageDir @([Environment]::MachineName) (Test-ToolaahElevated) $sys)
                if ($no.Count -gt 0) { foreach ($n in $no) { Write-ToolaahLine "install.ps1: FAIL $n" }; return 3 }
                Write-ToolaahLine "install.ps1: Windows PowerShell $($PSVersionTable.PSVersion) found; PowerShell 7 is needed"
                try { $pwsh = Invoke-ToolaahPwsh7 $o['install-dir'] $o['dry-run'] } catch {
                    Write-ToolaahLine "install.ps1: FAIL $($_.Exception.Message)"
                    return 4
                }
                if (-not $o['dry-run']) {
                    & $pwsh -NoProfile -ExecutionPolicy Bypass -File $ScriptPath @Argv | Out-Host
                    return $LASTEXITCODE
                }
            }
            return Invoke-ToolaahInstall $o $PackageDir @([Environment]::MachineName) (Test-ToolaahElevated) $sid $sys
        }
        'uninstall' { return Invoke-ToolaahUninstall $o $sys }
        'backup' { return Invoke-ToolaahBackup $o ([DateTime]::UtcNow.ToString('yyyyMMddTHHmmssZ')) }
        'restore' { return Invoke-ToolaahRestore $o $sys }
        'new-secrets' {
            try { $null = Get-ToolaahInstalled $o['install-dir'] } catch { Write-ToolaahLine "$($name): FAIL $($_.Exception.Message)"; return 3 }
            Invoke-ToolaahNewSecrets $o['install-dir'] $false $sid $sys
            return 0
        }
        default { return Invoke-ToolaahServiceCommand $Command $o $sys }
    }
}

# U4.01 tests for the Windows package: build-package.ps1, the scripts in packaging/windows and
# the docs. Usage: pwsh -File ops/package/test.ps1 (Linux or Windows), or on Windows
# powershell -NoProfile -ExecutionPolicy Bypass -File ops/package/test.ps1 (5.1).
#
# It builds a zip from two dummy MZ exes, unpacks it into one temp dir
# <temp>/toolaah-pkgtest-<random>, dot-sources the unpacked common.ps1 and runs the install,
# uninstall, backup and restore functions against a fake service manager (sc.exe) in that temp
# dir, with service names toolaah-pkgtest-<random>-<case>. No test raises UAC, creates a real
# service, calls a container or VPN tool or touches the production PC: on Windows the only real
# system calls are `sc.exe query` for a test name (read-only), icacls.exe on temp files and an
# install.ps1 --dry-run. Teardown removes the temp dir and fails the run if any
# toolaah-pkgtest-* file, service or Run entry is left. Prints one PASS/FAIL line per case;
# exits 1 if any case fails. Reads no env vars.
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$onWindows = [Environment]::OSVersion.Platform -eq [PlatformID]::Win32NT
$hostExe = [Diagnostics.Process]::GetCurrentProcess().MainModule.FileName
$rand = -join ((1..8) | ForEach-Object { '{0:x}' -f (Get-Random -Maximum 16) })
$base = "toolaah-pkgtest-$rand"
$tempRoot = [IO.Path]::GetTempPath()
$work = Join-Path $tempRoot $base
[void][IO.Directory]::CreateDirectory($work)
$utf8 = New-Object Text.UTF8Encoding($false)
$script:failed = $false
$script:errs = New-Object System.Collections.ArrayList
$script:lines = @()
$script:rc = $null
$script:Fake = @{ Services = @{}; Calls = (New-Object System.Collections.ArrayList) }
$sid = if ($onWindows) { [Security.Principal.WindowsIdentity]::GetCurrent().User.Value } else { 'S-1-5-21-1-2-3-1001' }
$prodHost = 'WIN-TVJFV24LUKT'
$listener = $null

function Check([string]$What, [bool]$Ok) { if (-not $Ok) { [void]$script:errs.Add($What) } }
function Finish([string]$Name) {
    if ($script:errs.Count -eq 0) { Write-Output "PASS $Name" } else {
        Write-Output "FAIL $Name"
        foreach ($e in $script:errs) { Write-Output "  - $e" }
        $script:failed = $true
    }
    $script:errs.Clear()
}
function Run([scriptblock]$Block) {
    # Runs a package function; keeps its host lines in $lines and its return value in $rc.
    $script:lines = @()
    $script:rc = $null
    foreach ($x in @(& $Block 6>&1)) {
        if ($x -is [Management.Automation.InformationRecord]) { $script:lines += [string]$x.MessageData } else { $script:rc = $x }
    }
}
function Has([string]$Pattern) { [bool](@($script:lines | Where-Object { $_ -match $Pattern }).Count) }
function RunProcess([string]$Script, [string[]]$Arguments) {
    # A child PowerShell running a script; Continue so 5.1 does not turn its stderr into an error.
    $ErrorActionPreference = 'Continue'
    $out = & $hostExe -NoProfile -ExecutionPolicy Bypass -File $Script @Arguments 2>&1 | ForEach-Object { [string]$_ }
    $script:rc = $LASTEXITCODE
    $script:lines = @($out)
}
function Free-Port {
    $l = New-Object Net.Sockets.TcpListener([Net.IPAddress]::Loopback, 0)
    $l.Start()
    $p = $l.LocalEndpoint.Port
    $l.Stop()
    $p
}
function New-Site([int]$Port) {
    $f = Join-Path $work "site-$Port.toml"
    $t = [IO.File]::ReadAllText((Join-Path $pkg 'site.toml')) -replace '(?m)^port = 8080', "port = $Port"
    [IO.File]::WriteAllText($f, $t, $utf8)
    $f
}
function Opts([string]$Command, [string[]]$Argv) { Read-ToolaahArgs $Command $Argv }
function CallsMatching([string]$Pattern) { @($script:Fake.Calls | Where-Object { $_ -match $Pattern }) }

# The fake sc.exe keeps service states in $Fake.Services. icacls.exe grants to the test's
# service account are only recorded; on Windows the owner-only secrets ACL runs for real.
$fakeSys = {
    param([string]$Exe, [string[]]$Arguments)
    [void]$script:Fake.Calls.Add("$Exe $($Arguments -join ' ')")
    $s = $script:Fake.Services
    if ($Exe -eq 'icacls.exe') {
        if ($onWindows -and ($Arguments -join ' ') -notmatch 'NT SERVICE') {
            $o = & (Join-Path ([Environment]::SystemDirectory) 'icacls.exe') @Arguments 2>&1 | Out-String
            return [pscustomobject]@{ Code = $LASTEXITCODE; Out = $o }
        }
        return [pscustomobject]@{ Code = 0; Out = '' }
    }
    $n = $Arguments[1]
    switch ($Arguments[0]) {
        'query' {
            if (-not $s.ContainsKey($n)) { return [pscustomobject]@{ Code = 1060; Out = 'The specified service does not exist as an installed service.' } }
            $num = if ($s[$n] -eq 'RUNNING') { 4 } else { 1 }
            return [pscustomobject]@{ Code = 0; Out = "SERVICE_NAME: $n`n        STATE              : $num  $($s[$n])`n" }
        }
        'create' { if ($s.ContainsKey($n)) { return [pscustomobject]@{ Code = 1073; Out = 'exists' } }; $s[$n] = 'STOPPED' }
        'start' { $s[$n] = 'RUNNING' }
        'stop' { $s[$n] = 'STOPPED' }
        'delete' { $s.Remove($n) }
    }
    [pscustomobject]@{ Code = 0; Out = '' }
}

# --- build and unpack the zip ------------------------------------------------------------------
$bin = Join-Path $work 'bin'
[void][IO.Directory]::CreateDirectory($bin)
foreach ($e in @('toolaah-core-bin.exe', 'toolaah-service.exe')) {
    [IO.File]::WriteAllBytes((Join-Path $bin $e), [byte[]](0x4D, 0x5A, 0x90, 0x00, 0x03))
}
$builder = Join-Path $PSScriptRoot 'build-package.ps1'
$dist = Join-Path $work 'dist'
RunProcess $builder @('--bin-dir', $bin, '--out-dir', $dist)
$zipOut = $script:lines
$buildRc = $script:rc
$zipPath = @($zipOut)[-1]
$unz = Join-Path $work 'unz'
$pkg = $null
if ($buildRc -eq 0 -and (Test-Path -LiteralPath $zipPath)) {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::ExtractToDirectory($zipPath, $unz)
    $pkg = @(Get-ChildItem -LiteralPath $unz -Directory)[0].FullName
    . (Join-Path $pkg 'common.ps1')
}
$ErrorActionPreference = 'Stop'

function T-Zip {
    Check "build-package.ps1 exit 0 (got $buildRc): $zipOut" ($buildRc -eq 0)
    if ($null -eq $pkg) { Finish 'installer_zip_contents'; return }
    $leaf = Split-Path -Leaf $zipPath
    Check "zip name toolaah-<version>-win-x64.zip ($leaf)" ($leaf -match '^toolaah-[0-9]+\.[0-9]+\.[0-9]+-win-x64\.zip$')
    $folder = $leaf -replace '\.zip$', ''
    $want = @()
    foreach ($line in Get-Content -LiteralPath (Join-Path $root 'packaging/manifest.txt')) {
        if ($line.Trim() -ne '' -and -not $line.StartsWith('#')) { $want += "$folder/" + (-split $line)[0] }
    }
    $want += "$folder/VERSION", "$folder/SHA256SUMS"
    $z = [IO.Compression.ZipFile]::OpenRead($zipPath)
    try { $got = @($z.Entries | ForEach-Object { $_.FullName }) } finally { $z.Dispose() }
    Check "zip entries are the manifest plus VERSION and SHA256SUMS (got: $($got -join ', '))" ((@($got | Sort-Object) -join '|') -eq (@($want | Sort-Object) -join '|'))
    foreach ($need in @('install.ps1', 'start.ps1', 'stop.ps1', 'status.ps1', 'uninstall.ps1', 'backup.ps1', 'restore.ps1',
            'new-secrets.ps1', 'site.toml', 'README-INSTALL.md', 'ROLLBACK.md', 'CHECKLIST.md', 'SHA256SUMS',
            'bin/toolaah-service.exe', 'bin/toolaah-core-bin.exe')) {
        Check "zip holds $need" ($got -contains "$folder/$need")
    }
    $files = @()
    try { $files = @(Get-ToolaahPackageFiles $pkg) } catch { Check "SHA256SUMS verifies: $($_.Exception.Message)" $false }
    Check 'SHA256SUMS covers every other file' ($files.Count -eq $got.Count - 1)
    foreach ($f in @(Get-ChildItem -LiteralPath $pkg -Recurse -File)) {
        Check "no secret-looking file $($f.Name)" ($f.Name -notmatch '^(pg_\w+_password|core_bridge_token|codex_auth\.json|claude_credentials\.json|sheets_sa\.json|smtp_password)$|\.(key|pem|pfx)$|^G8-GO')
        if ($f.Extension -ne '.exe') {
            $t = [IO.File]::ReadAllText($f.FullName)
            Check "$($f.Name) names no AI API key, container or VPN runtime" ($t -notmatch 'openai_key|openai_api_key|docker|tailscale')
        }
    }
    # Fail closed: missing exe, a non-Windows exe, an existing zip.
    $bad = Join-Path $work 'badbin'
    [void][IO.Directory]::CreateDirectory($bad)
    [IO.File]::WriteAllBytes((Join-Path $bad 'toolaah-core-bin.exe'), [byte[]](0x4D, 0x5A))
    RunProcess $builder @('--bin-dir', $bad, '--out-dir', (Join-Path $work 'd1'))
    Check "missing exe: exit 3 (got $script:rc)" ($script:rc -eq 3)
    [IO.File]::WriteAllBytes((Join-Path $bad 'toolaah-service.exe'), $utf8.GetBytes("`x7fELF"))
    RunProcess $builder @('--bin-dir', $bad, '--out-dir', (Join-Path $work 'd1'))
    Check "non-MZ exe: exit 3 (got $script:rc)" ($script:rc -eq 3)
    Check 'no zip made on refusal' (-not (Test-Path -LiteralPath (Join-Path $work 'd1') -PathType Container) -or @(Get-ChildItem (Join-Path $work 'd1')).Count -eq 0)
    RunProcess $builder @('--bin-dir', $bin, '--out-dir', $dist)
    Check "existing zip: exit 3 (got $script:rc)" ($script:rc -eq 3)
    RunProcess $builder @('--bin-dir', $bin)
    Check "usage: exit 2 (got $script:rc)" ($script:rc -eq 2)
    Finish 'installer_zip_contents'
}

function T-DryRun {
    if ($null -eq $pkg) { Check 'package built' $false; Finish 'install_ps1_dry_run_no_admin'; return }
    $svc = "$base-dry"
    $d = Join-Path $work $svc
    $site = New-Site (Free-Port)
    $script:Fake.Calls.Clear()
    $o = Opts install @('--install-dir', $d, '--service-name', $svc, '--site-config', $site, '--dry-run')
    Run { Invoke-ToolaahInstall $o $pkg @('TESTHOST') $false $sid $fakeSys }
    Check "dry run without admin: exit 0 (got $script:rc): $($script:lines -join ' | ')" ($script:rc -eq 0)
    Check 'mkdir line' (Has ('^DRY-RUN: mkdir ' + [regex]::Escape($d) + '$'))
    Check 'copy lines' (Has '^DRY-RUN: copy bin/toolaah-service\.exe$')
    Check 'site.toml line' (Has '^DRY-RUN: write site\.toml from ')
    foreach ($s in @('pg_app_password', 'pg_mon_password', 'core_bridge_token')) { Check "secret line $s" (Has "^DRY-RUN: write secrets/$s \(owner-only\)$") }
    Check 'sc.exe create line' (Has "^DRY-RUN: sc\.exe create $svc ")
    Check 'ends with dry run done' (Has 'dry run done, nothing was changed')
    Check 'every action line is DRY-RUN' (@($script:lines | Where-Object { $_ -notmatch '^(DRY-RUN: |install\.ps1: )' }).Count -eq 0)
    Check 'install dir not created' (-not (Test-Path -LiteralPath $d))
    Check "only sc.exe query was called (got: $($script:Fake.Calls -join '; '))" (@($script:Fake.Calls | Where-Object { $_ -ne "sc.exe query $svc" }).Count -eq 0)
    # The real script, as its own process, with no admin.
    RunProcess (Join-Path $pkg 'install.ps1') @('--install-dir', $d, '--service-name', $svc, '--site-config', $site, '--dry-run')
    if ($onWindows) {
        Check "install.ps1 --dry-run process: exit 0 (got $script:rc): $($script:lines -join ' | ')" ($script:rc -eq 0)
        Check 'process prints the sc.exe create line' (Has "^DRY-RUN: sc\.exe create $svc ")
        if ($PSVersionTable.PSVersion.Major -lt 7) {
            Check 'under 5.1 it would fetch the pinned PowerShell 7 LTS zip' (Has '^DRY-RUN: fetch https://github\.com/PowerShell/PowerShell/releases/download/v7\.6\.11/PowerShell-7\.6\.11-win-x64\.zip ')
            Check 'and check its SHA256' (Has '^DRY-RUN: check SHA256 of .* is 6be9b24d7675e053209e4c7a388f01524d95c8eb083523b45ee40523d91a463a$')
        }
        Check 'no real service was made' ($null -eq (Get-Service -Name $svc -ErrorAction SilentlyContinue))
    } else {
        Check "off Windows the script refuses: exit 2 (got $script:rc)" ($script:rc -eq 2)
        Check 'says Windows only' (Has 'runs on Windows only')
    }
    Check 'install dir still not created' (-not (Test-Path -LiteralPath $d))
    Finish 'install_ps1_dry_run_no_admin'
}

function T-Port {
    if ($null -eq $pkg) { Check 'package built' $false; Finish 'preflight_port_conflict'; return }
    $svc = "$base-port"
    $d = Join-Path $work $svc
    $p = Free-Port
    $script:listener = New-Object Net.Sockets.TcpListener([Net.IPAddress]::Loopback, $p)
    $script:listener.Start()
    $site = New-Site $p
    $script:Fake.Calls.Clear()
    foreach ($dry in @($false, $true)) {
        $a = @('--install-dir', $d, '--service-name', $svc, '--site-config', $site)
        if ($dry) { $a += '--dry-run' }
        Run { Invoke-ToolaahInstall (Opts install $a) $pkg @('TESTHOST') $true $sid $fakeSys }
        Check "dry=$($dry): exit 3 (got $script:rc)" ($script:rc -eq 3)
        Check "dry=$($dry): names port $p and http.port" (Has "FAIL port $p \(http\.port in site\.toml\) is already in use")
    }
    Check 'install dir not created' (-not (Test-Path -LiteralPath $d))
    Check 'no service created' (@(CallsMatching '^sc\.exe create').Count -eq 0)
    $script:listener.Stop()
    $script:listener = $null
    Run { Invoke-ToolaahInstall (Opts install @('--install-dir', $d, '--service-name', $svc, '--site-config', $site, '--dry-run')) $pkg @('TESTHOST') $true $sid $fakeSys }
    Check "port free again: dry run exit 0 (got $script:rc)" ($script:rc -eq 0)
    Finish 'preflight_port_conflict'
}

function T-Prod {
    if ($null -eq $pkg) { Check 'package built' $false; Finish 'preflight_refuses_prod_host_without_g8'; return }
    $svc = "$base-prod"
    $d = Join-Path $work $svc
    $site = New-Site (Free-Port)
    $script:Fake.Calls.Clear()
    foreach ($h in @($prodHost, $prodHost.ToLower())) {
        foreach ($dry in @($false, $true)) {
            $a = @('--install-dir', $d, '--service-name', $svc, '--site-config', $site)
            if ($dry) { $a += '--dry-run' }
            Run { Invoke-ToolaahInstall (Opts install $a) $pkg @('TESTHOST', $h) $true $sid $fakeSys }
            Check "host $h dry=$($dry): exit 3 (got $script:rc)" ($script:rc -eq 3)
            Check "host $h dry=$($dry): says production PC and G8" (Has 'is the production PC: install only at the G8 step')
        }
    }
    # A G8 record next to install.ps1 lets the G8 path through; a malformed one does not.
    $copy = Join-Path $work 'pkg-g8'
    Copy-Item -LiteralPath $pkg -Destination $copy -Recurse
    $rec = Join-Path $copy 'G8-GO.txt'
    foreach ($bad in @('', 'G8 go 2026-12-20 Dipen', 'G8 GO someday Dipen', "x`nG8 GO 2026-12-20 Dipen")) {
        [IO.File]::WriteAllText($rec, $bad, $utf8)
        Run { Invoke-ToolaahInstall (Opts install @('--install-dir', $d, '--service-name', $svc, '--site-config', $site, '--dry-run')) $copy @($prodHost) $true $sid $fakeSys }
        Check "bad G8 record '$($bad -replace "`n", '\n')': exit 3 (got $script:rc)" ($script:rc -eq 3)
    }
    [IO.File]::WriteAllText($rec, "G8 GO 2026-12-20 Dipen via Hanuman`n", $utf8)
    Run { Invoke-ToolaahInstall (Opts install @('--install-dir', $d, '--service-name', $svc, '--site-config', $site, '--dry-run')) $copy @($prodHost) $true $sid $fakeSys }
    Check "with a G8 record the dry run passes (got $script:rc): $($script:lines -join ' | ')" ($script:rc -eq 0)
    Check 'G8 record is not copied into the install' (-not (Has 'copy G8-GO'))
    Check 'install dir not created' (-not (Test-Path -LiteralPath $d))
    Check 'no service created' (@(CallsMatching '^sc\.exe create').Count -eq 0)
    Remove-Item -LiteralPath $copy -Recurse -Force
    Finish 'preflight_refuses_prod_host_without_g8'
}

function T-ExistingService {
    if ($null -eq $pkg) { Check 'package built' $false; Finish 'preflight_refuses_existing_service'; return }
    $svc = "$base-exist"
    $d = Join-Path $work $svc
    $site = New-Site (Free-Port)
    $script:Fake.Calls.Clear()
    foreach ($state in @('RUNNING', 'STOPPED')) {
        $script:Fake.Services[$svc] = $state
        Run { Invoke-ToolaahInstall (Opts install @('--install-dir', $d, '--service-name', $svc, '--site-config', $site)) $pkg @('TESTHOST') $true $sid $fakeSys }
        Check "service $($state): exit 3 (got $script:rc)" ($script:rc -eq 3)
        Check "service $($state): named" (Has "FAIL the service $svc is already registered \($state\)")
    }
    $script:Fake.Services.Remove($svc)
    Check 'install dir not created' (-not (Test-Path -LiteralPath $d))
    Check 'no service created' (@(CallsMatching '^sc\.exe create').Count -eq 0)
    # An existing install dir, and a folder that is not toolaah's.
    [void][IO.Directory]::CreateDirectory($d)
    [IO.File]::WriteAllText((Join-Path $d 'toolaah-install.json'), '{"service":"toolaah-pkgtest-x"}', $utf8)
    Run { Invoke-ToolaahInstall (Opts install @('--install-dir', $d, '--service-name', $svc, '--site-config', $site, '--dry-run')) $pkg @('TESTHOST') $true $sid $fakeSys }
    Check "existing install: exit 3 (got $script:rc)" ($script:rc -eq 3)
    Check 'existing install: named' (Has 'an install already exists at')
    Remove-Item -LiteralPath (Join-Path $d 'toolaah-install.json')
    [IO.File]::WriteAllText((Join-Path $d 'notes.txt'), 'not toolaah', $utf8)
    Run { Invoke-ToolaahInstall (Opts install @('--install-dir', $d, '--service-name', $svc, '--site-config', $site, '--dry-run')) $pkg @('TESTHOST') $true $sid $fakeSys }
    Check "other folder: exit 3 (got $script:rc)" ($script:rc -eq 3)
    Check 'other folder untouched' ((@(Get-ChildItem -LiteralPath $d -Force).Count -eq 1))
    Remove-Item -LiteralPath $d -Recurse -Force
    foreach ($n in @('other', 'toolaah-Bad', 'toolaah;x', 'toolaah x', "toolaah`nx")) {
        Run { Invoke-ToolaahInstall (Opts install @('--install-dir', $d, '--service-name', $n, '--site-config', $site, '--dry-run')) $pkg @('TESTHOST') $true $sid $fakeSys }
        Check "service name '$($n -replace "`n", '\n')': exit 2 (got $script:rc)" ($script:rc -eq 2)
    }
    Finish 'preflight_refuses_existing_service'
}

function T-Register {
    if ($null -eq $pkg) { Check 'package built' $false; Finish 'service_register_dry_run_no_uac'; return }
    $svc = "$base-reg"
    $d = Join-Path $work $svc
    $site = New-Site (Free-Port)
    $exe = Join-Path (Join-Path $d 'bin') 'toolaah-service.exe'
    $script:Fake.Calls.Clear()
    Run { Invoke-ToolaahInstall (Opts install @('--install-dir', $d, '--service-name', $svc, '--site-config', $site, '--dry-run')) $pkg @('TESTHOST') $false $sid $fakeSys }
    Check "dry run, no admin: exit 0 (got $script:rc)" ($script:rc -eq 0)
    Check 'native service: sc.exe create with our exe, auto start, its own virtual account' `
    (Has ('^DRY-RUN: sc\.exe create ' + $svc + ' binPath= "' + [regex]::Escape($exe) + '" start= auto obj= NT SERVICE\\' + $svc + ' DisplayName= Toolaah$'))
    Check 'service rights for the installing user' (Has ('^DRY-RUN: sc\.exe sdset ' + $svc + ' D:.*\(A;;CCLCSWRPWPDTLOCRSDRC;;;' + $sid + '\)$'))
    Check 'service privileges cut to SeChangeNotifyPrivilege (no SeImpersonate)' (Has ('^DRY-RUN: sc\.exe privs ' + $svc + ' SeChangeNotifyPrivilege$'))
    Check 'service SID type set' (Has ('^DRY-RUN: sc\.exe sidtype ' + $svc + ' unrestricted$'))
    Check 'service account gets read on the install, modify on data' ((Has 'DRY-RUN: icacls\.exe .* /grant NT SERVICE\\.*:\(OI\)\(CI\)RX$') -and (Has 'data /grant NT SERVICE\\.*:\(OI\)\(CI\)M$'))
    Check 'no sc.exe call but query' (@($script:Fake.Calls | Where-Object { $_ -notmatch '^sc\.exe query ' }).Count -eq 0)
    Check 'no service in the fake manager' ($script:Fake.Services.Count -eq 0)
    # Without --dry-run and without admin: refused before any change; never asks for elevation.
    Run { Invoke-ToolaahInstall (Opts install @('--install-dir', $d, '--service-name', $svc, '--site-config', $site)) $pkg @('TESTHOST') $false $sid $fakeSys }
    Check "real install without admin: exit 3 (got $script:rc)" ($script:rc -eq 3)
    Check 'says it needs the G8 admin step' (Has 'FAIL registering the service needs an elevated PowerShell')
    Check 'install dir not created' (-not (Test-Path -LiteralPath $d))
    Check 'no service created' (@(CallsMatching '^sc\.exe create').Count -eq 0)
    foreach ($f in @(Get-ChildItem -LiteralPath $pkg -Filter '*.ps1')) {
        $t = [IO.File]::ReadAllText($f.FullName)
        Check "$($f.Name) never self-elevates" ($t -notmatch 'RunAs|-Verb|Start-Process|runas\.exe')
        Check "$($f.Name) changes no PATH or machine setting" ($t -notmatch 'SetEnvironmentVariable|\$env:|HKLM:|HKCU:|Set-ItemProperty|New-ItemProperty|schtasks|Register-ScheduledTask')
    }
    Finish 'service_register_dry_run_no_uac'
}

function Install-Test([string]$Svc, [string]$Dir) {
    $site = New-Site (Free-Port)
    Run { Invoke-ToolaahInstall (Opts install @('--install-dir', $Dir, '--service-name', $Svc, '--site-config', $site)) $pkg @('TESTHOST') $true $sid $fakeSys }
}

function Test-OwnerOnly([string]$Path) {
    if ($onWindows) {
        $acl = Get-Acl -LiteralPath $Path
        $others = @($acl.Access | Where-Object { $_.IdentityReference.Translate([Security.Principal.SecurityIdentifier]).Value -ne $sid })
        # The dir drops inherited ACEs; its files inherit only the dir's owner ACE.
        $protected = $acl.AreAccessRulesProtected -or -not (Test-Path -LiteralPath $Path -PathType Container)
        return ($protected -and $others.Count -eq 0 -and @($acl.Access).Count -ge 1)
    }
    $m = [IO.File]::GetUnixFileMode($Path)
    if (Test-Path -LiteralPath $Path -PathType Container) { return $m -eq [IO.UnixFileMode]'UserRead, UserWrite, UserExecute' }
    $m -eq [IO.UnixFileMode]'UserRead, UserWrite'
}

function T-Uninstall {
    if ($null -eq $pkg) { Check 'package built' $false; Finish 'uninstall_removes_service_cleanly'; return }
    $svc = "$base-un"
    $d = Join-Path $work $svc
    $before = @(Get-ChildItem -LiteralPath $work -Force | ForEach-Object { $_.Name }) -join '|'
    $script:Fake.Calls.Clear()
    Install-Test $svc $d
    Check "install (fake admin): exit 0 (got $script:rc): $($script:lines -join ' | ')" ($script:rc -eq 0)
    Check 'only the install dir is new in the temp dir' ((@(Get-ChildItem -LiteralPath $work -Force | Where-Object { $_.Name -ne $svc -and $_.Name -notlike 'site-*' } | ForEach-Object { $_.Name }) -join '|') -eq (@($before -split '\|' | Where-Object { $_ -notlike 'site-*' }) -join '|'))
    Check 'service registered (STOPPED, not started)' ($script:Fake.Services[$svc] -eq 'STOPPED')
    Check 'binaries copied' ((Test-Path -LiteralPath (Join-Path $d 'bin/toolaah-service.exe')) -and (Test-Path -LiteralPath (Join-Path $d 'bin/toolaah-core-bin.exe')))
    Check 'site.toml names the install dir' ([IO.File]::ReadAllText((Join-Path $d 'site.toml')).Contains("'$d"))
    Check 'secrets are exactly the generated three' ((@(Get-ChildItem -LiteralPath (Join-Path $d 'secrets') | ForEach-Object { $_.Name } | Sort-Object) -join ',') -eq 'core_bridge_token,pg_app_password,pg_mon_password')
    Check 'secrets dir owner-only' (Test-OwnerOnly (Join-Path $d 'secrets'))
    foreach ($f in @(Get-ChildItem -LiteralPath (Join-Path $d 'secrets'))) {
        Check "$($f.Name) owner-only" (Test-OwnerOnly $f.FullName)
        Check "$($f.Name) is 43 URL-safe characters" ([IO.File]::ReadAllText($f.FullName) -cmatch '^[A-Za-z0-9_-]{43}$')
        Check "$($f.Name) value never printed" (-not ($script:lines -join "`n").Contains([IO.File]::ReadAllText($f.FullName)))
    }
    $keep = @{}
    foreach ($f in @(Get-ChildItem -LiteralPath (Join-Path $d 'secrets'))) { $keep[$f.Name] = [IO.File]::ReadAllText($f.FullName) }
    Run { Invoke-ToolaahServiceCommand 'start' (Opts start @('--install-dir', $d)) $fakeSys }
    Check "start: exit 0 (got $script:rc)" ($script:rc -eq 0 -and $script:Fake.Services[$svc] -eq 'RUNNING')
    [IO.File]::WriteAllText((Join-Path $d 'data/marker'), 'keep-me', $utf8)
    foreach ($bad in @('--purge', '--purge-dat', '--purge-data=yes', '-PurgeData', '--dry')) {
        $threw = $false
        try { $null = Opts uninstall @('--install-dir', $d, $bad) } catch { $threw = $true }
        Check "uninstall $bad refused as usage" $threw
    }
    Run { Invoke-ToolaahUninstall (Opts uninstall @('--install-dir', $d, '--purge-data', '--dry-run')) $fakeSys }
    Check "purge dry run: exit 0 (got $script:rc)" ($script:rc -eq 0)
    Check 'purge dry run changed nothing' ((Test-Path -LiteralPath (Join-Path $d 'bin')) -and $script:Fake.Services[$svc] -eq 'RUNNING')
    $script:Fake.Calls.Clear()
    Run { Invoke-ToolaahUninstall (Opts uninstall @('--install-dir', $d)) $fakeSys }
    Check "uninstall: exit 0 (got $script:rc): $($script:lines -join ' | ')" ($script:rc -eq 0)
    Check 'service stopped first' (@(CallsMatching "^sc\.exe stop $svc$").Count -eq 1)
    Check 'service deleted' (@(CallsMatching "^sc\.exe delete $svc$").Count -eq 1)
    Check 'service gone' (-not $script:Fake.Services.ContainsKey($svc))
    Check 'service account ACEs removed before the delete' (@(CallsMatching "^icacls\.exe .* /remove:g NT SERVICE\\$svc$").Count -ge 2)
    Check 'only data, backups and secrets kept' ((@(Get-ChildItem -LiteralPath $d -Force | ForEach-Object { $_.Name } | Sort-Object) -join ',') -eq 'backups,data,secrets')
    Check 'data kept' ([IO.File]::ReadAllText((Join-Path $d 'data/marker')) -eq 'keep-me')
    Check 'prints the purge command' (Has 'uninstall\.ps1 --install-dir .* --purge-data')
    # Reinstall over the kept data reuses the secrets.
    Install-Test $svc $d
    Check "reinstall over kept data: exit 0 (got $script:rc)" ($script:rc -eq 0)
    foreach ($k in $keep.Keys) { Check "$k kept byte for byte" ([IO.File]::ReadAllText((Join-Path $d "secrets/$k")) -eq $keep[$k]) }
    Run { Invoke-ToolaahUninstall (Opts uninstall @('--install-dir', $d, '--purge-data')) $fakeSys }
    Check "purge: exit 0 (got $script:rc)" ($script:rc -eq 0)
    Check 'purge removed the install dir' (-not (Test-Path -LiteralPath $d))
    Check 'purge removed the service' (-not $script:Fake.Services.ContainsKey($svc))
    # Never on a folder that is not a toolaah install.
    $other = Join-Path $work 'not-toolaah'
    [void][IO.Directory]::CreateDirectory($other)
    [IO.File]::WriteAllText((Join-Path $other 'x.txt'), 'x', $utf8)
    Run { Invoke-ToolaahUninstall (Opts uninstall @('--install-dir', $other, '--purge-data')) $fakeSys }
    Check "non-toolaah dir: exit 3 (got $script:rc)" ($script:rc -eq 3)
    Check 'non-toolaah dir untouched' (Test-Path -LiteralPath (Join-Path $other 'x.txt'))
    Remove-Item -LiteralPath $other -Recurse -Force
    Finish 'uninstall_removes_service_cleanly'
}

function T-Backup {
    if ($null -eq $pkg) { Check 'package built' $false; Finish 'backup_restore_isolated'; return }
    $svc = "$base-bk"
    $d = Join-Path $work $svc
    Install-Test $svc $d
    Check "install: exit 0 (got $script:rc)" ($script:rc -eq 0)
    $site = Join-Path $d 'site.toml'
    $orig = [IO.File]::ReadAllText($site)
    [void][IO.Directory]::CreateDirectory((Join-Path $d 'data/import'))
    [IO.File]::WriteAllText((Join-Path $d 'data/marker'), 'before', $utf8)
    [IO.File]::WriteAllText((Join-Path $d 'data/import/r.csv'), 'a,b', $utf8)
    Run { Invoke-ToolaahBackup (Opts backup @('--install-dir', $d)) '20260101T000000Z' }
    Check "backup: exit 0 (got $script:rc): $($script:lines -join ' | ')" ($script:rc -eq 0)
    $zip = Join-Path $d 'backups/toolaah-backup-20260101T000000Z.zip'
    Check 'backup prints its file' (Has ('^backup: ' + [regex]::Escape($zip) + '$'))
    $names = @()
    if (Test-Path -LiteralPath $zip) {
        $z = [IO.Compression.ZipFile]::OpenRead($zip)
        try { $names = @($z.Entries | ForEach-Object { $_.FullName } | Sort-Object) } finally { $z.Dispose() }
    }
    Check "backup holds site.toml and data only, no secrets (got $($names -join ','))" (($names -join ',') -eq 'data/import/r.csv,data/marker,site.toml')
    Check 'backup has a .sha256' (Test-Path -LiteralPath "$zip.sha256")
    Run { Invoke-ToolaahBackup (Opts backup @('--install-dir', $d)) '20260101T000000Z' }
    Check "same stamp again: exit 4 (got $script:rc)" ($script:rc -eq 4)
    [IO.File]::WriteAllText((Join-Path $d 'data/marker'), 'after', $utf8)
    [IO.File]::AppendAllText($site, "# changed after the backup`n")
    $script:Fake.Services[$svc] = 'RUNNING'
    Run { Invoke-ToolaahRestore (Opts restore @('--install-dir', $d, '--backup', $zip)) $fakeSys }
    Check "restore while running: exit 4 (got $script:rc)" ($script:rc -eq 4)
    Check 'restore while running: says stop first' (Has 'run stop\.ps1 first')
    Check 'restore while running: data unchanged' ([IO.File]::ReadAllText((Join-Path $d 'data/marker')) -eq 'after')
    $script:Fake.Services[$svc] = 'STOPPED'
    $script:Fake.Calls.Clear()
    Run { Invoke-ToolaahRestore (Opts restore @('--install-dir', $d, '--backup', $zip)) $fakeSys }
    Check "restore: exit 0 (got $script:rc): $($script:lines -join ' | ')" ($script:rc -eq 0)
    Check 'restore gives the service account modify on the new data dir again' (@(CallsMatching ('^icacls\.exe ' + [regex]::Escape((Join-Path $d 'data')) + ' /grant NT SERVICE\\' + $svc + ':\(OI\)\(CI\)M$')).Count -eq 1)
    Check 'data restored' ([IO.File]::ReadAllText((Join-Path $d 'data/marker')) -eq 'before')
    Check 'site.toml restored' ([IO.File]::ReadAllText($site) -eq $orig)
    Check 'secrets untouched' (@(Get-ChildItem -LiteralPath (Join-Path $d 'secrets')).Count -eq 3)
    Check 'no staging left' (@(Get-ChildItem -LiteralPath $d -Force | Where-Object { $_.Name -like '.restore*' }).Count -eq 0)
    # A tampered backup, and one whose entry points outside the install.
    $evil = Join-Path $d 'backups/evil.zip'
    $fs = New-Object IO.FileStream($evil, [IO.FileMode]::CreateNew)
    $za = New-Object IO.Compression.ZipArchive($fs, [IO.Compression.ZipArchiveMode]::Create)
    foreach ($n in @('site.toml', 'data/../../escaped.txt')) {
        $s = $za.CreateEntry($n).Open(); $b = $utf8.GetBytes('x'); $s.Write($b, 0, $b.Length); $s.Dispose()
    }
    $za.Dispose(); $fs.Dispose()
    $h = (Get-FileHash -LiteralPath $evil -Algorithm SHA256).Hash.ToLower()
    [IO.File]::WriteAllText("$evil.sha256", "$h  evil.zip`n", $utf8)
    Run { Invoke-ToolaahRestore (Opts restore @('--install-dir', $d, '--backup', $evil)) $fakeSys }
    Check "entry outside the install: exit 4 (got $script:rc)" ($script:rc -eq 4)
    Check 'nothing written outside the install' (-not (Test-Path -LiteralPath (Join-Path $work 'escaped.txt')))
    Check 'data unchanged after the refusal' ([IO.File]::ReadAllText((Join-Path $d 'data/marker')) -eq 'before')
    [IO.File]::WriteAllText("$zip.sha256", ('0' * 64) + "  x.zip`n", $utf8)
    Run { Invoke-ToolaahRestore (Opts restore @('--install-dir', $d, '--backup', $zip)) $fakeSys }
    Check "checksum mismatch: exit 4 (got $script:rc)" ($script:rc -eq 4)
    $notInstall = Join-Path $work 'not-an-install'
    [void][IO.Directory]::CreateDirectory($notInstall)
    Run { Invoke-ToolaahBackup (Opts backup @('--install-dir', $notInstall)) '20260101T000001Z' }
    Check "backup of a non-install dir: exit 4 (got $script:rc)" ($script:rc -eq 4)
    Check 'non-install dir untouched' (@(Get-ChildItem -LiteralPath $notInstall -Force).Count -eq 0)
    Remove-Item -LiteralPath $notInstall -Recurse -Force
    Run { Invoke-ToolaahUninstall (Opts uninstall @('--install-dir', $d, '--purge-data')) $fakeSys }
    Check "purge: exit 0 (got $script:rc)" ($script:rc -eq 0)
    Finish 'backup_restore_isolated'
}

function T-Readme {
    $readme = Join-Path $root 'packaging/README-INSTALL.md'
    $t = Get-Content -LiteralPath $readme
    $in = $false
    $steps = 0
    $heads = 0
    foreach ($l in $t) {
        if ($l -match '^## ') { $in = ($l -eq '## Steps'); if ($in) { $heads++ }; continue }
        if ($in -and $l -match '^[0-9]+\. ') { $steps++ }
    }
    Check 'one ## Steps section' ($heads -eq 1)
    Check "5 to 8 numbered steps (got $steps)" ($steps -ge 5 -and $steps -le 8)
    $all = [IO.File]::ReadAllText($readme)
    Check 'no container or VPN install or login step' ($all -notmatch '(?i)docker|tailscale')
    Check 'says --purge-data is typed in full' ($all -match '--purge-data`, typed in full')
    Check 'says it is a draft for Valmiki' ($all -match 'DRAFT' -and $all -match 'Valmiki')
    $c = [IO.File]::ReadAllText((Join-Path $root 'packaging/CHECKLIST.md'))
    foreach ($w in @('G7 PASS', 'G8 go', 'G-PC', 'Run as administrator', 'codex login', 'Claude Code CLI', 'ai-cli-home',
            'Backup and restore test', 'IMPORT.md', 'row 107', 'toolaah-pkgtest-', 'Other software undisturbed', 'Cut over')) {
        Check "CHECKLIST.md names $w" ($c.Contains($w))
    }
    $r = [IO.File]::ReadAllText((Join-Path $root 'packaging/ROLLBACK.md'))
    foreach ($w in @('FR-66', 'row 107', 'FAIL row', 'uninstall.ps1', 'read-only')) { Check "ROLLBACK.md names $w" ($r.Contains($w)) }
    Finish 'readme_steps_5_to_8'
}

function T-Teardown {
    if ($null -ne $script:listener) { $script:listener.Stop() }
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    $left = @(Get-ChildItem -LiteralPath $tempRoot -Force -Filter 'toolaah-pkgtest-*' -ErrorAction SilentlyContinue | Where-Object { $_.Name -like "$base*" } | ForEach-Object { $_.FullName })
    Check "no toolaah-pkgtest file left (left: $($left -join ', '))" ($left.Count -eq 0)
    Check "no service left in the fake manager ($(@($script:Fake.Services.Keys) -join ', '))" ($script:Fake.Services.Count -eq 0)
    if ($onWindows) {
        Check 'no toolaah-pkgtest-* Windows service' (@(Get-Service -Name 'toolaah-pkgtest-*' -ErrorAction SilentlyContinue).Count -eq 0)
        foreach ($k in @('HKCU:\Software\Microsoft\Windows\CurrentVersion\Run', 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Run')) {
            $p = Get-ItemProperty -LiteralPath $k -ErrorAction SilentlyContinue
            $hits = @()
            if ($p) { $hits = @($p.PSObject.Properties | Where-Object { "$($_.Name) $($_.Value)" -match 'toolaah-pkgtest' }) }
            Check "no toolaah-pkgtest autostart entry in $k" ($hits.Count -eq 0)
        }
    }
    Finish 'teardown_leaves_no_pkgtest_artifacts'
}

try {
    T-Zip
    T-DryRun
    T-Port
    T-Prod
    T-ExistingService
    T-Register
    T-Uninstall
    T-Backup
    T-Readme
} catch {
    Write-Output "FAIL test run stopped: $($_.Exception.Message)"
    $script:failed = $true
} finally {
    T-Teardown
}
if ($script:failed) { exit 1 }
exit 0

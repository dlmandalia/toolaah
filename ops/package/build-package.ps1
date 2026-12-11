# U4.01 builds the Windows zip toolaah-<version>-win-x64.zip (M33). Twin of build-package.sh.
#   pwsh -File ops/package/build-package.ps1 --bin-dir DIR --out-dir DIR
# --bin-dir holds the two Windows exes the zip ships: toolaah-core-bin.exe (cargo build --release
# -p toolaah-core-bin --target x86_64-pc-windows-msvc) and toolaah-service.exe
# (packaging/service-host). The file list is packaging/manifest.txt; the version is the
# [workspace.package] version in Cargo.toml. Fails closed, making no zip, when an exe is missing
# or is not a Windows (MZ) file, when the zip exists already, or when a shipped text file names
# a secret, the AI API key or a container or VPN runtime. Also runs on Windows PowerShell 5.1.
# Reads no env vars.
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

function Stop-Build([string]$Message, [int]$Code) {
    [Console]::Error.WriteLine("build-package: $Message")
    exit $Code
}

$binDir = ''
$outDir = ''
$i = 0
while ($i -lt $args.Count) {
    if (@('--bin-dir', '--out-dir') -notcontains $args[$i] -or $i + 1 -ge $args.Count -or $args[$i + 1] -eq '') {
        Stop-Build 'usage: build-package.ps1 --bin-dir DIR --out-dir DIR' 2
    }
    if ($args[$i] -eq '--bin-dir') { $binDir = $args[$i + 1] } else { $outDir = $args[$i + 1] }
    $i += 2
}
if ($binDir -eq '' -or $outDir -eq '') { Stop-Build 'usage: build-package.ps1 --bin-dir DIR --out-dir DIR' 2 }

$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$forbidden = 'openai_key|openai_api_key|docker|tailscale|BEGIN [A-Z ]*PRIVATE KEY'
$text = @('.ps1', '.md', '.toml', '.csv', '.txt')
$utf8 = New-Object Text.UTF8Encoding($false)

$version = $null
$section = ''
foreach ($line in Get-Content -LiteralPath (Join-Path $root 'Cargo.toml')) {
    if ($line -match '^\s*\[([^\]]+)\]') { $section = $Matches[1]; continue }
    if ($section -eq 'workspace.package' -and $line -match '^\s*version\s*=\s*"([^"]+)"') { $version = $Matches[1]; break }
}
if (-not $version) { Stop-Build 'FAIL no [workspace.package] version in Cargo.toml' 3 }
$name = "toolaah-$version-win-x64"

$files = New-Object System.Collections.ArrayList
foreach ($line in Get-Content -LiteralPath (Join-Path (Join-Path $root 'packaging') 'manifest.txt')) {
    if ($line.Trim() -eq '' -or $line.StartsWith('#')) { continue }
    $dest, $src = -split $line
    $path = if ($src.StartsWith('bin:')) { Join-Path $binDir $src.Substring(4) } else { Join-Path $root $src }
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { Stop-Build "FAIL missing $path" 3 }
    $data = [IO.File]::ReadAllBytes($path)
    if ($src.StartsWith('bin:') -and ($data.Length -lt 2 -or $data[0] -ne 0x4D -or $data[1] -ne 0x5A)) {
        Stop-Build "FAIL $path is not a Windows exe" 3
    }
    if ($text -contains [IO.Path]::GetExtension($dest) -and $utf8.GetString($data) -match $forbidden) {
        Stop-Build "FAIL $dest names a forbidden word ($($Matches[0]))" 3
    }
    [void]$files.Add(@($dest, $data))
}
[void]$files.Add(@('VERSION', $utf8.GetBytes("$version`n")))
$sha = [Security.Cryptography.SHA256]::Create()
$sums = ''
foreach ($f in $files) {
    $hex = -join ($sha.ComputeHash([byte[]]$f[1]) | ForEach-Object { $_.ToString('x2') })
    $sums += "$hex  $($f[0])`n"
}
[void]$files.Add(@('SHA256SUMS', $utf8.GetBytes($sums)))

[void][IO.Directory]::CreateDirectory($outDir)
$out = Join-Path $outDir "$name.zip"
if (Test-Path -LiteralPath $out) { Stop-Build "FAIL $out exists already" 3 }
Add-Type -AssemblyName System.IO.Compression
$fs = New-Object IO.FileStream($out, [IO.FileMode]::CreateNew)
try {
    $zip = New-Object IO.Compression.ZipArchive($fs, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($f in $files) {
            $s = $zip.CreateEntry("$name/$($f[0])").Open()
            try { $s.Write([byte[]]$f[1], 0, $f[1].Length) } finally { $s.Dispose() }
        }
    } finally { $zip.Dispose() }
} finally { $fs.Dispose() }
Write-Output $out

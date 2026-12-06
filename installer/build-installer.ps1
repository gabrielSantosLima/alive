#Requires -Version 5.1
<#
.SYNOPSIS
Build the Alive online and/or offline Inno Setup installers.
#>
[CmdletBinding()]
param(
    [string]$Version = "0.1.0",
    [string]$AliveExe = "",
    [ValidateSet("both", "online", "offline")]
    [string]$Mode = "both",
    [string]$OutputDir = "",
    [string]$FfmpegZip = "",
    [string]$PfxPath = "",
    [string]$PfxPassword = "",
    [switch]$SkipFfmpegValidation
)

$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$Root = Split-Path -Parent $PSScriptRoot
$LockPath = Join-Path $PSScriptRoot "ffmpeg.lock.json"
$IssPath = Join-Path $PSScriptRoot "inno\alive.iss"

if (-not $AliveExe) {
    $AliveExe = Join-Path $Root "target\release\alive.exe"
}
if (-not (Test-Path $AliveExe)) {
    throw "alive.exe not found at $AliveExe. Run 'cargo build --release --locked' first."
}
$AliveExe = (Resolve-Path $AliveExe).Path

if (-not $OutputDir) {
    $OutputDir = Join-Path $Root "dist"
}
New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
$OutputDir = (Resolve-Path $OutputDir).Path

$lock = Get-Content $LockPath -Raw | ConvertFrom-Json
$cacheDir = Join-Path $PSScriptRoot ".cache"
New-Item -ItemType Directory -Force -Path $cacheDir | Out-Null

$isccCandidates = @(
    (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe"),
    "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
    "C:\Program Files\Inno Setup 6\ISCC.exe"
)
$iscc = $isccCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) {
    throw "ISCC.exe not found. Install Inno Setup 6 first."
}

function Get-Sha256([string]$Path) {
    (Get-FileHash -Algorithm SHA256 -Path $Path).Hash.ToLowerInvariant()
}

function Get-SignTool {
    $roots = @(
        (Join-Path ${env:ProgramFiles(x86)} "Windows Kitsin"),
        (Join-Path $env:ProgramFiles "Windows Kitsin")
    )
    foreach ($root in $roots) {
        if (Test-Path $root) {
            $tool = Get-ChildItem -Path $root -Recurse -Filter "signtool.exe" -ErrorAction SilentlyContinue |
                Where-Object { $_.Directory.Name -eq "x64" } |
                Sort-Object FullName -Descending |
                Select-Object -First 1
            if ($tool) { return $tool.FullName }
        }
    }
    return $null
}

function Sign-File([string]$Path) {
    if (-not $PfxPath) { return }
    $signtool = Get-SignTool
    if (-not $signtool) { throw "signtool.exe not found; cannot sign $Path." }
    Write-Host "  Signing $(Split-Path $Path -Leaf)"
    & $signtool sign /fd SHA256 /f $PfxPath /p $PfxPassword /tr http://timestamp.digicert.com /td SHA256 $Path | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "signtool failed for $Path." }
}

function Get-FfmpegArchive {
    if ($FfmpegZip) {
        $zip = (Resolve-Path $FfmpegZip).Path
    } else {
        $zip = Join-Path $cacheDir ("ffmpeg-{0}-{1}.zip" -f $lock.version, $lock.build)
        if (-not (Test-Path $zip)) {
            Write-Host "  Downloading FFmpeg $($lock.version) from $($lock.url)"
            Invoke-WebRequest -UseBasicParsing -Uri $lock.url -OutFile $zip
        }
    }
    $actual = Get-Sha256 $zip
    if ($actual -ne $lock.sha256) {
        throw "FFmpeg archive hash mismatch. Expected $($lock.sha256), got $actual."
    }
    return $zip
}

function Get-FfmpegExe([string]$Zip) {
    $extractDir = Join-Path $cacheDir ("ffmpeg-{0}-{1}" -f $lock.version, $lock.build)
    if (-not (Test-Path (Join-Path $extractDir "ffmpeg-*\bin\ffmpeg.exe"))) {
        Remove-Item -Recurse -Force $extractDir -ErrorAction SilentlyContinue
        Expand-Archive -Path $Zip -DestinationPath $extractDir -Force
    }
    $exe = Get-ChildItem -Path $extractDir -Recurse -Filter "ffmpeg.exe" |
        Where-Object { $_.Directory.Name -eq "bin" } |
        Select-Object -First 1
    if (-not $exe) {
        throw "ffmpeg.exe not found inside $Zip."
    }
    $actual = Get-Sha256 $exe.FullName
    if ($actual -ne $lock.ffmpeg_exe_sha256) {
        throw "ffmpeg.exe hash mismatch. Expected $($lock.ffmpeg_exe_sha256), got $actual."
    }
    return $exe.FullName
}

function Test-Ffmpeg([string]$Path) {
    if ($SkipFfmpegValidation) {
        return
    }
    $filters = (& $Path -hide_banner -filters 2>&1 | Out-String)
    $encoders = (& $Path -hide_banner -encoders 2>&1 | Out-String)
    if ($filters -notmatch "ddagrab") { throw "FFmpeg is missing the ddagrab filter." }
    if ($encoders -notmatch "h264_nvenc") { throw "FFmpeg is missing h264_nvenc." }
    if ($encoders -notmatch "libx264") { throw "FFmpeg is missing libx264." }
    if ($encoders -notmatch "libx265") { throw "FFmpeg is missing libx265." }
}

function New-Stage([string]$Name) {
    $stage = Join-Path $OutputDir ("stage-" + $Name)
    Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force -Path $stage | Out-Null
    Copy-Item $AliveExe (Join-Path $stage "alive.exe") -Force
    Copy-Item (Join-Path $Root "README.md") $stage -Force
    Copy-Item (Join-Path $Root "LICENSE") $stage -Force
    Copy-Item (Join-Path $Root "THIRD_PARTY_NOTICES.md") $stage -Force
    Copy-Item (Join-Path $Root "licenses") (Join-Path $stage "licenses") -Recurse -Force
    return $stage
}

function Build-Installer([string]$Name, [int]$Bundle, [string]$Stage) {
    $outFile = if ($Bundle -eq 1) { "AliveSetup-$Version-offline.exe" } else { "AliveSetup-$Version.exe" }
    $args = @(
        "/DAppVersion=$Version",
        "/DSourceDir=$Stage",
        "/DOutputDir=$OutputDir",
        "/DBundleFFmpeg=$Bundle",
        "/DFfmpegUrl=$($lock.url)",
        "/DFfmpegSha256=$($lock.sha256)",
        "/DFfmpegSize=$($lock.size_bytes)",
        $IssPath
    )
    Write-Host "  Compiling $outFile"
    & $iscc @args | Out-Host
    if ($LASTEXITCODE -ne 0) {
        throw "ISCC failed with exit code $LASTEXITCODE."
    }
    $path = Join-Path $OutputDir $outFile
    if (-not (Test-Path $path)) {
        throw "Expected installer not found: $path"
    }
    Sign-File $path
    return $path
}

Sign-File $AliveExe

$built = @()

if ($Mode -in @("both", "online")) {
    $stage = New-Stage "online"
    $built += Build-Installer "online" 0 $stage
    Remove-Item -Recurse -Force $stage
}

if ($Mode -in @("both", "offline")) {
    $zip = Get-FfmpegArchive
    $ffmpeg = Get-FfmpegExe $zip
    Test-Ffmpeg $ffmpeg
    $stage = New-Stage "offline"
    Copy-Item $ffmpeg (Join-Path $stage "ffmpeg.exe") -Force
    $built += Build-Installer "offline" 1 $stage
    Remove-Item -Recurse -Force $stage
}

$hashLines = foreach ($file in $built) {
    "{0}  {1}" -f (Get-Sha256 $file), (Split-Path $file -Leaf)
}
$hashFile = Join-Path $OutputDir "SHA256SUMS.txt"
Set-Content -Path $hashFile -Value $hashLines -Encoding ASCII

Write-Host ""
Write-Host "Built:"
$built | ForEach-Object { Write-Host "  $_" }
Write-Host "  $hashFile"

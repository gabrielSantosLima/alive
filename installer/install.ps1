param(
    [string]$Source = "",
    [switch]$DesktopShortcut,
    [switch]$NoLaunch
)

$ErrorActionPreference = "Stop"
$ExeName = "alive.exe"
$Version = "1.0.0"
$InstallDir = Join-Path $env:LOCALAPPDATA "Programs\Alive"

if (-not $Source) {
    $candidates = @(
        (Join-Path $PSScriptRoot "alive.exe"),
        (Join-Path $PSScriptRoot "..\dist\alive.exe"),
        (Join-Path $PSScriptRoot "..\target\release\alive.exe")
    )
    $Source = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $Source -or -not (Test-Path $Source)) {
    throw "alive.exe not found. Build with 'cargo build --release' or pass -Source <folder>."
}
$SourceDir = Split-Path -Parent (Resolve-Path $Source)
$AppExe = Join-Path $InstallDir $ExeName

Write-Host ""
Write-Host "  Alive 1.0 - installer" -ForegroundColor Red
Write-Host "  High-performance screen recorder"
Write-Host ""

Get-Process -Name "alive" -ErrorAction SilentlyContinue | Stop-Process -Force
$deadline = (Get-Date).AddSeconds(5)
while ((Get-Process -Name "alive" -ErrorAction SilentlyContinue) -and ((Get-Date) -lt $deadline)) {
    Start-Sleep -Milliseconds 200
}

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Copy-Item (Join-Path $SourceDir $ExeName) $AppExe -Force

$ffmpegSource = $null
$bundled = Join-Path $SourceDir "ffmpeg.exe"
if (Test-Path $bundled) {
    $ffmpegSource = $bundled
} else {
    $cmd = Get-Command ffmpeg.exe -ErrorAction SilentlyContinue
    if ($cmd) { $ffmpegSource = $cmd.Source }
}
if ($ffmpegSource) {
    Write-Host "  - FFmpeg: $ffmpegSource"
    Copy-Item $ffmpegSource (Join-Path $InstallDir "ffmpeg.exe") -Force
} else {
    Write-Warning "FFmpeg not found. Install it with: winget install Gyan.FFmpeg"
}

$shell = New-Object -ComObject WScript.Shell
$startMenu = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
$shortcut = $shell.CreateShortcut((Join-Path $startMenu "Alive.lnk"))
$shortcut.TargetPath = $AppExe
$shortcut.WorkingDirectory = $InstallDir
$shortcut.IconLocation = $AppExe + ",0"
$shortcut.Description = "Alive - Screen Recorder"
$shortcut.Save()

if ($DesktopShortcut) {
    $desktop = [Environment]::GetFolderPath("Desktop")
    $shortcut = $shell.CreateShortcut((Join-Path $desktop "Alive.lnk"))
    $shortcut.TargetPath = $AppExe
    $shortcut.WorkingDirectory = $InstallDir
    $shortcut.IconLocation = $AppExe + ",0"
    $shortcut.Description = "Alive - Screen Recorder"
    $shortcut.Save()
}

$uninstallScript = @'
$ErrorActionPreference = "SilentlyContinue"
$InstallDir = Join-Path $env:LOCALAPPDATA "Programs\Alive"
Get-Process -Name "alive" -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 400
Remove-Item (Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Alive.lnk") -Force
Remove-Item (Join-Path ([Environment]::GetFolderPath("Desktop")) "Alive.lnk") -Force
Remove-Item "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Alive" -Recurse -Force
Remove-Item "HKCU:\Software\Microsoft\Windows\CurrentVersion\App Paths\alive.exe" -Recurse -Force
$cmd = 'timeout /t 2 >nul & rmdir /s /q "' + $InstallDir + '"'
Start-Process -WindowStyle Hidden -FilePath "cmd.exe" -ArgumentList "/c", $cmd
Write-Host "Alive has been removed."
'@
Set-Content -Path (Join-Path $InstallDir "uninstall.ps1") -Value $uninstallScript -Encoding ASCII

$uninstallKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Alive"
New-Item -Path $uninstallKey -Force | Out-Null
$sizeKb = [int]((Get-ChildItem $InstallDir -Recurse -File | Measure-Object Length -Sum).Sum / 1KB)
Set-ItemProperty $uninstallKey "DisplayName" "Alive - Screen Recorder"
Set-ItemProperty $uninstallKey "DisplayVersion" $Version
Set-ItemProperty $uninstallKey "Publisher" "Alive"
Set-ItemProperty $uninstallKey "DisplayIcon" ($AppExe + ",0")
Set-ItemProperty $uninstallKey "InstallLocation" $InstallDir
Set-ItemProperty $uninstallKey "EstimatedSize" $sizeKb -Type DWord
Set-ItemProperty $uninstallKey "NoModify" 1 -Type DWord
Set-ItemProperty $uninstallKey "NoRepair" 1 -Type DWord
Set-ItemProperty $uninstallKey "UninstallString" ('powershell.exe -NoProfile -ExecutionPolicy Bypass -File "' + (Join-Path $InstallDir "uninstall.ps1") + '"')

$appPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\App Paths\alive.exe"
New-Item -Path $appPath -Force | Out-Null
Set-Item -Path $appPath -Value $AppExe
Set-ItemProperty $appPath "Path" $InstallDir

Write-Host ""
Write-Host "  Installed at: $InstallDir" -ForegroundColor Green
Write-Host "  Start Menu shortcut: Alive"
Write-Host "  Uninstall: Settings > Apps > Alive"
Write-Host ""

if (-not $NoLaunch) {
    Start-Process -FilePath $AppExe -WorkingDirectory $InstallDir
    Write-Host "  Alive started. Look for the tray icon." -ForegroundColor DarkGray
}

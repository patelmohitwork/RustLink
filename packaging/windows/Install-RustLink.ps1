# RustLink for Windows — Per-User Installer (no admin required)
$ErrorActionPreference = "Stop"

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$srcExe = Join-Path $scriptDir "rustlink.exe"
if (-not (Test-Path $srcExe)) {
    Write-Host "ERROR: rustlink.exe not found next to Install-RustLink.ps1" -ForegroundColor Red
    exit 1
}

$installDir = Join-Path $env:LOCALAPPDATA "Programs\RustLink"
Write-Host "Installing RustLink to $installDir ..." -ForegroundColor Cyan

# Stop any running instance cleanly before replacing the executable
Get-Process rustlink -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 300

New-Item -ItemType Directory -Force -Path $installDir | Out-Null
Copy-Item -Path $srcExe -Destination (Join-Path $installDir "rustlink.exe") -Force

# Copy any sidecar DLLs if bundled alongside the installer
Get-ChildItem -Path $scriptDir -Filter "*.dll" -File | ForEach-Object {
    Copy-Item -Path $_.FullName -Destination (Join-Path $installDir $_.Name) -Force
}

$lic = Join-Path $scriptDir "LICENSE"
if (Test-Path $lic) {
    Copy-Item -Path $lic -Destination (Join-Path $installDir "LICENSE") -Force
}
$uninst = Join-Path $scriptDir "Uninstall-RustLink.cmd"
if (Test-Path $uninst) {
    Copy-Item -Path $uninst -Destination (Join-Path $installDir "Uninstall-RustLink.cmd") -Force
}

# Create Start Menu & Desktop shortcuts
$targetExe = Join-Path $installDir "rustlink.exe"
$wsh = New-Object -ComObject WScript.Shell

$startMenuDir = Join-Path ([Environment]::GetFolderPath("StartMenu")) "Programs"
$startLnk = $wsh.CreateShortcut((Join-Path $startMenuDir "RustLink.lnk"))
$startLnk.TargetPath = $targetExe
$startLnk.WorkingDirectory = $installDir
$startLnk.Description = "RustLink — Encrypted Windows & Android Companion"
$startLnk.Save()

$desktopLnk = $wsh.CreateShortcut((Join-Path ([Environment]::GetFolderPath("Desktop")) "RustLink.lnk"))
$desktopLnk.TargetPath = $targetExe
$desktopLnk.WorkingDirectory = $installDir
$desktopLnk.Description = "RustLink — Encrypted Windows & Android Companion"
$desktopLnk.Save()

# Register per-user Add/Remove Programs uninstall entry (no admin needed)
$regPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\RustLink"
New-Item -Path $regPath -Force | Out-Null
Set-ItemProperty -Path $regPath -Name "DisplayName" -Value "RustLink"
Set-ItemProperty -Path $regPath -Name "DisplayVersion" -Value "0.1.3"
Set-ItemProperty -Path $regPath -Name "Publisher" -Value "RustLink"
Set-ItemProperty -Path $regPath -Name "InstallLocation" -Value $installDir
Set-ItemProperty -Path $regPath -Name "DisplayIcon" -Value $targetExe
Set-ItemProperty -Path $regPath -Name "UninstallString" -Value ('cmd /c "' + (Join-Path $installDir "Uninstall-RustLink.cmd") + '"')
Set-ItemProperty -Path $regPath -Name "NoModify" -Type DWord -Value 1
Set-ItemProperty -Path $regPath -Name "NoRepair" -Type DWord -Value 1

# Add private-network Windows Firewall rule only if running elevated; otherwise Windows prompts automatically on first launch
$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if ($isAdmin) {
    netsh advfirewall firewall delete rule name="RustLink Companion" | Out-Null
    netsh advfirewall firewall add rule name="RustLink Companion" dir=in action=allow program="$targetExe" enable=yes profile=private,domain | Out-Null
}

Write-Host ""
Write-Host "RustLink installed successfully!" -ForegroundColor Green
Write-Host "  Location : $installDir"
Write-Host "  Shortcuts: Start Menu + Desktop"
Write-Host "  Note     : If Windows SmartScreen warns on first launch, click 'More info' -> 'Run anyway'."
Write-Host "             If Windows Firewall prompts, allow Private networks so your phone can connect."
Write-Host ""

Start-Process -FilePath $targetExe -WorkingDirectory $installDir

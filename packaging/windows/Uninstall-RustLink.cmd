@echo off
title Uninstall RustLink
echo Closing RustLink if running...
taskkill /F /IM rustlink.exe >nul 2>&1
timeout /t 1 /nobreak >nul

echo Removing shortcuts and startup registration...
del /Q "%APPDATA%\Microsoft\Windows\Start Menu\Programs\RustLink.lnk" >nul 2>&1
del /Q "%USERPROFILE%\Desktop\RustLink.lnk" >nul 2>&1
reg delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v "RustLink" /f >nul 2>&1
reg delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\RustLink" /f >nul 2>&1

echo Removing installed files...
set "TARGET=%LOCALAPPDATA%\Programs\RustLink"
if /I "%CD%"=="%TARGET%" cd /d "%TEMP%"
start "" cmd /c "timeout /t 1 /nobreak >nul & rmdir /S /Q ""%TARGET%"""
echo RustLink uninstalled. (Your synced database in %%APPDATA%%\rustlink was kept.)
pause

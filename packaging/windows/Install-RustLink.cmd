@echo off
title RustLink Installer
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0Install-RustLink.ps1"
if %ERRORLEVEL% NEQ 0 (
    echo.
    echo Installation failed with error code %ERRORLEVEL%.
    pause
    exit /b %ERRORLEVEL%
)
pause

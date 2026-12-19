@echo off
cd /d "%~dp0"
pwsh -STA -NoProfile -File .\qr.ps1
if errorlevel 1 pause

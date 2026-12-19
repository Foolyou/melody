@echo off
cd /d "%~dp0"
pwsh -NoProfile -File .\stop-remote.ps1
if errorlevel 1 pause

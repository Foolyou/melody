@echo off
cd /d "%~dp0"
set "POCKET_HOME="
pwsh -NoProfile -File .\remote.ps1
if errorlevel 1 pause

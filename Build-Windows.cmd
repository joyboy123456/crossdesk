@echo off
echo Building and publishing a PUBLIC GitHub prerelease including the source snapshot.
powershell.exe -NoProfile -File "%~dp0scripts\build-windows.ps1" -Publish -ShowFolder
if errorlevel 1 pause

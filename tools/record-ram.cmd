@echo off
rem Double-cliquer pour enregistrer la memoire de Nyx (voir record-ram.ps1)
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0record-ram.ps1"
pause

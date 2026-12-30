@echo off
rem Builds the program and its installer on this PC: see scripts\build-installer.ps1
where pwsh >nul 2>&1 && (set "SHELL_EXE=pwsh") || (set "SHELL_EXE=powershell")
%SHELL_EXE% -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\build-installer.ps1" %*

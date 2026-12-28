@echo off
setlocal
title Scanner Map trainer
cd /d "%~dp0"
set "UV_INSTALL_DIR=%~dp0bin"
set "UV_NO_MODIFY_PATH=1"
where uv >nul 2>nul && set "UV=uv"
if not defined UV if exist "%~dp0bin\uv.exe" set "UV=%~dp0bin\uv.exe"
if not defined UV (
  echo Getting uv, which looks after Python for this folder...
  powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://astral.sh/uv/install.ps1 | iex"
  set "UV=%~dp0bin\uv.exe"
)
echo The first time, about 4 GB is downloaded. After that it starts right away.
"%UV%" run --script train.py %*
echo.
pause

@echo off
rem Double-click this file to open Notes on Windows.
rem The first time, it installs what's missing (with your OK) and builds the app, which takes
rem about 10 minutes. After that it opens Notes straight away, rebuilding only when the code
rem changed (after "git pull").
setlocal
cd /d "%~dp0"
title Notes

rem Rust, the language Notes is written in (a new install isn't on PATH until a new window).
where cargo >nul 2>nul
if errorlevel 1 if exist "%USERPROFILE%\.cargo\bin\cargo.exe" set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
where cargo >nul 2>nul
if not errorlevel 1 goto build

echo.
echo Notes is built with Rust, which isn't installed yet. It also needs Microsoft's
echo C++ build tools.
where winget >nul 2>nul
if errorlevel 1 goto manual
choice /m "Install both now (this downloads a few GB)"
if errorlevel 2 goto manual
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --accept-package-agreements --accept-source-agreements --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install --id Rustlang.Rustup -e --accept-package-agreements --accept-source-agreements
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
where cargo >nul 2>nul
if not errorlevel 1 goto build
echo.
echo The install finished, but Rust isn't ready in this window yet.
echo Close this window and double-click this file again.
pause
exit /b 1

:manual
echo.
echo To install them yourself:
echo   1. Install "Build Tools for Visual Studio" from https://visualstudio.microsoft.com/downloads/
echo      and tick "Desktop development with C++".
echo   2. Install Rust from https://rustup.rs (run rustup-init.exe and press Enter).
echo Then double-click this file again.
start "" https://rustup.rs
pause
exit /b 1

:build
if not exist "target\release\notes.exe" (
  echo.
  echo Building Notes for the first time. This takes about 10 minutes; you can leave this window open.
) else (
  echo Checking for changes...
)
cargo build --release -p note-app
if errorlevel 1 (
  echo.
  echo Building Notes failed. The messages above say why.
  pause
  exit /b 1
)
start "" "target\release\notes.exe"
exit /b 0

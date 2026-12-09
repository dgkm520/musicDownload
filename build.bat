@echo off
setlocal
cd /d "%~dp0src-tauri"
cargo build --release
if errorlevel 1 (
  echo Build failed.
  exit /b 1
)
echo.
echo Output: %~dp0src-tauri\target\release\musicdownload.exe

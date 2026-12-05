@echo off
rem 从源码启动 ClipSoon（Tauri 开发模式）。
setlocal
cd /d "%~dp0"
if not exist node_modules (
  call npm install || exit /b 1
)
call npm run tauri dev

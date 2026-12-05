@echo off
rem 构建 Windows 安装包（产物位于 src-tauri\target\release\bundle）。
setlocal
cd /d "%~dp0"
if not exist node_modules (
  call npm install || exit /b 1
)
call npm run build

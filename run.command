#!/usr/bin/env bash
# 从源码启动 ClipSoon（Tauri 开发模式）。
set -euo pipefail
cd "$(dirname "$0")"

if ! command -v npm >/dev/null 2>&1; then
  echo "未找到 npm，请先安装 Node.js 22 或更高版本。" >&2
  exit 1
fi

# 先结束本仓库残留的旧实例，避免单实例锁让旧进程继续驻留。
pkill -f "ClipSoon.app/Contents/MacOS/ClipSoon" >/dev/null 2>&1 || true
pkill -f "src-tauri/target/debug/ClipSoon" >/dev/null 2>&1 || true

if [ ! -d node_modules ]; then
  npm install
fi

exec npm run tauri dev

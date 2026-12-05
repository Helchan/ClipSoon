#!/usr/bin/env bash
# 构建 macOS .app / .dmg（产物位于 src-tauri/target/release/bundle）。
set -euo pipefail
cd "$(dirname "$0")"

if [ ! -d node_modules ]; then
  npm install
fi

npm run build

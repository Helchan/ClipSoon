#!/usr/bin/env bash
# 清除 ClipSoon 在“辅助功能”里的旧授权记录并重新打开应用。
#
# 为什么需要：当前构建是 ad-hoc 签名，macOS 把辅助功能授权绑定到二进制的 CDHash，
# 每次重新打包 CDHash 都会变，旧记录就会变成“勾着但不生效”。重置后再授权，
# 记录才会指向当前这份程序。
set -euo pipefail
cd "$(dirname "$0")/.."

APP="${1:-/Applications/ClipSoon.app}"
if [ ! -d "$APP" ]; then
  echo "找不到应用：$APP" >&2
  echo "用法：$0 [/Applications/ClipSoon.app]" >&2
  exit 1
fi

echo "1/3 退出正在运行的 ClipSoon…"
osascript -e 'tell application "ClipSoon" to quit' >/dev/null 2>&1 || true
pkill -f "ClipSoon.app/Contents/MacOS/ClipSoon" >/dev/null 2>&1 || true
sleep 1

echo "2/3 清除旧的辅助功能授权记录…"
tccutil reset Accessibility com.clipsoon.app || true
tccutil reset PostEvent com.clipsoon.app >/dev/null 2>&1 || true

echo "3/3 重新启动 ClipSoon…"
open "$APP"
echo
echo "接下来请："
echo "  1) 在 ClipSoon 设置里点「去授权」；"
echo "  2) 在“隐私与安全性 → 辅助功能”中把 ClipSoon 打开（若列表为空，点 + 选择 $APP）；"
echo "  3) 切回 ClipSoon 设置，查看自动刷新的授权状态。"

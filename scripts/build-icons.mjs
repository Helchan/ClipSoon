#!/usr/bin/env node
/**
 * 从 `src-tauri/icons/icon.svg` 与 `tray-template.svg` 生成全部平台图标。
 *
 *   npm run icons
 *
 * 设计来源（与 Kestrix / Cutime 一致）：1024×1024 画布、96 px 内缩的 190 px 圆角磁贴、
 * 顶部高光与 1 px 亮边、居中白色字形 + 轻微投影。菜单栏图标是单色模板图，
 * 只保留 alpha，由系统按菜单栏明暗自动着色。
 */

import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import sharp from "sharp";

process.chdir(fileURLToPath(new URL("../", import.meta.url)));

const iconDirectory = path.join("src-tauri", "icons");
const iconSvg = path.join(iconDirectory, "icon.svg");
const traySvg = path.join(iconDirectory, "tray-template.svg");

const workspace = mkdtempSync(path.join(tmpdir(), "clipsoon-icons-"));
try {
  const source = path.join(workspace, "ClipSoon-1024.png");
  await sharp(readFileSync(iconSvg), { density: 384 })
    .resize(1024, 1024)
    .png()
    .toFile(source);

  execFileSync(
    process.execPath,
    [path.join("node_modules", ".bin", "tauri"), "icon", source, "-o", iconDirectory],
    { stdio: "inherit" },
  );

  // 只发布桌面端，不需要 Tauri 默认生成的移动端图标目录。
  for (const mobile of ["android", "ios"]) {
    rmSync(path.join(iconDirectory, mobile), { recursive: true, force: true });
  }

  // 44×44 = 22 pt @2x，字形留 5 px 边距。
  await sharp(readFileSync(traySvg), { density: 384 })
    .resize(44, 44)
    .png()
    .toFile(path.join(iconDirectory, "tray-template.png"));

  writeFileSync(
    path.join(iconDirectory, "README.md"),
    [
      "# 图标来源",
      "",
      "| 文件 | 说明 |",
      "| --- | --- |",
      "| `icon.svg` | 应用图标源文件：1024×1024，96 px 内缩、190 px 圆角磁贴 + 居中字形 |",
      "| `tray-template.svg` | macOS 菜单栏模板图源文件（单色，仅 alpha 参与着色） |",
      "| `icon.png` / `icon.icns` / `icon.ico` / `n*` / `Square*` / `StoreLogo.png` | 由 `npm run icons` 生成，请勿手工编辑 |",
      "| `tray-template.png` | 44×44 菜单栏模板图，同样由 `npm run icons` 生成 |",
      "",
      "修改图标时只改两个 SVG，然后执行：",
      "",
      "```bash",
      "npm run icons",
      "```",
      "",
    ].join("\n"),
    "utf8",
  );
  console.log("图标已更新：src-tauri/icons");
} finally {
  rmSync(workspace, { recursive: true, force: true });
}

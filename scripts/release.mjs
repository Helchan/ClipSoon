#!/usr/bin/env node
/**
 * 打包脚本：与同仓其它 Tauri 项目保持一致的产物布局。
 *
 *   artifacts/dev/ClipSoon.app                              开发构建（--dev 为 debug 版）
 *   artifacts/release/ClipSoon-v<版本>-macos-<架构>.dmg      发布安装包
 *
 * 用法：
 *   node scripts/release.mjs          发布构建（.app + .dmg）
 *   node scripts/release.mjs --app    只构建并归档 .app
 *   node scripts/release.mjs --dev    debug 构建 .app（需要 npm run dev:ui 提供前端）
 */

import { execFileSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  renameSync,
  rmSync,
  copyFileSync,
  cpSync,
  statSync,
} from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

process.chdir(fileURLToPath(new URL("../", import.meta.url)));

const args = process.argv.slice(2);
const unknown = args.filter((arg) => !["--dev", "--app"].includes(arg));
if (unknown.length > 0) {
  throw new Error(`未知的打包参数：${unknown.join(" ")}`);
}

const debug = args.includes("--dev");
const appOnly = debug || args.includes("--app");
const isMac = process.platform === "darwin";
const appName = isMac ? "ClipSoon.app" : "ClipSoon.exe";
const appDestination = path.join("artifacts", "dev", appName);

function run(program, programArgs) {
  execFileSync(program, programArgs, { stdio: "inherit" });
}

/** 先备份旧产物再原子替换，失败时回滚。 */
function install(staged, destination) {
  mkdirSync(path.dirname(destination), { recursive: true });
  const previous = `${destination}.previous`;
  rmSync(previous, { recursive: true, force: true });
  if (existsSync(destination)) {
    renameSync(destination, previous);
  }
  try {
    renameSync(staged, destination);
    rmSync(previous, { recursive: true, force: true });
  } catch (error) {
    if (existsSync(previous)) {
      renameSync(previous, destination);
    }
    throw error;
  }
}

function projectVersion() {
  const packageJson = JSON.parse(readFileSync("package.json", "utf8"));
  const tauriConfig = JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8"));
  if (packageJson.version !== tauriConfig.version) {
    throw new Error(
      `版本不一致：package.json ${packageJson.version} / tauri.conf.json ${tauriConfig.version}`,
    );
  }
  return packageJson.version;
}

/** 最新的安装包：macOS 取 bundle/dmg/*.dmg，Windows 取 bundle/nsis/*.exe。 */
function newestInstaller() {
  const directory = path.join(
    "src-tauri",
    "target",
    "release",
    "bundle",
    isMac ? "dmg" : "nsis",
  );
  if (!existsSync(directory)) {
    throw new Error(`未找到安装包目录：${directory}`);
  }
  const extension = isMac ? ".dmg" : ".exe";
  const candidates = readdirSync(directory)
    .filter((name) => name.endsWith(extension))
    .map((name) => path.join(directory, name))
    .filter((file) => statSync(file).isFile());
  if (candidates.length === 0) {
    throw new Error(`未找到安装包：${directory}`);
  }
  return candidates.sort(
    (left, right) => statSync(right).mtimeMs - statSync(left).mtimeMs,
  )[0];
}

/**
 * Windows 没有 .app 那样的应用包目录，归档的是主可执行文件；
 * 不同 Tauri 版本可能把它放在 target/release 根目录或 bundle/release 下。
 */
function windowsExecutable() {
  const candidates = [
    path.join("src-tauri", "target", "release", "ClipSoon.exe"),
    path.join("src-tauri", "target", "release", "bundle", "release", "ClipSoon.exe"),
  ];
  for (const candidate of candidates) {
    if (existsSync(candidate) && statSync(candidate).isFile()) {
      return candidate;
    }
  }
  throw new Error(`未找到 Windows 可执行文件，已尝试：${candidates.join("、")}`);
}

/** 复制应用包：macOS 用 ditto 保留扩展属性与签名，其它平台用递归复制。 */
function copyApp(bundle, destination) {
  if (isMac) {
    run("/usr/bin/ditto", [bundle, destination]);
  } else {
    cpSync(bundle, destination, { recursive: true });
  }
}

const version = projectVersion();
const profile = debug ? "debug" : "release";
const workspace = path.join("artifacts", ".package-" + process.pid);
mkdirSync("artifacts", { recursive: true });
mkdirSync(workspace, { recursive: true });

try {
  const bundles = appOnly ? "app" : isMac ? "app,dmg" : "nsis";
  // `tauri build` 自己会执行 beforeBuildCommand（tsc + vite build）。
  run(process.execPath, [
    path.join("node_modules", ".bin", "tauri"),
    "build",
    "--bundles",
    bundles,
    ...(debug ? ["--debug"] : []),
  ]);

  const bundle = path.join(
    "src-tauri",
    "target",
    profile,
    "bundle",
    "macos",
    appName,
  );
  const stagedApp = path.join(workspace, appName);
  if (isMac) {
    if (!existsSync(bundle)) {
      throw new Error(`未找到应用包：${bundle}`);
    }
    run("/usr/bin/ditto", [bundle, stagedApp]);
    run("/usr/bin/codesign", ["--verify", "--deep", "--strict", stagedApp]);
  } else {
    copyFileSync(windowsExecutable(), stagedApp);
  }

  if (!appOnly) {
    const installer = newestInstaller();
    const stagedInstaller = path.join(workspace, path.basename(installer));
    copyFileSync(installer, stagedInstaller);
    const platform = isMac ? "macos" : "windows";
    const extension = isMac ? "dmg" : "exe";
    const destination = path.join(
      "artifacts",
      "release",
      `ClipSoon-v${version}-${platform}-${process.arch}.${extension}`,
    );
    install(stagedInstaller, destination);
    console.log(`${isMac ? "DMG" : "Installer"} ${destination}`);
  }

  install(stagedApp, appDestination);
  console.log(`App ${appDestination}`);
} finally {
  rmSync(workspace, { recursive: true, force: true });
}

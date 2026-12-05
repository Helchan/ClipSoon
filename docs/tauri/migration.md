# ClipSoon Tauri 2 迁移记录

本文件记录 2.0.0 从 **Python + PySide6** 迁移到 **Tauri 2（Rust 后端 + React/TypeScript 前端）** 的过程、证据与遗留事项。
迁移前的行为规格保存在同目录下的三份文件（[`backend-spec.md`](backend-spec.md)、[`ui-spec.md`](ui-spec.md)、
[`acceptance-spec.md`](acceptance-spec.md)），它们是功能清单的权威来源。

| 项目 | 值 |
| --- | --- |
| 迁移前版本 | `1.1.12`（Python 3.12 + PySide6 6.11.1，PyInstaller 打包） |
| 迁移后版本 | `2.0.0` |
| 备份快照时间 | `2026-11-29 21:18:40` |
| 主机环境 | macOS 15.7.7、Apple M1（arm64）、Node 22.13.0、npm 10.9.2、Rust 1.95.0 |
| 运行时 | Tauri 2.13.0、`@tauri-apps/api` 2.13.0、React 18.3.1、Vite 5.4.21、TypeScript 5.9.3、rusqlite 0.40（bundled）、windows-sys 0.61 |

## 1. 备份与回滚

迁移开始前做了三份互为冗余的快照：

| 位置 | 形式 | 说明 |
| --- | --- | --- |
| `backups/ClipSoon-python-pre-tauri-20261129-211840.tar.gz` | 项目内压缩包（约 15 MB） | 包含完整的 1.x 工作树（含 `.git`、`.idea`、`resources/`） |
| `../ClipSoon.backup-20261129-211840.tar.gz` | 项目外副本（同级目录） | 防止项目目录本身被误删或误清理 |
| git tag `pre-tauri-20261129-211840` | 仓库内标签 | 指向迁移前最后一次 Python 提交，可直接 `git worktree` 检出 |

回滚方式（任选其一）：

```bash
# 1) 从项目内快照恢复整棵树
tar -xzf backups/ClipSoon-python-pre-tauri-20261129-211840.tar.gz -C /tmp/restore

# 2) 从项目外副本恢复
tar -xzf ../ClipSoon.backup-20261129-211840.tar.gz -C /tmp/restore

# 3) 从 git 标签恢复（不含被忽略的构建产物与 .venv）
git worktree add /tmp/clipsoon-1x pre-tauri-20261129-211840
```

`backups/` 已被 `.gitignore` 忽略，不会进入版本库；回滚前请确认快照文件仍然存在。

## 2. 旧实现已从工作树移除

迁移采用“同一个工作树内替换”的方式，Python 实现与它的测试、脚本、依赖清单一起删除（`git status` 中均记录为 `D`）：

| 路径 | 内容 | 处理 |
| --- | --- | --- |
| `clipsoon/`（13 个模块） | `app.py`、`core.py`、`search.py`、`system.py`、`ui.py`、`launcher.py`、`windows_hotkey_host.py`、`windows_clipboard_host.py`、`windows_focus_host.py`、`windows_paste_host.py`、`windows_workers.py`、`__init__.py`、`__main__.py` | 删除，逻辑迁移到 `src-tauri/src/**` 与 `src/**` |
| `tests/`（11 个文件） | `test_app.py`、`test_core.py`、`test_launcher.py`、`test_release.py`、`test_system.py`、`test_ui.py`，以及 5 个 Windows 原生宿主/监督测试（`test_windows_clipboard_host.py`、`test_windows_focus_host.py`、`test_windows_hotkey_host.py`、`test_windows_paste_host.py`、`test_windows_workers.py`） | 删除，改为 Rust 单元/集成测试与前端类型检查 |
| `scripts/`（5 个文件） | `run_macos.command`、`run_windows.bat`、`build_macos.command`、`build_windows.bat`、`smoke_windows_helpers.py` | 删除，入口脚本上移到仓库根目录 |
| `pyproject.toml` | Python 项目、依赖与 pytest/ruff 配置 | 删除，改为 `package.json` + `src-tauri/Cargo.toml` |
| `ClipSoon.spec` | PyInstaller 打包描述 | 删除，改为 `tauri.conf.json` 的 bundle 配置 |
| `.github/workflows/compatibility.yml` | CPython 3.11–3.14 × macOS/Windows 兼容矩阵 | 删除，替换为 `.github/workflows/release.yml` 的 Tauri 构建 |

未跟踪的遗留物：根目录的 `.venv/`（1.x 的 Python 虚拟环境）与 `.idea/`（旧 PyCharm 配置）仍在磁盘上，已被 `.gitignore` 忽略，
不再被任何脚本引用，可以手动删除。`dist/` 现在由 `vite build` 重新生成，属于正常的前端构建产物。`resources/` 空目录随快照保留在备份里，工作树中已不存在。

新的入口脚本全部在仓库根目录：`run.command`、`build_macos.command`（macOS）与 `run.bat`、`build_windows.bat`（Windows）。

## 3. 数据兼容策略

迁移不改变用户数据的位置和格式，2.0 直接读写 1.x 的数据目录：

| 维度 | 1.x | 2.0 | 兼容性 |
| --- | --- | --- | --- |
| 数据目录 | macOS `~/Library/Application Support/ClipSoon`；Windows `%LOCALAPPDATA%\ClipSoon` | 相同，另支持 `CLIPSOON_DATA_DIR` 覆盖 | 直接复用 |
| 数据库 | `history.sqlite3`，`clips` 表 | 同名同表；打开时补 `favorite` / `revision` 列 | 直接复用，旧库可写 |
| 去重键 | `content_hash`：`text:` / `files:` / `image:` + SHA-256 | 算法完全一致 | 旧行可再次命中去重 |
| 图片 | `images/<sha256>.png`，库内只存文件名 | 相同 | 旧图片可直接显示 |
| 设置 | `settings.json`（同名字段） | `serde(default)` 读取，未知字段忽略，缺失字段取默认值 | 向后兼容 |
| 已移除的键 | `neon_border_enabled` | 被忽略；下次保存不再写出 | 不影响启动 |
| 旧版残留 | `config.json`、`ClipSoon.lock` | 不再读取 | 可保留或删除 |

补充说明：

- 旧库中多出的列（例如 1.x 的 `pinned`）不会破坏读取：行映射按列名取值，`SELECT *` 的额外列被忽略。
- 读取时会对所有字段做 `validated()` 归一（clamp 数值、非法主题回退 `frosted`、非法热键回退平台默认值），
  因此 2.0 保存一次后 `settings.json` 会变成新格式，但旧值（容量、保留期、主题、热键等）保留。
- `image_batch_interval_ms`、`plain_text_compat_enabled`、`plain_text_target_apps` 等 2.0 新增字段在旧文件中缺失时取默认值。

### 3.1 测试证据

| 证据 | 位置 | 内容 |
| --- | --- | --- |
| 夹具库 | `src-tauri/tests/fixtures/legacy-history/` | 4 行历史（表格文本 ×1、普通收藏文本 ×1、图片 ×1、文件 ×1），带真实 PNG 与 1.x `settings.json` |
| 集成测试 | `src-tauri/tests/legacy_data.rs`（5 项，全部通过） | 旧库可打开并读出标题/尺寸/路径/Tab 文本；旧设置被正确解析；旧文本再次复制仍命中原 id；旧行可被搜索；向旧库写入新纪录不破坏旧行 |

### 3.2 真实历史数据抽查

除夹具外，还用本机 1.1.12 的真实数据目录（**103 条**：17 条文本、82 张图片、4 条文件记录）做了迁移验证：

- 逐条按 2.0 的规则重算 `content_hash`（文本 UTF-8、图片 PNG 字节、文件路径数组），**103/103 全部与库中值一致**；
- 82 张图片引用的 `images/<sha256>.png` 全部存在，无缺失；
- 用 `CLIPSOON_DATA_DIR` 指向该目录的副本启动 2.0，面板正常渲染并显示“103 条”，缩略图缓存生成了 83 个 PNG，
  日志记录 `ClipSoon 2.0.0 starting, data dir ...`，无数据库错误。

需要说明的是，仓库内的 `legacy_data.rs` 夹具是 4 行代表性数据，不是这 103 行实测库；103 行验证属于迁移期间针对真实数据的
一次性抽查，不在 CI 中重复执行。

## 4. 搜索评分对齐

搜索是旧实现中唯一带“可解释公式”的模块，迁移要求逐用例一致：

- 常量保持：`EXACT_SCORE = 1_000_000`、`LENGTH_WEIGHT = 5_000`、`CONTINUITY_WEIGHT = 3_500`、`COMPACTNESS_WEIGHT = 1_500`。
- 归一化保持：NFKC + case folding；匹配契约保持“查询字符按顺序出现在同一字段”。
- 决胜保持：得分 → `updated_at` → `created_at` → `id`，全部降序。

对齐测试：

| 测试 | 数据 | 断言 |
| --- | --- | --- |
| `tests/search_parity.rs::scores_match_python_implementation` | `tests/fixtures/search_cases.json` 的 **417** 个评分用例 | 每个 `score_text(query, content)` 与 Python 结果相对误差 ≤ `1e-9`，不匹配用例也必须同为 `None` |
| `tests/search_parity.rs::ranking_matches_python_implementation` | 同文件的 **45** 个排序用例（覆盖 all / favorites / text / image / files） | id 顺序完全一致，且逐项得分一致 |
| `tests/search_parity.rs::rank_items_helper_matches_engine` | 同一组条目 | `rank_items` 与 `SearchEngine::rank` 结果一致 |

夹具由旧实现生成，覆盖大小写、全角、`ß`、中文、子序列、连续子串、边界空串等情形；417 + 45 个用例全部通过。

## 5. 验证证据

在 macOS 15.7.7 / Apple M1 主机上，从当前源码执行：

| 命令 | 结果 |
| --- | --- |
| `cargo test --manifest-path src-tauri/Cargo.toml` | **78 项通过**（`src/**` 单元 70 + `legacy_data` 5 + `search_parity` 3），0 失败 |
| `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` | 通过，零警告 |
| `cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check` | 通过 |
| `npm run typecheck`（`tsc --noEmit`） | 通过 |
| `npx vite build`（`npm run build:ui` 的构建段） | 通过，60 个模块，`dist/assets/index-*.js` 约 209 kB |
| `npm run build`（`scripts/release.mjs` → `tauri build`） | 产出并归档到 `artifacts/dev/ClipSoon.app` 与 `artifacts/release/ClipSoon-v2.0.0-macos-arm64.dmg`（底层是 `src-tauri/target/release/bundle/...`）；Info.plist 版本 2.0.0、`LSMinimumSystemVersion` 13.0、ad-hoc 签名，`.app` 通过 `codesign --verify --deep --strict`，`.dmg` 通过 `hdiutil verify` |

Windows 侧：

| 项目 | 结果 |
| --- | --- |
| 平台层类型检查 | 以 `x86_64-pc-windows-msvc` 为目标，对真实的 `platform/windows/**` + `model.rs` + `settings.rs` 做 `cargo check`（隔离 harness，使用真实的 windows-sys 0.61），零错误零警告 |
| 纯逻辑测试 | `platform/windows/pure.rs` 的 **19** 项在宿主上的隔离 harness 中通过（热键解析、DROPFILES、CSV/HTML 表格、DIB/BMP 转换、UTF-16 与隐私标记） |
| 整包交叉编译 | **未完成**：`rusqlite` 的 bundled SQLite 需要面向 Windows 的 C 工具链，本机在 `libsqlite3-sys` 的 `cc` 阶段因找不到 Windows SDK 头文件（`stdlib.h`）失败；完整应用的 `--target x86_64-pc-windows-msvc` 检查只能在 Windows/CI 上执行 |
| 真机行为 | **未验收**：剪贴板格式、`SendInput` 消费、纯文本兼容、开机自启、安装包都需要在 Windows 10/11 上复验 |

主面板、深色主题、设置、深色设置、图片查看器与“设置打开时主面板模糊”的截图见 [`docs/images/`](../images/)，
其中主面板显示“103 条”，即真实旧数据。

## 6. 已知行为差异

以下差异是有意为之或已确认的现状，不应被描述为“与 1.x 完全等价”：

| # | 差异 | 原因 / 影响 |
| --- | --- | --- |
| 1 | 启动时不再回放当前剪贴板 | 2.0 只从登录后的下一次复制开始记录；旧版会在启动时先记录一次剪贴板内容。这是有意的行为收敛。 |
| 2 | Windows 纯文本兼容没有目标列表编辑 UI | 设置只提供总开关与说明；`plain_text_target_apps` 数据结构与生效逻辑完整保留，可通过 `settings.json` 维护。旧版可从运行中的应用选择 `.exe`。 |
| 3 | helper 子进程与 manifest 协议取消 | 热键 / 剪贴板 / 焦点 / 粘贴宿主全部并入单进程；旧版的子进程心跳、启动握手、重建阈值、IPC 文件回收相关日志与超时不再存在。 |
| 4 | 图片不再走 `asset://` 协议 | 列表缩略图与预览由后端缩放后经 data URL 返回，原图经二进制 IPC 传给 webview 并转成 Blob URL；因此不需要文件系统 scope 配置。 |
| 5 | 未做代码签名与公证 | 仅 ad-hoc 签名（`signingIdentity: "-"`），`spctl` 会拒绝；分发给他人需自行签名。 |


### 6.1 相对 1.x 的权限改进

1.x 的 macOS 呼出完全依赖 `pynput`/`CGEventTap`，必须授予辅助功能权限。2.0 起 `combo:` 绑定改由 Carbon
`RegisterEventHotKey` 交给系统注册，**不需要任何 TCC 授权**；只有双击修饰键（需要原始按键流）和合成 `Cmd+V`
（自动粘贴）仍依赖辅助功能权限，未授权时自动粘贴会退化为“已复制到剪贴板”。

## 7. 后续待办

1. **Windows 真机验收**：文本 / 文件 / 图片三种格式的写入与读取、`SendInput` 是否被目标应用消费、纯文本兼容的前台切换、
   HKCU Run 开机自启、NSIS 安装与卸载。
2. **Windows 整包类型检查与构建**：在 Windows 或 CI 上执行完整 `cargo check --all-targets --target x86_64-pc-windows-msvc`
   与 `npm run build`（`src-tauri/tauri.windows.conf.json` 已把 Windows 打包目标设为 `nsis`）。
3. **纯文本兼容的目标列表编辑 UI**：补回“从运行中的应用添加 / 移除 `.exe`”，复用 `normalize_windows_app_paths` 与现有持久化字段。
4. **签名与公证**：接入 Developer ID 与 notarytool；Windows 侧接入代码签名证书。
5. **清理遗留物**：删除根目录不再使用的 `.venv/` 与旧的 `.idea/` 配置（均已被忽略）。

## 8. 迁移后的目录结构

```text
ClipSoon/
├── README.md
├── package.json                 # 前端依赖与 npm 脚本
├── vite.config.ts / tsconfig.json / index.html
├── run.command / build_macos.command      # macOS 入口与构建
├── run.bat / build_windows.bat            # Windows 入口与构建
├── src/                         # React 前端（panel / settings / viewer）
├── src-tauri/
│   ├── Cargo.toml / Cargo.lock / tauri.conf.json
│   ├── capabilities/main.json   # 三个窗口的权限
│   ├── icons/
│   ├── src/                     # Rust 后端（commands/state/repo/search/sender/platform…）
│   └── tests/                   # legacy_data、search_parity 与夹具
├── docs/                        # 产品规格、架构、验收、竞品调研、迁移记录、tauri 规格
└── backups/                     # 迁移前快照（被 .gitignore 忽略）
```

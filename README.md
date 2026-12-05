# ClipSoon

ClipSoon 是一款面向 macOS 与 Windows 的本地剪贴板历史工具。它像 Spotlight / Raycast 一样按需出现：
复制内容后，通过全局快捷键呼出面板，搜索、预览并把过去复制过的文本、图片或文件送回当前应用。

当前版本：`2.0.0`。这一版已从 Python + PySide6 完整改写为 **Tauri 2（Rust 后端 + React/TypeScript 前端）**，
不再依赖 Python、Qt 或 PyInstaller。

> 本地优先：历史数据只保存在本机 SQLite 数据库、图片目录和设置文件中。核心功能不发起网络请求，
> 不上传剪贴板内容，也不需要账号、云同步或遥测。

## 界面预览

### 主面板（磨砂主题，默认）

![ClipSoon 主面板](docs/images/clipsoon-2-main.png)

### 深色主题

![ClipSoon 深色主题](docs/images/clipsoon-2-dark.png)

### 设置（主题下拉展开）

![ClipSoon 设置](docs/images/clipsoon-2-settings.png)

### 深色设置

![ClipSoon 深色设置](docs/images/clipsoon-2-settings-dark.png)

### 图片查看器

![ClipSoon 图片查看器](docs/images/clipsoon-2-viewer.png)

### 打开设置时主面板被模糊

![设置打开时主面板模糊](docs/images/clipsoon-2-settings-veil.png)

## 功能特性

- 记录文本、图片和本地文件三类历史；相同内容再次复制时自动去重，不新增记录，而是刷新来源与时间并回到最近位置。
- 从 Excel / WPS / Numbers 等表格应用复制单个或多个单元格时，按可搜索、可再次粘贴的文本历史保存：列以 Tab 分隔、行以换行分隔，不保存单元格样式或公式对象。
- 支持 Unicode 不区分大小写搜索（NFKC 归一化 + 大小写折叠）、确定性匹配排序，以及“收藏 / 全部 / 文本 / 截图 / 文件”筛选，默认展示“全部”。
- 排版走 Spotlight / Raycast 式的紧凑原生尺度：正文 13 px、搜索 15 px、次要信息 11 px，列表行高 38 px、缩略图容器 26 px（macOS 与 Windows 同字号，Windows 只在窗口尺寸和外边距上更紧），避免高 DPI 下显得粗大。
- 紧凑单行列表，图片显示真实缩略图，右侧显示内容预览与类型、大小、尺寸、来源、时间等信息；单选单个文本文件时只读预览前 220 个字符，未完整展示时以 `...` 结尾。
- 图片缩略图与右侧预览由后端按目标尺寸缩放并落盘缓存（`<数据目录>/thumbnails/`），超大截图不会以原始尺寸进入 webview，也不阻塞列表选中；原图只在打开图片查看器时按需传输。
- 点击右侧图片预览会打开应用内无边框纯图片查看器：窗口按图片尺寸生成并受屏幕可用区域约束；`Control`/`Ctrl` + 滚轮缩放（0.05×–8×），按住图片拖动平移，双击复位适应窗口，单击、`Esc` 或查看器失焦关闭。
- 支持 Finder / 资源管理器式多选：`Shift` 选择连续范围，`Command` / `Ctrl` 点击切换单项，`Command`/`Ctrl` + `↑`/`↓` 把当前项加入选择，`Command`/`Ctrl` + `Shift` + `↑`/`↓` 把范围并入选择；`Command` / `Ctrl` + `A` 全选当前 Tab 的可见项。
- `Enter` 按当前可见列表从上到下发送完整选择：多项文本合并为一个临时文本负载（Windows 使用 CRLF，其他平台使用 LF，不裁剪、不追加末尾换行）并只写入、验证、粘贴一次；多条文件记录先逐条核验，再按记录顺序稳定扁平化、规范化去重，最多 1,000 个文件或目录，只生成一个文件列表负载并粘贴一次；多张图片保持独立位图语义，按顺序逐张写入、验证、粘贴，最多 20 张，每张之间按“图片批量间隔”（默认 100 ms，可设 20–1000 ms）留出消费时间，整批共用 60 秒预算，失败即停并报告已触发的 `k/N`。任意混合类型多选在写入剪贴板、隐藏面板和更新使用次数之前直接被拒绝；任何批量路径都不模拟 `Enter`。
- 关闭“选择后自动粘贴”或没有捕获到原目标窗口时，文本、文件与单张图片仍只复制一次负载；只有多张图片的批量发送要求开启自动粘贴且保留原目标，否则在写入剪贴板、隐藏面板和更新使用次数之前拒绝。
- 右键菜单提供带单色语义图标与右侧快捷键提示的“全选”“收藏”“取消收藏”“删除”“清空”“清空NF”“设置”；收藏状态不改变“全部”列表的最近排序，“收藏”Tab 单独展示收藏项；删除后自动接续选中下一项或上一项；“清空NF”清空全部非收藏历史并保留收藏；“清空”只作用于当前 Tab。清空确认使用与主题一致的应用内对话框，不弹系统窗口。
- 单条使用（双击该行，或只选中一条按 `Enter`）后，若它不在“全部”前 10 项，会把 `updated_at` 刷新为最新从而置顶，避免下次还要去“收藏”里滚动查找；已在前 10 项时顺序不变。该顺序为五个 Tab 共用，所以“收藏/全部/文本/截图/文件”会同步变化；这是新近度刷新，后续新采集会再次把它压下，多选批量发送不改变顺序。
- 主搜索框始终保持输入焦点：点击列表、分类、滚动条或空白区域都会把焦点交还搜索框；文本预览区保留鼠标选择能力，在预览中选中内容后仍可用 `Command+C`（macOS）/ `Ctrl+C`（Windows）复制，预览右键菜单固定为中文“复制”“全选”。
- macOS 默认双击 `Ctrl` 呼出（双击间隔默认 420 ms，可设 180–900 ms），也可改为双击 `Shift`/`Option`/`Command` 或录制普通组合键；Windows 默认 `Ctrl+Shift+Space`，由系统 `RegisterHotKey` 注册，只支持组合键。
- 剪贴板采集、全局热键、目标窗口恢复与粘贴注入全部在单个进程内完成：macOS 使用 `NSPasteboard` 轮询与 `CGEventTap`，Windows 使用 message-only 窗口 + `AddClipboardFormatListener` 与 `RegisterHotKey`，不再有独立 helper 子进程或 manifest 文件协议。
- Windows 设置提供“目标应用纯文本兼容”总开关：开启后，切入已记录的 `.exe` 时会把当前文本型剪贴板重写为纯 `CF_UNICODETEXT`，适配只接受纯文本的远程桌面、终端或业务客户端；不发送粘贴键、不改历史排序，图片、文件和带隐私标记的内容不会被转换，转换期间出现的新复制不会被覆盖。目标列表数据完整保留并生效，但当前设置界面只提供开关（见“已知差异”）。
- 支持在设置中开启“登录时自动启动”：macOS 写入用户级 LaunchAgent（`com.clipsoon.app`），Windows 写入 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`，均不需要管理员权限；应用每次启动会刷新已开启启动项中的可执行路径。
- 主面板可从非交互的空白区域拖动，松开后按逻辑坐标保存位置，后续呼出与重启都保持；显示器布局变化或原屏幕被移除时自动约束回可见区域。
- 设置项包括历史容量（默认 500，50–10000）、保留天数（默认 90，0 = 永久）、粘贴延迟（默认 180 ms，60–2000）、图片批量间隔、选择后自动粘贴、失焦自动隐藏、主题、记住上次状态、开机自启等；所有修改立即持久化并生效，没有“保存 / 取消”步骤。设置窗口底部提供“关闭”和“重置”，也可用 `Esc` 或点击窗口外关闭。
- “磨砂”为默认主题，与“浅色”“深色”一起覆盖主面板、设置窗口、列表右键菜单和设置下拉列表；文字、悬停、选中与禁用状态在三种主题下都保持清晰对比。
- 三种主题都使用静态细线边框表达圆角外缘，不绘制流动霓虹、发光光带或主面板投影，也不再提供对应开关。磨砂是固定浅色、不透明的应用内材质壳：环境色、单根低对比度细线、顶部高光与随指针移动的柔光共同构成效果，不读取或截取桌面内容，不跟随系统明暗，也不启用平台原生背景模糊。
- 设置窗口打开期间，主面板被 10 px 模糊并压暗到文字不可辨认，只保留控件大轮廓与色块，同时停止响应点击、滚轮、右键和搜索输入；设置窗口关闭后搜索框恢复焦点。
- “记住上次状态”默认关闭；启用后可在 1–300 秒内（默认 3 秒）于下次呼出时恢复类型 Tab、搜索内容、多选集合与当前焦点项，超时则回到“全部”的完整列表顶部。
- 点击搜索框左侧的放大镜即可打开设置；系统托盘菜单（显示窗口 / 暂停记录 / 设置… / 退出）也保留设置入口，左键点击托盘图标切换面板。
- 底部状态栏空闲时不显示占位文字，仅在记录、删除、暂停、错误或需要授权时显示信息，约 4 秒后自动清除。
- 单实例运行：重复启动不会产生第二个常驻进程，而是把已有实例的面板呼出到前台。

## 快捷操作

| 操作 | macOS | Windows | 效果 |
| --- | --- | --- | --- |
| 呼出面板 | 双击 `Ctrl`（默认） | `Ctrl` + `Shift` + `Space`（默认） | 显示 / 再次按下隐藏面板 |
| 移动选择 | `↑` / `↓` | `↑` / `↓` | 移动当前项（替换选择） |
| 连续多选 | `Shift` + `↑` / `↓` | `Shift` + `↑` / `↓` | 从锚点扩展为连续范围 |
| 连续多选（鼠标） | `Shift` + 点击 | `Shift` + 点击 | 从锚点选择到点击项 |
| 追加当前项 | `Command` + `↑` / `↓` | `Ctrl` + `↑` / `↓` | 把移动到的项加入选择 |
| 范围追加 | `Command` + `Shift` + `↑` / `↓` | `Ctrl` + `Shift` + `↑` / `↓` | 把范围并入现有选择 |
| 切换单项 | `Command` + 点击 | `Ctrl` + 点击 | 切换该行选中状态 |
| 全选可见项 | `Command` + `A` | `Ctrl` + `A` | 选中当前 Tab 下全部可见项 |
| 收藏 | `Command` + `D` | `Ctrl` + `D` | 收藏选中项 |
| 取消收藏 | `Command` + `Shift` + `D` | `Ctrl` + `Shift` + `D` | 取消收藏选中项 |
| 删除 | `Command` + `Delete` | `Delete` | 删除选中项 |
| 清空当前 Tab | `Command` + `Shift` + `Delete` | `Ctrl` + `Shift` + `Delete` | 确认后清空当前分类历史 |
| 清空非收藏 | `Command` + `Option` + `N` | `Ctrl` + `Alt` + `N` | 确认后清空非收藏历史，保留收藏 |
| 打开设置 | `Command` + `,` | `Ctrl` + `,` | 打开设置窗口 |
| 切换类型筛选 | `Tab` / `Shift` + `Tab` | `Tab` / `Shift` + `Tab` | 按“收藏、全部、文本、截图、文件”循环 |
| 发送 | `Enter` | `Enter` | 按可见顺序发送全部选中项 |
| 发送单项 | 双击列表项 | 双击列表项 | 只发送点击项 |
| 隐藏面板 | `Esc` | `Esc` | 隐藏面板，后台继续运行 |
| 打开设置 | 点击搜索框左侧放大镜 | 点击搜索框左侧放大镜 | 与 `Command`/`Ctrl` + `,` 等价 |
| 移动窗口 | 拖动非交互空白区域 | 拖动非交互空白区域 | 移动并记忆面板位置 |
| 复制预览文本 | `Command` + `C` | `Ctrl` + `C` | 复制预览中选中的文本 |
| 图片缩放 | `Control` + 滚轮 | `Ctrl` + 滚轮 | 在查看器中缩放图片 |
| 关闭查看器 | 单击图片 / `Esc` | 单击图片 / `Esc` | 关闭图片查看器 |

## 系统要求

- macOS 13 或更高版本；官方发布产物为 Apple Silicon（arm64）构建。
- Windows 10 / 11（x64）；需要 WebView2 运行时，安装器在缺失时会引导下载。
- 最终用户不需要安装 Python、Node.js 或 Rust，也不需要管理员权限（向以管理员身份运行的目标应用粘贴时除外）。

从源码开发或构建还需要：

- Node.js ≥ 22（`engines.node` 为 `>=22.0.0`）。
- npm ≥ 10.9（`engines.npm` 为 `>=10.9.0`，`packageManager` 记录为 `npm@10.9.2`）。
- Rust stable ≥ 1.84（`src-tauri/Cargo.toml` 的 `rust-version`），以及平台工具链：macOS 需 Xcode Command Line Tools，Windows 需 MSVC Build Tools。

磨砂主题不依赖 macOS Tahoe、`NSVisualEffectView` 或 Windows DWM Desktop Acrylic：macOS 与 Windows 都使用同一套应用内浅色材质渲染。

### macOS 权限

macOS 的权限需求分三部分：

| 能力 | 需要“辅助功能”权限 | 说明 |
| --- | --- | --- |
| 组合键呼出（如 `Ctrl+Shift+Space`、`⇧⌘Space`） | **不需要** | 由 Carbon `RegisterEventHotKey` 交给系统注册，装好就能用 |
| 双击修饰键呼出（默认双击 `Ctrl`） | 需要 | 依赖 `CGEventTap` 监听原始按键；改用组合键可以完全避开授权 |
| 选择后自动粘贴到原应用 | 需要 | 需要合成 `Command+V`；未授权时退化为“已复制到剪贴板” |

需要授权时，在 ClipSoon 设置里点「去授权」，系统设置会切到前台并打开「隐私与安全性 → 辅助功能」。
启用 ClipSoon 后切回，权限状态会自动刷新。从 Terminal / IDE 启动源码时，macOS 可能要求授权启动程序。

> 当前构建使用 ad-hoc 签名，更新后可能需要重新授权。若系统里的 ClipSoon 已启用，返回后仍显示未授权，
> 点「重新授权」可清除 ClipSoon 的旧授权记录并再次打开系统设置。

### Windows 权限

Windows 不需要 macOS 式的辅助功能授权。如果目标应用以管理员身份运行，ClipSoon 也需要以相同权限运行才能向其发送粘贴按键。Windows 使用系统注册的组合快捷键，不使用双击修饰键监听。

## 从源码启动

```bash
git clone git@github.com:Helchan/ClipSoon.git
cd ClipSoon
npm install
```

macOS 首次运行若被系统阻止执行脚本，先授权一次：

```bash
chmod +x run.command build_macos.command
```

之后可以双击 `run.command`，或在终端运行：

```bash
./run.command
# 等价于
npm run tauri dev
```

Windows 双击 `run.bat`，或在 CMD 中运行：

```bat
run.bat
rem 等价于
npm run tauri dev
```

启动脚本会在需要时自动执行 `npm install`；macOS 的 `run.command` 还会先结束本仓库残留的旧实例，避免单实例锁让旧进程继续驻留。开发模式下 Vite 监听 `http://127.0.0.1:1430`，Tauri 窗口加载该地址；前端改动热更新，Rust 改动由 Tauri 重新编译。

从 Terminal 或 IDE 启动源码时，辅助功能权限应授予实际启动 ClipSoon 的 Terminal / IDE。

### 依赖镜像（可选）

在中国大陆访问 crates.io 较慢或频繁超时时，可把 `src-tauri/.cargo/config.toml.example` 复制为
`src-tauri/.cargo/config.toml` 启用镜像（该文件已被忽略，不会提交）。CI 与本机都能正常访问 crates.io 时不需要这一步。

## 构建

| 平台 | 命令 | 产物 |
| --- | --- | --- |
| macOS | `./build_macos.command` 或 `npm run build` | `artifacts/dev/ClipSoon.app`、`artifacts/release/ClipSoon-v<版本>-macos-<架构>.dmg` |
| Windows | `build_windows.bat` 或 `npm run build` | `artifacts/dev/ClipSoon.exe`、`artifacts/release/ClipSoon-v<版本>-windows-<架构>.exe` |

`npm run build` 调用 `scripts/release.mjs`：先由 Tauri 执行 `tsc --noEmit` + `vite build`，再分别打包 `.app`（macOS）/ NSIS 安装包（Windows），
最后按 `artifacts/dev`（应用包）与 `artifacts/release`（安装包）归档，`.app` 会做 `codesign --verify --deep --strict` 校验。

其它构建入口：

| 命令 | 作用 |
| --- | --- |
| `npm run build:app` | 只构建并归档 `.app`，不生成 dmg |
| `npm run build:dev` | `--debug` 构建 `.app` 到 `artifacts/dev`（前端由 `npm run dev:ui` 提供，便于快速验证 Rust 改动） |
| `npm run build:raw` | 直接 `tauri build`，产物留在 `src-tauri/target/release/bundle/` |
| `npm run build:ui` | 只验证前端产物（`tsc --noEmit` + `vite build`，输出到 `dist/`） |

`artifacts/` 已被 `.gitignore` 忽略，属于本地产物；发布工作流仍从 `src-tauri/target/release/bundle/` 取文件。

应用图标与菜单栏图标的源文件是 `src-tauri/icons/icon.svg` 与 `icons/tray-template.svg`，改完后执行 `npm run icons`
重新生成各平台尺寸（详见 [icons/README.md](src-tauri/icons/README.md)）。

Windows 包必须在 Windows 10/11 主机上生成；发布流程（`.github/workflows/release.yml`）分别使用 `macos-15` 与 `windows-latest` runner，推送 `v*` 标签后校验 `package.json`、`tauri.conf.json`、`Cargo.toml` 三处版本一致，再构建并上传 `ClipSoon-macos-arm64.zip`、`ClipSoon-windows-x64.zip` 与 `SHA256SUMS.txt`。

## 数据位置

| 平台 | 默认目录 |
| --- | --- |
| macOS | `~/Library/Application Support/ClipSoon` |
| Windows | `%LOCALAPPDATA%\ClipSoon` |

设置环境变量 `CLIPSOON_DATA_DIR` 可覆盖数据目录（适合调试或并行运行正式版与开发版）。目录内容：

```text
ClipSoon/
├── history.sqlite3      # 历史库（WAL 模式，另有 -wal / -shm）
├── images/              # 原始 PNG，文件名即内容 SHA-256
├── thumbnails/          # 后端生成的缩放图缓存（列表缩略图与预览）
├── settings.json        # 用户设置
└── logs/clipsoon.log    # 运行日志（1 MB 轮转，保留 2 份备份）
```

### 从 1.x 升级

2.0.0 沿用 1.x 的数据目录、`clips` 表结构、`content_hash` 规则和 `settings.json` 字段，可以直接读取旧历史，
不需要导入或转换：

- 文本按 UTF-8 原文的 SHA-256、文件按规范化绝对路径列表的 SHA-256、图片按 PNG 字节的 SHA-256 去重，算法与 1.x 一致。
- 旧设置中的 `neon_border_enabled` 等已移除的键会被忽略，读取时补上 2.0 新增字段的默认值；下次保存会写成新格式。
- 旧版遗留的 `config.json`、`ClipSoon.lock` 不再使用，可以保留或删除；它们不影响 2.0 启动。
- 图片文件名保持 `images/<sha256>.png`，旧图片可直接显示；启动时会清理无主图片和残留临时文件。

升级前建议先备份整个数据目录（或整棵项目树）。

## 开发验证

```bash
npm run typecheck     # tsc --noEmit
npm run check:rust    # cargo check --all-targets
npm run lint:rust     # cargo clippy --all-targets -- -D warnings
npm run test          # cargo test（单元测试 + 数据/搜索兼容测试）
npm run verify        # typecheck + check:rust + test
npm run format:check  # cargo fmt --check
```

当前自动化基线：macOS 宿主上 `cargo test` 共 78 项通过（`src-tauri/src/**` 单元测试 70 项、`tests/legacy_data.rs` 5 项、`tests/search_parity.rs` 3 项），`cargo clippy --all-targets` 零警告，`cargo fmt --check`、`tsc --noEmit` 与 `vite build` 均通过。Windows 专属的纯逻辑测试（`platform/windows/pure.rs`，19 项）在隔离 harness 中通过；Windows 平台层以 `x86_64-pc-windows-msvc` 为目标做过类型检查。

## 架构概览

ClipSoon 是单进程 Tauri 2 应用：Rust 侧持有 `AppState`（设置、SQLite 仓储、内存搜索索引、剪贴板/热键服务句柄与目标快照），
三个无边框 webview 窗口（`panel` / `settings` / `viewer`）通过 29 个 IPC 命令与 7 个事件和它通信；平台差异被收敛在
`src-tauri/src/platform/{macos,windows}` 之后，发送链路是一条 `write → ACK → mark_used → hide → activate → verify → paste`
的显式状态机，任何失败都不会清除已写入的剪贴板内容。详见 [架构设计](docs/架构设计.md)。

## 已知差异

相对 1.x（Python + PySide6）版本，2.0.0 有以下已知行为差异：

| # | 差异 | 说明 |
| --- | --- | --- |
| 1 | 启动时不再回放当前剪贴板 | 旧版会先记录一次启动瞬间的剪贴板内容；2.0 只从登录后的下一次复制开始记录 |
| 2 | Windows 纯文本兼容缺少目标列表编辑 UI | 设置中只有总开关与说明，不能从运行中的应用添加 `.exe`；`plain_text_target_apps` 数据仍完整保留并生效，可通过设置文件维护 |
| 3 | 取消 helper 子进程与 manifest 协议 | 旧版的热键 / 剪贴板 / 焦点 / 粘贴宿主子进程已移除，改为单进程内的 message-only 窗口与线程；子进程心跳、重建阈值相关日志不再存在 |
| 4 | 图片传输不再使用 `asset://` 协议 | 列表缩略图与预览改为后端缩放后经 data URL 返回，原图经二进制 IPC 传入 webview 并转成 blob URL |
| 5 | 未做代码签名与公证 | 仅 ad-hoc 签名（`signingIdentity: "-"`），分发给他人时需自行签名，否则需在“系统设置 → 隐私与安全性”中手动放行 |

## 证书与签名

macOS 产物使用 ad-hoc 签名（`bundle.macOS.signingIdentity` 为 `"-"`），没有 Developer ID 证书，也没有执行 Apple 公证，
因此 `spctl` 会拒绝、首次打开需要右键“打开”或在系统设置中放行。正式对外分发前应使用自己的 Developer ID 重新签名并公证；
Windows 安装包同样未做代码签名。

## 文档

- [产品规格与验收](docs/产品规格与验收.md)
- [架构设计](docs/架构设计.md)
- [迁移记录（Python → Tauri）](docs/tauri/migration.md)
- [竞品调研](docs/竞品调研.md)
- [验收报告](docs/验收报告.md)
- [1.1.12 历史验收报告](docs/验收报告-1.1.12.md)
- [Tauri 迁移记录](docs/tauri/migration.md)
- 迁移前行为规格：[后端](docs/tauri/backend-spec.md)、[界面](docs/tauri/ui-spec.md)、[验收清单](docs/tauri/acceptance-spec.md)

## 隐私

ClipSoon 的核心功能不发起网络请求。文本和文件路径保存在本机 SQLite 数据库，图片以 PNG 保存在数据目录，
设置以 JSON 保存。系统或密码管理器标记为临时 / 保密的内容会被静默跳过，不进入历史。你可以随时在设置中暂停记录、
打开数据目录、清除非收藏历史，或直接删除数据目录以彻底清除。

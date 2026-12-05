# ClipSoon 后端行为规格（供 Tauri 2 重写使用）

本文只描述**现有 Python/PySide6 实现的真实行为**，不描述期望的新架构。所有常量、超时、字符串均取自源码，
可直接作为 Rust 后端 + TS 前端的验收基线。凡是"跨平台共有"的行为，两个平台都必须复刻；标"仅 macOS /
仅 Windows"的行为只在该平台实现，另一平台可省略但要保证接口形状一致。

阅读顺序建议：先看 §0 的分层与状态机总览，再按迁移顺序读 §1（采集）→ §2（热键）→ §3（发送）。

主要源码位置：

| 主题 | 文件 |
| --- | --- |
| 主进程平台边缘、发送状态机 | `clipsoon/system.py`（3879 行） |
| 装配、托盘、后台任务、设置副作用 | `clipsoon/app.py`（896 行） |
| Windows 热键宿主子进程 | `clipsoon/windows_hotkey_host.py` |
| Windows 剪贴板宿主子进程（读/写/校验） | `clipsoon/windows_clipboard_host.py` |
| Windows 一次性焦点 helper | `clipsoon/windows_focus_host.py` |
| Windows 一次性粘贴 helper / SendInput | `clipsoon/windows_paste_host.py` |
| 子进程监督、协议校验、心跳与重建 | `clipsoon/windows_workers.py` |
| 设置模型、SQLite、清理规则 | `clipsoon/core.py` |

---

## 0. 进程与分层总览

### 0.1 进程模型（现状）

* macOS：**单进程**。Qt 主线程拥有 QClipboard、pynput 监听器、SQLite 与全部发送逻辑。
* Windows：**一个主进程 + 两个隔离子进程**（热键宿主、剪贴板宿主），必要时再起**一次性 helper**
  （焦点 helper、粘贴 helper）。主进程在 Windows 上**禁止**同步写剪贴板（`ClipboardController.write_item`
  直接返回 False 并记 error 日志），所有 `OpenClipboard` 只能在剪贴板宿主的消息线程里发生。

### 0.2 主进程内对象

```
ClipSoonApplication (app.py)
 ├─ ObservableSettings(JsonSettingsStore)  settings.json
 ├─ HistoryRepository(SQLite + images/*.png)
 ├─ ClipPanel (ui.py)  临时命令面板
 ├─ ClipboardController  采集 + 写入 + ACK + verify
 ├─ GlobalHotkeyService  热键（macOS: pynput；Windows: 子进程）
 ├─ SelectionSender      write→ACK→mark_used→hide→activate→verify→paste
 ├─ PynputPasteAdapter   Cmd+V / SendInput
 ├─ PlatformBridge       前台目标、权限、reveal、窗口枚举
 ├─ WindowsForegroundMonitor  SetWinEventHook（仅纯文本兼容用）
 └─ LaunchAtLoginManager
```

### 0.3 发送链路状态机（跨平台共有）

```
idle ──send_many──> busy
  │
  ├─(files) 文件验证/CAS ──> write
  └─(text/image) write
write ──ACK(receipt)──> mark_used(_many) ──> hide_panel(仅一次)
   │
   ├─ paste_after_selection=false 或 target==None ──> finish("已复制到剪贴板", success=True)
   └─ 否则 35ms 后 activate()
activate ──ok──> 等待 paste_delay_ms ──> verify
activate ──fail──> finish("已复制，但无法恢复目标窗口", success=False)
verify ──ok──> is_active 再确认 ──> paste()
verify ──fail──> 图片批量则中止；否则重写一次（只允许一次）──> verify(rewrite_count=1)
paste ──ok──> finish("已触发粘贴"(Windows) / "已发送"(其他), success=True)
paste ──fail──> finish("已复制，但自动粘贴失败", success=False)
```

任何阶段失败都**不会撤销已写入的剪贴板内容**——这是产品的核心降级承诺：最差情况用户仍可按 Cmd+V / Ctrl+V。

### 0.4 平台能力对照

| 能力 | macOS | Windows |
| --- | --- | --- |
| 剪贴板变更通知 | `QClipboard.dataChanged` + 220 ms `NSPasteboard.changeCount` 轮询 | `AddClipboardFormatListener` + `WM_CLIPBOARDUPDATE` |
| 自身写入排除 | `application/x-clipsoon-request-id` + 抑制 sequence | `ClipSoon.InternalWrite` 私有格式（request_id + NUL） |
| 全局热键 | pynput 监听 + 双击/组合状态机 | `RegisterHotKey` + `MOD_NOREPEAT`（仅 combo） |
| 目标窗口 | `NSRunningApplication` PID | HWND + TID/PID + 焦点 HWND |
| 粘贴 | 合成 Cmd+V | `SendInput` 四事件 |
| 文件存在性 | 直接 stat（含 /Volumes 卷探测） | 直接 stat（含盘符/UNC 根探测） |
| 纯文本兼容 | 无 | WinEvent 前台挂钩 + 文本重写 |

---

## 1. 剪贴板采集链路

### 1.1 macOS

**触发方式：双通道**

1. `QClipboard.dataChanged`（仅当前台/前台进程能稳定收到）。
2. `QTimer` **220 ms** 轮询 `NSPasteboard.generalPasteboard().changeCount()`（`system.py:1128`）。
   注释明确：后台 QClipboard 变更事件不可靠，changeCount 是单整数读取，CPU 占用 < 0.02%。

轮询回调 `_poll_native_sequence`：

* sequence 为 `None`（取不到）→ 直接返回。
* 与 `_last_sequence` 相同 → 返回。
* 等于 `_suppressed_sequence` → 清空抑制标记并返回（本进程刚写入）。
* 否则 `_schedule_capture(sequence)`。

`_clipboard_changed`（dataChanged）：

* 有 sequence 且等于 `_last_sequence` 且**不是**自身写入 → 返回（去重）。
* 自身写入或命中抑制 sequence → 清抑制标记并返回。
* 否则调度采集。

**settle / 重试（跨平台共有语义）**

| 常量 | 值 | 含义 |
| --- | --- | --- |
| `_CLIPBOARD_SETTLE_MS` | 70 ms | 收到变更后延迟读取，等写入方释放 |
| `_CLIPBOARD_RETRY_DELAYS_MS` | (90, 180) | 失败后两次重试间隔（共 3 次尝试） |

调度时快照 `source_app`（`PlatformBridge.current_app_name()` → macOS 前台应用 `localizedName`，失败记 debug
并置空）。读取前再次比对 changeCount：若已变化，则重置调度（避免读到中间态）。

3 次仍失败 → 发出 `failed` 信号，文案 `剪贴板记录失败：{error}`，其中无更具体异常时使用
`系统剪贴板暂时不可用`（`RuntimeError`）。

**MIME 读取顺序（macOS，`_capture_current`）**

严格按下面优先级取**一种**类型，命中即停：

1. **本地文件**：`mime.urls()` 中 `isLocalFile()` 的 URL → `toLocalFile()` 列表 → `add_files`。
2. **图片**：`mime.hasImage()` → `clipboard.image()`；`QImage.isNull()` 时视为无内容（丢弃）。
3. **文本**：`mime.hasText()` → `mime.text()`；空串视为无内容。
4. 以上都没有 → 忽略（不报错、不落库）。

注意：判定的依据是 `QClipboard.mimeData()` 暴露的格式集合，不是 `formats()` 字符串本身；因此"同时含 URL 与
文本"（如从浏览器拖拽）在 macOS 上会**优先记为文件**。

**Excel / 多单元格表格（重要差异）**

* macOS **不做**任何 HTML/CSV 解析：直接使用 `QClipboard.mimeData().text()`。macOS 版 Excel / Numbers 自身会把
  选区写成制表符分隔的纯文本（`\t` 分隔单元格，`\n` 分隔行），ClipSoon 原样保存。
* 因此 macOS 侧的"多单元格 → Tab/换行"是**系统提供**的行为，Tauri 版只需继续读 pasteboard 的
  `public.utf8-plain-text`。不要自行把 HTML 表格再转一遍，否则会破坏单元格内的换行。
* 只有 Windows 宿主会解析 `Csv` / `HTML Format`（见 §1.2）。

**忽略的私有 / 隐私格式（macOS，`ClipboardController._SECRET_MARKERS`）**

格式名 casefold 后做子串匹配：

| marker | 语义 | 规则 |
| --- | --- | --- |
| `concealed` | 密码管理器通用标记 | 硬排除 |
| `transient` | 临时内容（不同步） | 硬排除 |
| `excludeclipboardcontentfrommonitorprocessing` | Windows 风格排除 | 硬排除 |
| `org.nspasteboard.promised` | 承诺数据（延迟渲染） | 硬排除 |
| `canincludeinclipboardhistory` | Windows 历史允许位 | **仅当 DWORD 全 0 时排除**；任一字节非 0 视为允许 |

判定顺序（`_is_secret`）：

1. 硬标记（除 `canincludeinclipboardhistory` 外的全部）任一命中 → 私有，**即使**另一格式声明允许历史。
2. 否则查看 `canincludeinclipboardhistory`：取该格式字节，`not bool(value and any(value))` → 私有。

私有内容命中后**静默跳过**（返回 True 表示"已消费"，不落库、不提示）。

**自身写入 marker 如何排除**

写入路径（`write_item`）：

1. 构造 QMimeData（text / urls / image，图片额外带 `image/png` 原始 bytes，`setImageData(image)`）。
2. `mime.setData("application/x-clipsoon-request-id", marker.encode("ascii"))`，marker 默认
   `uuid.uuid4().hex`（32 位小写 hex）。
3. 置 `_self_write = True` → `clipboard.setMimeData(...)` → 读取新的 changeCount 写入 `_last_sequence`，
   同时写入 `_suppressed_sequence` → 清 `_self_write`。

之后到达的 dataChanged 命中 `_suppressed_sequence` → 消费并清除，不再采集。若读取失败，`write_item` 返回
False，调用方收到 `无法写入系统剪贴板`。

**落库规则（`core.HistoryRepository`，跨平台共有）**

* `add_text`：空文本抛 `ValueError("empty text is not stored")`；哈希 `text:<sha256(utf8)>`；`mime_type=text/plain`。
* `add_files`：路径 `abspath(expanduser(...))`；哈希 `files:<sha256(json(normcase(normpath(paths))))>`；
  `mime_type=text/uri-list`；`byte_size` 为存在的文件大小之和（目录记 0）。
* `add_image`：PNG 字节 → `images/<sha256>.png`（先写 `.<name>.<uuid>.tmp` 再 `os.replace`）；
  `mime_type=image/png`。
* `_upsert`：`content_hash` 唯一。命中则更新 `updated_at/source_app/内容/revision+1`，**不新增行**（去重）。
* 采集成功后立即 `repository.cleanup(max_history_items, retention_days)`。

**采集开关（共有）**

`capture_enabled == False` 时 `_capture_current` 直接返回 True（消费序列，不落库），不提示。
暂停/清空时调用 `sync_cursor()`：丢弃 pending 采集、把 `_last_sequence` 与 `_suppressed_sequence` 推到当前
值，避免"清空后复活"。

### 1.2 Windows

**监听**

* 剪贴板宿主创建 **message-only 窗口**：类名 `ClipSoonClipboardHost-{pid}`，父窗口 `HWND_MESSAGE(-3)`，
  无样式（`system.py`/`windows_clipboard_host.py:2079`）。
* `OleInitialize` 成功返回 0 或 1，否则抛 `ClipboardHostError("OleInitialize failed: 0x...")`。
* `AddClipboardFormatListener(hwnd)` 失败直接抛 WinError；`WM_DESTROY` 时 `RemoveClipboardFormatListener`。

**等待与退避**

| 常量 | 值 | 说明 |
| --- | --- | --- |
| `_SETTLE_INTERVAL_MS` | 70 | `WM_CLIPBOARDUPDATE` 后延迟读取 |
| `_INITIAL_RETRY_INTERVAL_MS` | 80 | 首次退避基数 |
| `_MAX_RETRY_INTERVAL_MS` | 1000 | 退避上限 |
| `_HEARTBEAT_INTERVAL_MS` | 500 | 宿主心跳 |
| `_MAX_MATERIALIZATION_SECONDS` | 120 | 大图落盘期间允许的"后台心跳"窗口 |

`WM_CLIPBOARDUPDATE` → `ClipboardHost.clipboard_changed()`：

1. `GetClipboardSequenceNumber()` 为 0 或等于 `last_sequence` → 返回。
2. 与 `pending_sequence` 不同 → `_bind_pending`：记录 `pending_sequence`、`_retry_attempt=0`、
   `pending_source = foreground_app_name()`（前台窗口标题，截断 4095 字符）。
3. `SetTimer(hwnd, RETRY_TIMER_ID, 70)`。

`WM_TIMER(RETRY_TIMER_ID)` → kill timer → `retry_pending` → `_attempt_pending_once`：

* 重新读 sequence：0 → 若仍有 pending 则 80 ms 后重试。
* 变化 → 重新绑定并 70 ms 后再试。
* 相同 → 读快照。
* `OpenClipboard` 失败（`ClipboardBusyError`）→ 延迟 `min(1000, 80 * 2^n)`，`_retry_attempt` 上限 10，
  同时发 `{"type":"error","stage":"open","retrying":true}`。
* 其他异常 → 清 pending，发 `{"type":"error","stage":"read","retrying":false}`。
* 成功 → 写 manifest（失败发 `stage:"manifest"`）→ `last_sequence = sequence` → 发
  `{"type":"clipboard","sequence":N,"kind":...,"manifest":"...json","manifest_bytes":N}`。

**OpenClipboard / CloseClipboard 契约**

* 读取路径 `WindowsClipboardReader.read()`：`open_clipboard(owner=hwnd)` 失败 → `ClipboardBusyError`；
  `finally` 中 `close_clipboard()` 失败 → `ClipboardDataError("CloseClipboard failed")`（硬失败，不吞掉）。
* 加锁后**再次比对 sequence**，不一致 → `ClipboardBusyError("clipboard sequence changed before snapshot: X -> Y")`。
* 写入路径使用 `_open_with_retry()`：延迟序列 `(0, 0.005, 0.015, 0.03)` 秒，共 4 次。
* `CloseClipboard` 失败视为事务失败（`close_failed`），并做一次 best-effort 二次 close。

**格式判定顺序（`_read_locked`，命中即止）**

1. `capture_started(sequence)` 事件（"即将发起可能阻塞的原生调用"）。
2. **私有** → `kind="ignored", reason="private"`。
3. **`CF_HDROP`**（15）存在且有文件 → `kind="files", files=[...]`。
4. **电子表格格式**（见下）存在 → 尝试文本 → `kind="text"`。
5. **图片** → `kind="image"`（PNG → DIBV5 → DIB 顺序）。
6. **文本** → `kind="text"`。
7. 都不匹配 → `kind="unsupported", formats=[names]`。

**文本读取顺序（`_read_text`）**

1. `CF_UNICODETEXT`：UTF-16LE；奇数长度去掉尾字节；到第一个 `\0\0` 为止；解码失败 →
   `ClipboardDataError("invalid CF_UNICODETEXT payload")`。
2. `Csv` 命名格式（注册名 `Csv`，或枚举名 casefold 属于 `{"csv","comma separated values",
   "comma-separated values"}`）：`_decode_text_payload` → `_csv_to_tabular_text`。
3. `HTML Format`（注册名 `HTML Format` 或枚举名 `html format`）：`_decode_cf_html` 取
   `StartFragment`/`EndFragment` 片段（缺失时退回 `StartHTML`/`EndHTML`，再退回全文）→ `_html_to_tabular_text`。
4. `CF_TEXT` → 遗留编码解码。
5. `CF_OEMTEXT` → 同上。

**Excel 多单元格 → Tab/换行规则（Windows 专有，必须精确复刻）**

* 触发条件 `_has_spreadsheet_format`：存在 `Csv` 注册格式，**或**任一枚举格式名 casefold 含
  `biff` / `excel` / `spreadsheet` / `csv` 子串。此时**先**走文本分支（优先于图片与普通文本）。
* **CSV**：先把 `\r\n`、`\r` 统一成 `\n`，用 `csv.reader` 解析，每行单元格用 `\t` 连接，行间用 `\n` 连接。
  解析异常 → `ClipboardDataError("invalid CSV clipboard payload")`。
* **HTML 表格**：只解析 `table` 内的 `tr`/`td`/`th`。规则：
  * 单元格文本：`\xa0` → 空格，然后 `" ".join(text.split())`（折叠所有空白）。
  * 单元格内 `<br>` → 追加一个空格（**不是**换行）。
  * 行内单元格以 `\t` 连接，行间以 `\n` 连接。
  * 表外文本走 fallback：`<br>` → `\n`，最终整体同样做空白归一化。
  * 没有任何 `table` 时，返回 fallback 的归一化结果。
* 结果中的换行是 `\n`（写入前才按需转 CRLF，见 §3.5）。

**图片处理**

* PNG 格式（注册名 `PNG`）存在且以 `\x89PNG\r\n\x1a\n` 开头 → 直接使用原始 PNG 字节，
  宽高从 IHDR 读取（`len>=24` 且 `data[12:16]=="IHDR"`，宽度/高度不得为 0）。
  PNG 读取失败但存在 DIBV5/DIB 时降级到 DIB；两者都不存在则**抛出**（不静默丢弃）。
* 否则取 `CF_DIBV5`（17）优先，其次 `CF_DIB`（8）。DIB → BMP：补 `BITMAPFILEHEADER`
  （`"BM"`, file_size=14+len(dib), offset=14+pixel_offset），支持 12 字节 BITMAPCOREHEADER 与
  >=40 字节的 BITMAPINFOHEADER/BITMAPV5HEADER；`header_size==40` 且压缩为 3/6 时补 12/16 字节 mask；
  `header_size>=124` 时把 profile_offset+profile_size 计入像素偏移。
* 落盘：`clip-{session_id}-{sequence}-{uuid4hex}.png|.bmp`，写 `.{stem}.tmp` 后 `os.replace`，
  权限 `0o600`，`fsync`。
* manifest 字段：`payload_file`、`encoding`（`png`/`bmp`）、`bytes`、`width`、`height`，外加上层
  `protocol:1`、`sequence`、`kind`、`source_app`。

**尺寸/数量上限**

| 常量 | 值 | 触发点 |
| --- | --- | --- |
| `_MAX_IMAGE_BYTES` | 268435456（256 MiB） | 单格式 `GlobalSize` 超过即报错；图片落盘同样限 |
| `_MAX_MANIFEST_BYTES` | 67108864（64 MiB） | manifest 序列化后超限 → `manifest exceeds ...` |
| `_MAX_FILE_COUNT` | 10000 | `CF_HDROP` 文件数超限 → 报错 |
| `_MAX_FILE_PATH_CHARS` | 32767 | 单路径超长 → `CF_HDROP path is too long` |
| `_WINDOWS_BITMAP_PIXEL_MAX_BYTES` | 134217728（128 MiB） | 主进程构造 DIB 时 `width*height*4` 超限 → `图片尺寸超出 Windows 剪贴板限制` |
| `_WINDOWS_MANIFEST_MAX_BYTES` | 64 MiB | 主进程校验写入清单 |

**私有 marker 格式名（Windows 专有）**

`_PRIVATE_FORMAT_MARKERS`（枚举格式名 casefold 子串匹配）：

* `clipsoon.internalwrite` —— 本应用的写入标记格式 `ClipSoon.InternalWrite`
* `concealed`
* `transient`
* `excludeclipboardcontentfrommonitorprocessing`

外加 `CanIncludeInClipboardHistory`：读该格式字节，读失败也视为私有；`not bool(value and any(value))` →
私有（与 macOS 同规则）。

**自身写入 marker 排除（Windows 专有）**

* 写入方在每种负载中都追加 `ClipSoon.InternalWrite`，内容为 `request_id.encode("ascii") + b"\0"`
  （用终止符表示逻辑长度，规避 `GlobalSize` 的分配对齐）。
* 读取方在 `_attempt_pending_once` 里先调 `reader.is_internal_write()`
  （`IsClipboardFormatAvailable(ClipSoon.InternalWrite)`）；命中则不读内容，直接产出
  `{"kind":"ignored","reason":"internal-write"}` 快照。
* 写入成功后 broker 调 `ignore_sequence(matching_sequence)`：宿主 `last_sequence` 前进、清 pending、
  停掉重试 timer，因此后续 `WM_CLIPBOARDUPDATE` 不会再采到自己的写入。

**主进程侧（`ClipboardController`）的 Windows 特有逻辑**

* `--ipc-dir <data_dir>/ipc`、`--after-sequence <last accepted>`（重启游标，重启后立即 replay 当前值）。
* manifest 存储任务串行化：`_windows_manifest_queue` + 单任务 `_windows_manifest_task`；
  epoch（`_windows_capture_epoch`）变化即视为过期（暂停/清空/重启后丢弃）。
* 校验：manifest 大小必须 `0 < size <= 64 MiB` 且与上报字节数相等；`protocol == 1`；`sequence == 期望`；
  `kind == 期望`；临时文件名不得含路径分隔符、不得是符号链接、解析后父目录必须是 ipc 目录。
* 落库失败重试：`_windows_capture_failures[sequence]` 计数，重试 3 次，间隔 `QTimer.singleShot(50, ...)`
  （第 3 次失败后前进 accepted sequence 并报错）。
* 采集错误（`retrying=false`）→ `_restart_or_abandon_windows_sequence`：最多重启宿主 3 次，之后报
  `剪贴板记录失败：{message 或 无法读取当前内容}`。
* 无效数据 → `剪贴板宿主返回了无效数据`。
* IPC 孤儿文件清理：启动/重启宿主前扫描 ipc 目录，删除 `manifest-`、`clip-`、`write-manifest-`、
  `write-png-`、`write-dibv5-`、`write-dib-` 及其 `.` 前缀临时文件，但保留仍在使用 session 的文件
  （session 从文件名倒数解析：32 位小写 hex）。

---

## 2. 全局快捷键

### 2.1 设置值与语法（跨平台共有）

* 语法只有两种：`double:<modifier>` 与 `combo:<mod>[+<mod>...]+<key>`。
* `valid_hotkey`（`core.py:298`）：
  * `double:` 后必须是 `ctrl|shift|alt|meta` 之一；
  * `combo:` 必须同时含至少一个修饰键（`ctrl/shift/alt/meta`）与至少一个非修饰键；
  * 其他前缀非法。
* 非法值在 `AppSettings.validated()` 中回退为 `double:ctrl`。
* 默认值：macOS `double:ctrl`；Windows `combo:ctrl+shift+space`（`WINDOWS_DEFAULT_HOTKEY`）。
* 双击间隔 `double_tap_interval_ms` 默认 **420**，允许范围 **180–900**（设置 UI spinbox 同范围），
  状态机内部再钳到 **0.18–0.90 秒**。

### 2.2 macOS 双击状态机（`HotkeyStateMachine`，纯函数式，可测）

时间戳单位秒，默认时钟 `time.monotonic`。`configure(spec, interval_ms)`：

* `interval = max(0.18, min(0.9, interval_ms/1000))`。
* 重置 `_pressed`、`_pressed_at`、`_press_started`、`_last_tap`、`_chorded`、`_combo_latched`。
* `double:` → `_target = 修饰键名`，`_combo = frozenset()`。
* `combo:` → `_target = ""`，`_combo = frozenset(spec.removeprefix("combo:").split("+"))`。

按键名规范化 `_canonical_key`：`casefold()` 后去掉 `key.` 前缀，再映射
`control→ctrl`、`ctrl_l/r→ctrl`、`shift_l/r→shift`、`alt_l/r→alt`、`alt_gr→altgr`、`cmd/cmd_l/cmd_r→meta`。
pynput 事件用 `getattr(key, "char", None) or str(key)`。

`press(key, at)`：

1. 规范化；`_prune_stale_keys(at)`。
2. 空 key 或已在 `_pressed` 中 → 返回（**忽略 OS 自动重复**）。
3. `double:` 模式：
   * 按下的正是目标键 → 记录 `_press_started = at`，`_chorded = bool(_pressed)`（之前已按着别的键 → 视为组合）。
   * 按下的不是目标键 → 若目标键当前按住则 `_chorded = True`；并且 `_last_tap = None`（任何其它按键都打断双击）。
4. 记入 `_pressed` / `_pressed_at`。
5. `combo:` 模式：`_combo <= _pressed` 且未 latch → `_combo_latched = True` 并**触发回调**（keydown 即触发，不等释放）。

`release(key, at)`：

1. 不在 `_pressed` → 返回。
2. `double:` 且释放的是目标键：
   * `duration = at - _press_started`（`_press_started` 为 None 时取 `interval+1`，必然判为无效）。
   * `valid_tap = (not _chorded) and 0 <= duration <= interval`。
   * 有效 tap 且 `_last_tap` 存在且 `at - _last_tap <= interval` → 清 `_last_tap` 并**触发回调**（双击成立）。
   * 有效 tap 但无前一击 → 记录 `_last_tap = at`。
   * 无效 → `_last_tap = None`。
   * 复位 `_press_started`、`_chorded`。
3. 移出 `_pressed`；若 combo 已 latch 且不再被完全覆盖 → 解除 latch（可再次触发）。

**漏失 keyup 清理** `_prune_stale_keys(at)`：

* `stale_after = max(1.0, interval * 2)`（420 ms 默认 → 1.0 s）。
* 超过阈值的按键视为"卡住"，从 `_pressed`/`_pressed_at` 移除；若目标是它，同时清
  `_press_started`/`_chorded`/`_last_tap`；combo 不再完整覆盖时解除 latch。

**监听与失败**

* `pynput.keyboard.Listener(on_press, on_release)`，`listener.start()`。
* macOS 且 `getattr(listener, "IS_TRUSTED", True) is False` → `failed("需要在系统设置中授予 ClipSoon 辅助功能权限")`。
* 启动抛异常 → `failed(f"全局快捷键不可用：{exc}")` 并记 exception 日志。
* 组合键回调参数为 `None`（macOS 无原生上下文）。

**存活监控（仅非 Windows）**

* `QTimer` 间隔 **2000 ms** 调 `_ensure_hotkey_listener`；`hotkey.is_running` 为真则清零下次重启时间。
* 否则若 `now >= _next_hotkey_restart_at` → 记 warning 并 `hotkey.start(settings)`，下次时间
  `now + 15.0 s`（`_HOTKEY_RESTART_BACKOFF_SECONDS`）。

**设置热更新**

* macOS 侧 `update_settings` 只**重建状态机**（`HotkeyStateMachine`），**不重建** pynput 监听器。
* 重启动作被 180 ms 单次定时器延后（`_hotkey_restart_timer`，180 ms），避免在 Qt 仍在派发按键事件时
  拆掉 native event tap。
* Tauri 版：组合键模式启动时不创建事件 tap，但必须初始化热键服务状态并保存回调 sink；
  `update_hotkey` 的组合键分支直接 `UnregisterEventHotKey` → `RegisterEventHotKey` 重绑，
  不得因为"双击监听未运行"而提前返回（否则旧快捷键会继续生效、新快捷键不注册）。

### 2.3 Windows 热键宿主（`RegisterHotKey`）

**仅支持 `combo:`**。若设置为 `double:*`：

* `GlobalHotkeyService.start` 强制改用 `WINDOWS_DEFAULT_HOTKEY`，并提示
  `Windows 已停用不可靠的双修饰键监听，当前使用 Ctrl+Shift+Space；可在设置中修改组合键。`
* 首次启动迁移（`app.py`）：若持久化热键无法被 `parse_registered_hotkey` 解析 → 写入
  `combo:ctrl+shift+space`，面板状态与托盘通知
  `Windows 呼出快捷键已更新为 Ctrl+Shift+Space；可在设置中修改为其他组合键。`
  （托盘标题 `ClipSoon 快捷键已更新`，6 秒）。

**注册**

* 单实例互斥量 `Local\ClipSoon.GlobalHotkeyHost`；获取失败 → `{"type":"error","fatal":true,
  "code":"already_active"}`，退出码 **3**；父进程把 `already_active` 文案改写为
  `正在等待旧的 ClipSoon 热键宿主退出`，且**不是**永久失败（会重试）。
* `RegisterHotKey(hwnd, REGISTERED_HOTKEY_ID=1, modifiers, vk)`；失败 → `registration_failed`，
  消息 `无法注册全局快捷键：{exc}`，退出码 **4**，代码属于永久失败集合
  `{"invalid_hotkey","registration_failed"}`（不再重启）。
* 解析失败 → `invalid_hotkey`，退出码 **5**。
* 其他启动异常 → `startup_failed`，`Windows 热键宿主启动失败：{exc}`，退出码 **6**。
* 修饰位：`MOD_ALT=0x1`、`MOD_CONTROL=0x2`、`MOD_SHIFT=0x4`、`MOD_WIN=0x8`，**始终附加
  `MOD_NOREPEAT=0x4000`**（阻止按住重复触发）。
* `WM_HOTKEY` 且 `wparam == 1` → `engine.activate(clock())`；写管道失败 → `WM_CLOSE` 自杀。
* 心跳：`SetTimer(hwnd, HEARTBEAT_TIMER_ID=0xC501, 500)`；`WM_TIMER` → `heartbeat` 事件
  （`monotonic_ms`）。
* 收到控制流 `shutdown`（或 `{"type":"shutdown"}`）→ `WM_CLOSE`；控制流 EOF / 异常 → `os._exit(0)`。
* `--parent-pid` 监视线程：父进程退出 → `os._exit(0)`。

**热键字符串解析（`parse_registered_hotkey`，Windows 必须逐条复刻）**

1. 必须以 `combo:` 开头，否则 `ValueError("不是组合快捷键：...")`。
2. 按 `+` 切分、trim、casefold、丢弃空 token。
3. 修饰：`ctrl`/`control` → CONTROL；`shift` → SHIFT；`alt` → ALT；`meta`/`win`/`windows`/`cmd`/
   `command` → WIN。
4. 其余 token 必须**恰好 1 个**，且修饰位集合不能只有 `MOD_NOREPEAT`：
   `ValueError("无效的组合快捷键：...")`。
5. 主键解析顺序：
   * 单字符且 ASCII 字母数字 → `ord(upper)`（因此只支持 A–Z / 0–9）。
   * 标点表 `_PUNCTUATION_VIRTUAL_KEYS`（`; : = , < - _ . > / ? \` ~ [ { \ | ] } ' "`），部分自带
     `MOD_SHIFT`（如 `:`、`<`、`_`、`?`、`"` 等）。
   * `f1`–`f24` → `0x70 + n - 1`。
   * 命名键表 `_NAMED_VIRTUAL_KEYS`：`backspace 0x08`、`tab 0x09`、`enter/return 0x0D`、`escape/esc 0x1B`、
     `space 0x20`、`pageup/pgup 0x21`、`pagedown/pgdown 0x22`、`end 0x23`、`home 0x24`、`left 0x25`、
     `up 0x26`、`right 0x27`、`down 0x28`、`insert/ins 0x2D`、`delete/del 0x2E`、`plus 0xBB`；
     `plus` 额外要求 SHIFT。
   * 其他 → `ValueError("不支持的组合快捷键按键：...")`。

**录制与格式化（UI，跨平台共有语义）**

* 录制控件：`QKeySequenceEdit`，`setMaximumSequenceLength(1)`。
* `_parse_hotkey(text)`：以 `++` 结尾 → 视为 `plus` 键；按 `+` 切分；别名
  `control→ctrl`、`cmd/command/win→meta`、`option→alt`；**macOS 上 Qt 的 `Ctrl`/`Meta` 与物理键相反，
  需要互换**（`Ctrl`→`meta`，`Meta`→`ctrl`）；必须同时含修饰键与非修饰键，否则返回 `""`（非法）；
  输出顺序固定为 `ctrl`、`shift`、`alt`、`meta`，再接普通键，最后 `combo:` + `+` 连接。
* `_hotkey_display(spec)`：GUI 展示用；macOS 标签映射为 `ctrl→"Meta"`、`meta→"Ctrl"`，其余大写；
  Windows 为 `ctrl→"Ctrl"`、`meta→"Meta"`。
* Windows 保存前额外校验 `parse_registered_hotkey`，失败弹窗标题 `快捷键无效`，正文
  `Windows 不支持该全局组合键：{exc}`；通用非法提示为
  `组合键必须包含 Ctrl/Shift/Alt/Command 和一个普通键。`
* Windows 设置界面隐藏"双击间隔"与呼出方式下拉，只有一行"快捷键" + `QKeySequenceEdit`；
  非 Windows 提供 5 项下拉：`双击 Ctrl` / `双击 Shift` / `双击 Alt / Option` /
  `双击 Command / Win` / `自定义组合键`（值分别为 `double:ctrl|shift|alt|meta|custom`）。

### 2.4 冲突回退策略（Windows，`app.py`）

按以下优先级处理 `registration_failed`：

1. **有 pending rollback**（本次设置改动前的已确认配置，`_pending_hotkey_rollback`）且失败热键正是本次
   pending 候选 → 恢复旧配置（`hotkey` 与 `double_tap_interval_ms` 一起），重启宿主，状态栏/托盘：
   `{failure_message}；已恢复上一个快捷键`；持久化失败再追加 `；但无法保存恢复结果：{exc}`。
   托盘标题 `ClipSoon 快捷键已恢复`，6 秒。
2. **无 pending rollback** 且失败热键不是默认值 → 切换为 `combo:ctrl+shift+space` 并重启，文案
   `{failure_message}；已改用 Ctrl+Shift+Space`（持久化失败追加 `；但无法保存替代配置：{exc}`）。
   托盘标题 `ClipSoon 快捷键已切换`，6 秒。
3. 失败热键已是默认值 → 视为不可用：`_hotkey_failed(message)`，状态栏显示，托盘标题
   `ClipSoon 快捷键不可用`，6 秒（永久失败码不会重启宿主）。

`ready` 事件处理：仅当 `settings.hotkey == hotkey` 时把当前设置记为 `_confirmed_windows_hotkey`，
并清除 pending 候选与 rollback。

### 2.5 心跳与子进程重建阈值（`windows_workers.py`）

| 常量 | 值 | 含义 |
| --- | --- | --- |
| `_HEALTH_CHECK_INTERVAL_MS` | 250 | 健康检查周期（先 `readAllStandardOutput` 再判断） |
| `_STARTUP_TIMEOUT_SECONDS` | 4.0 | 未见 `ready`：`启动握手超时` |
| `_HEARTBEAT_TIMEOUT_SECONDS` | 1.75 | 最近活动距今超时：`心跳超时` |
| `_CLIPBOARD_NATIVE_OPERATION_TIMEOUT_SECONDS` | 10.0 | 原生读/写事务超时：`原生剪贴板写入超时` / `原生剪贴板读取超时` |
| `_CLIPBOARD_MATERIALIZATION_TIMEOUT_SECONDS` | 120.0 | 落盘阶段：`剪贴板内容转换落盘超时` |
| `_STABLE_UPTIME_SECONDS` | 10.0 | 稳定运行该时长后重置重启退避 |
| `_MAX_PROTOCOL_BUFFER_BYTES` | 1048576 | 单行/无换行缓冲上限，超限杀进程并报 `Windows {role} 宿主协议数据过大` / `...协议消息过大` |

* 重启退避：`delay = 0`（主动重启）或 `min(5000, 125 * 2^n)`；`n` 上限 6。
* 主动重启：发 `{"type":"shutdown","parent_pid":...}` → `waitForBytesWritten(100)` → 350 ms 后仍未退出则
  `kill()`。
* 停止：发 shutdown → `waitForFinished(350)` → `kill()` → 再 `waitForFinished(350)`。
* 协议校验（`WorkerProtocolCursor`）：`protocol==1`、`role` 匹配、`session_id` 必须等于本次启动生成的
  32 位 hex、`event_id` 单调递增、**首个被接受的必须是 `ready`（或 `fatal:true` 的 error）**。
  `ready` 的 `pid` 必须等于进程 pid，否则丢弃。
* 允许的消息类型：通用 `ready|heartbeat|error`；hotkey 追加 `hotkey`；clipboard 追加
  `clipboard|capture_started|capture_materializing|write_started|write_result|verify_result`。
* `FailedToStart` → `Windows {role} 宿主无法启动`。

---

## 3. 发送 / 粘贴链路（`SelectionSender`）

### 3.1 入口与预检

`send(item, target)` = `send_many((item,), target)`。

`send_many(items, target)`：

| 情形 | 行为 / 文案 |
| --- | --- |
| 已有任务（`_busy`） | `rejected("已有发送任务正在进行，请稍候")` |
| 空批次 | 静默返回 |
| 单项 | `mode="single"` → `_send_item(item)` |
| 多类型混合 | `rejected("一次批量发送只支持同一类型；请分别选择文本、图片或文件")` |
| 多文本 | `mode="aggregate_text"`，合并为一条后 `_send_item` |
| 多文件 | `mode="aggregate_files"` → `_start_file_batch_validation()` |
| 多图片 > 20 | `rejected("一次最多批量发送 20 张图片")` |
| 多图片且 target 为空 | `rejected("未找到原目标窗口，无法批量发送图片")` |
| 多图片且 `paste_after_selection=False` | `rejected("批量发送图片需要开启“选择后自动粘贴”")` |
| 多图片正常 | `mode="sequential_images"` → `_send_next_batch_image()` |

`_begin_batch` 记录：`_batch_item_ids`、`_current_item_ids`、`_batch_target`、`_batch_total`、
`_batch_completed=0`、图片批量则 `_batch_image_deadline = now + 60s`、文件批量则
`_batch_file_validation_deadline = now + 10s`、清空文件校验队列、`_batch_validation_restarts=0`。
**批量（>1 项）时对设置做快照**（`replace(settings)`）——批次运行中改设置只影响下一次请求。

### 3.2 单条文本 / 图片 / 文件

`_send_item(item)`：`_send_generation += 1`。

* `FILES`：若同一 `item.id` 正在验证 → `原文件仍在验证，请稍后重试`；并发验证 ≥2 →
  `后台文件验证繁忙，请稍后重试`。否则起守护线程 `ClipSoon-file-validation-{gen}` 执行
  `repository.validate_file_item(id)`，并 `QTimer.singleShot(3000, timeout)`。
* 其他类型：直接 `_request_item_write(item, target, gen)`。

**文件项验证语义（跨平台共有，与 §8 的 revision CAS 联动）**

`validate_file_item` 最多重试 8 次：读行 → 取 `revision` → 在锁外做文件系统探测 → 重新读行并比对
`revision`；不一致则重试；一致且缺失则按 `revision` CAS 删除并返回 None；一致且存在则返回
`ValidatedFileItem(item, revision)`。8 次都被并发改写 → 返回 None（不允许基于持续变动的状态发 `CF_HDROP`）。

"definitively missing" 判定（`_file_path_is_definitively_missing`）：

* `stat` 抛 `FileNotFoundError/NotADirectoryError` 时，先取存储根（Windows 盘符 `X:\`；macOS
  `/Volumes/<vol>`；POSIX `/`）。
* 路径本身等于存储根 → 不判定缺失。
* 存储根不可达 → **不判定缺失**（保留历史，避免断开的网络卷/移动盘清空记录）。
* 存储根可达 → 再探测一次路径；仍失败 → 再次确认存储根可达才判定缺失（关闭"瞬时恢复"竞态）。
* `OSError`（权限、设备不可用等）→ 一律不判缺失。

**claim 与重试**：`claim_validated_file_item` 返回
`MISSING`（行已不存在 → `原文件已不存在，已从历史移除`）/
`REFRESHED`（revision 变了 → 用新 id 重新验证，文案不变）/
`ACCEPTED`（继续写剪贴板）/ 其他 → `无法确认原文件`。
claim 抛异常 → `无法确认原文件：{exc}`。
验证任务抛异常 → `无法验证原文件：{error}`；3 s 超时 → `原文件验证超时，请重试`。

### 3.3 写入与 ACK

`_request_item_write` → `clipboard.request_write(item, cb)`。

**非 Windows（macOS）**：

* `request_id = uuid4().hex`；`write_item` 成功 → 回调
  `ClipboardWriteReceipt(request_id, kind, 当前 changeCount)`；失败 → `(None, "无法写入系统剪贴板")`。
* 图片项若 `QImage(item.image_path)` 为空或 PNG 读取失败 → `write_item` 返回 False。

**Windows**：

* 主进程不再同步写；生成 `write-manifest-{session}-{request}.json` + 负载文件（PNG/DIBV5/DIB 或文本/文件列表），
  清单协议 `{"protocol":1,"session_id","request_id","kind", ...}`；文本必须非空，文件列表必须非空，
  图片 PNG 必须以 PNG 签名开头且 `0 < len <= 256 MiB`，并能被解码、`width*height*4 <= 128 MiB`。
* 写入总超时 **22 000 ms**（`_WINDOWS_WRITE_DEADLINE_MS`）；ACK 需含 `ok==true` 且 `sequence > 0`。
* 收到 ACK 时更新 `_last_sequence` 与 `_suppressed_sequence`，避免把自己写入当成外部采集。
* 可重试错误码 `{"clipboard_busy","verification_failed","close_failed"}` 且 `attempts < 2` 且未超时 →
  重建全部会话产物并**只重放一次**同一逻辑请求。
* 其他错误码直接失败（`error` 或 `code` 或 `原生剪贴板写入失败`）。
* 死线到期 → `Windows 剪贴板写入确认超时`。

`_item_write_finished`：generation 过期 / `_image_batch_deadline_reached` / 本次 generation 已派发过 → 丢弃。
`receipt is None` 或 `receipt.kind != item.kind` →

* 有 error：`无法写入系统剪贴板：{error}`
* 无 error：`无法写入系统剪贴板`

### 3.4 mark_used → 隐藏 → 激活 → verify（跨平台共有顺序）

`_dispatch_written(item, target, receipt, gen)`：

1. `mark_used_many(unique(current_item_ids))`（无该方法则逐个 `mark_used`）。
   失败 → `已复制，但无法更新历史使用次数：{exc}`（**success=False**，内容已在剪贴板）。
   本版新增：本次为**单条**发送且该条不在“全部”前 10 项时，用同一时机把 `updated_at` 刷新为严格最新（`revision+1`）以置顶；多选批量不提升（见 acceptance-spec `REPO-25`/`REPO-26`）。
2. `_hide_panel()`，且整批只调用一次（`_batch_panel_hidden`）。
3. `settings = _batch_settings or _settings()`。
4. `not settings.paste_after_selection or target is None` → `finish("已复制到剪贴板", success=True)`。
5. `sequential_images` 且 `_batch_completed > 0` → `QTimer.singleShot(0, verify)`（不重新激活面板，避免抢焦点）。
6. 否则 `QTimer.singleShot(35, activate_then_verify)`。

`_activate_then_verify`：

* `target.activate()` 失败 → `已复制，但无法恢复目标窗口`（success=False）。
* 成功 → `QTimer.singleShot(settings.paste_delay_ms, verify)`（默认 180，范围 60–2000）。

`_verify_before_paste`：

1. `target.is_active()` 为假时：
   * Windows 且 `foreground_window_id() == target.identifier` 且 `focus_retry_count < 3` →
     按 `_WINDOWS_FOCUS_RETRY_DELAYS_MS = (40, 80, 120)` 依次重试（应对目标应用异步重建输入控件）。
   * 否则 `已复制，但目标窗口未激活`。
2. `clipboard.request_verify(receipt, cb)`。

**verify 实现**

* macOS：`changeCount != receipt.sequence` → `(False, "剪贴板内容已变化")`；读
  `application/x-clipsoon-request-id` 与 `receipt.request_id` 比对；一致 → `(True, "")`，否则
  `(False, "剪贴板内容已变化")`。读异常 → `(False, "无法验证剪贴板内容")`。
* Windows：宿主 `verify_clipboard`，校验 request_id/kind/sequence 合法性 → 校验**owner 是宿主 hwnd**、
  **必需格式齐全**、**InternalWrite marker 前缀匹配**；`_IDENTITY_VERIFY_ATTEMPTS = 4` 次循环，
  顺序为"读 seq → 查 owner → 查格式 → open（带重试）→ 读 marker → close → 再读 seq"，
  若期间 sequence 前进则在新的 sequence 上重新校验完整身份。超时 5 000 ms
  （`_WINDOWS_VERIFY_DEADLINE_MS`）→ `Windows 剪贴板验证超时`。
  另外：`worker.is_capture_pipeline_busy` 或本会话被抢占 → 立即 `(False, "剪贴板内容已变化")`。
* 其他平台：直接 `(True, "")`。

### 3.5 聚合文本（多选文本）

`_combine_text_items`：

* 换行符：**Windows `"\r\n"`，macOS/其他 `"\n"`**。
* 直接 `line_break.join(item.text ...)`，无前后缀、无空行插入。
* 生成的伪 item：`id="__clipsoon_combined_text__"`、`content_hash="combined-text"`。

Windows 写入时 `_load_write` 再对全文做 `\r\n|\r|\n → \n → \r\n` 归一化，并以 UTF-16LE + `\0\0`
写入 `CF_UNICODETEXT`。文本中含 `\0` → `text manifest value must be a NUL-free string`。

### 3.6 聚合文件（多选文件）

`mode="aggregate_files"`，流程：

1. `_start_file_batch_validation`：`_send_generation += 1`，`pending_ids = batch_item_ids`，
   清空 `validated_files`，逐个验证。
2. `_start_next_file_batch_validation`：
   * 剩余时间 `<= 0` → `批量文件验证超时，请重试`。
   * 该 id 已在验证中 → `原文件仍在验证，请稍后重试`。
   * 并发 ≥2 → `后台文件验证繁忙，请稍后重试`。
   * 否则起验证线程，定时器取 `min(3000, 剩余)`。
3. `_file_item_validated`（聚合分支）：把 `ValidatedFileItem` 追加并继续下一个。
4. `_complete_file_batch_validation`：
   * 对每个已校验项调 `claim_validated_file_item`：`MISSING` → `原文件已不存在，已从历史移除`；
     `REFRESHED` → 重启整批（`_batch_validation_restarts += 1`，>3 → `文件记录持续变化，请稍后重试`）；
     `ACCEPTED` 收集。
   * claim 异常 → `无法确认原文件：{exc}`。
   * 扁平化文件列表并按 `os.path.normcase(os.path.normpath(path))` **去重**（保留首次出现）。
   * 空 → `批量文件列表为空`。
   * `> 1000` → `一次最多批量发送 1000 个文件或目录`（`_MAX_FILE_BATCH_PATHS`）。
   * 首次 → 启动**最终路径校验任务** `_FileBatchPathValidationTask`
     （id `__clipsoon_file_batch_final_validation__`），对扁平化后的全部路径做一次"无缺失"检查，
     定时器同样 `min(3000, 剩余)`。
   * 最终校验失败（`valid is not True`）→ 重启整批（>3 次 → `原文件已不存在，已停止批量发送`）；
     异常 → `无法验证批量文件：{error}`。
   * 最终校验通过后再**重新 claim 一次**：若扁平化结果与已校验路径不一致 → 重启整批（同理上限 3 次）。
   * 剩余时间为 0 → `批量文件验证超时，请重试`。
   * 通过后记 `_batch_file_count`，构造伪 item
     `id="__clipsoon_combined_files__"`、`content_hash="combined-files"`、`files=flattened`，
     写入剪贴板（Windows 端写 `CF_HDROP` + `Preferred DropEffect=DROPEFFECT_COPY(1)` +
     `ClipSoon.InternalWrite`；文件必须绝对路径且存在且是文件或目录，否则
     `files manifest paths must be absolute existing files or directories`）。

关键不变量：**10 s 批级死线**（不是每条 10 s）、**每条 3 s 验证超时**、**并发 2**、**revision CAS**、
**最多 3 次重启**、**最多 1000 条路径**。

### 3.7 聚合图片（多选图片）

`mode="sequential_images"`：

* 上限 **20 张**（`_MAX_IMAGE_BATCH_ITEMS`）；批级预算 **60 000 ms**（`_IMAGE_BATCH_DEADLINE_MS`）。
* 每张：`_send_next_batch_image` → 预算检查 → `_send_item`（write → … → paste）。
* 粘贴成功后 `_image_item_pasted`：`_send_generation += 1`、`_batch_completed += 1`、
  `QTimer.singleShot(image_batch_interval_ms, _image_settle_finished)`。
* `image_batch_interval_ms`：设置值，**默认 100**，允许 **20–1000**，读取时 `min(1000, max(20, value))`，
  非法值退回 100。测试可注入 `image_batch_settle_ms` 覆盖。
* settle 结束 → 再次 `target.is_active()`（否则 `目标窗口已变化，已停止后续图片`）→
  对**上一张**的 receipt 再 `request_verify`（确保等待期间没被外部覆盖）：
  * verify 失败 → `剪贴板已变化，已停止后续图片：{error}`；
  * 再次校验前台失败 → `目标窗口已变化，已停止后续图片`；
  * 还有下一张 → 继续；否则 `finish("已触发粘贴", success=True)`。
* 图片批次中 verify 失败文案（在 `_clipboard_verified` 内优先判断）：`剪贴板已变化，已停止图片批次：{error}`。
* 预算到期 → `图片批量发送超时，已停止后续图片`（success=False）。
* 完成汇总（`_finish_send`）：
  * 成功 → `已触发 {completed}/{total} 张图片粘贴`
  * 部分完成失败 → `已触发 {completed}/{total} 张图片粘贴；{原失败文案}`
  * 0 张 → `已触发 0/{total} 张图片粘贴；第 1 张图片发送失败：{原失败文案}`

### 3.8 失败重写一次与"已复制"降级

`_clipboard_verified(ok=False)`：

* 图片批量 → 直接 `finish`（中止整批，不重写）。
* `rewrite_count >= 1` → `剪贴板验证失败，已取消自动粘贴：{error}`（无 error 时去掉 `：` 部分）。
* 否则：`_send_generation += 1`（使旧回调失效）→ `clipboard.request_write(同一 item)` →
  `_rewrite_finished`：
  * receipt 为空/类型不符 → `剪贴板重写失败，已取消自动粘贴：{error}`；
  * 否则 `_verify_before_paste(..., rewrite_count=1)`（**整条链路只允许一次重写**）。

**降级为"已复制"的文案（success=False，但内容已在剪贴板）**

| 场景 | 文案 |
| --- | --- |
| 未开启自动粘贴/无目标 | `已复制到剪贴板`（success=True，视为正常） |
| 目标恢复失败 | `已复制，但无法恢复目标窗口` |
| 目标未激活 | `已复制，但目标窗口未激活` |
| 自动粘贴注入失败 | `已复制，但自动粘贴失败` |
| 使用计数更新失败 | `已复制，但无法更新历史使用次数：{exc}` |

**成功文案**

* Windows：`已触发粘贴`
* macOS/其他：`已发送`
* 聚合文件（仅复制）：`已合并复制 {total} 条文件记录（{file_count} 个文件或目录）`
* 聚合文件（粘贴）：`已触发 1 次文件粘贴（{total} 条记录，共 {file_count} 个文件或目录）`
* 多文本仅复制：`已合并复制 {total} 项`
* 多文本 Windows 粘贴：`已触发 1 次粘贴（{total} 项）`
* 多文本 macOS 粘贴：`已合并发送 {total} 项`
* 失败统一为 `{total} 项合并发送失败：{原文案}` / `{total} 条文件记录批量发送失败：{原文案}`

`_finish_send` 会先 `_send_generation += 1`、`_validation_generation += 1` 使迟到回调失效，再清空全部批次状态
与 `_busy`，最后 `finished.emit(message, success)`。

---

## 4. 目标窗口捕获与恢复

### 4.1 捕获时机（跨平台共有）

`show_panel` 在**面板显示之前**捕获目标：

* macOS：`NSWorkspace.sharedWorkspace().frontmostApplication()` → `ForegroundTargetHandle("mac", pid, localizedName)`。
* Windows：优先使用热键宿主在**触发瞬间**快照并通过消息带来的
  `target_hwnd/target_thread_id/target_process_id/focus_hwnd/focus_thread_id/focus_process_id`；
  `PlatformBridge.target_from_window_id(...)` 会校验 TID/PID 是否仍与快照一致，不一致返回 None（视为陈旧），
  于是退回实时 `capture_target()`。
* `capture_target` 实时路径：`GetForegroundWindow` → `GetWindowThreadProcessId` → `GetGUIThreadInfo(tid).hwndFocus`
  → 焦点窗口的 `(tid, pid)`；焦点采集抛异常则只记录顶层窗口。
* 都拿不到 → `target = None`（发送时降级为"已复制到剪贴板"）。

### 4.2 macOS

* 激活：`NSRunningApplication.runningApplicationWithProcessIdentifier_(pid)` →
  `activateWithOptions_(NSApplicationActivateIgnoringOtherApps)`；返回 False 表示失败。
* 前台判定：`NSWorkspace.frontmostApplication().processIdentifier() == identifier`。
* 权限：`ApplicationServices.AXIsProcessTrusted()` → `bool`；导入失败返回 False。
  主动申请：`AXIsProcessTrustedWithOptions({kAXTrustedCheckOptionPrompt: True})`，随后
  `open "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"`（`os.spawnlp`）。
* 应用以 accessory 策略运行：`NSApplication.setActivationPolicy_(NSApplicationActivationPolicyAccessory)`，
  无 Dock 图标。

### 4.3 Windows 快照与恢复

**快照结构**（`ForegroundTargetHandle`）：`kind="windows"`、`identifier=hwnd`、`name=窗口标题`、
`target_thread_id`、`target_process_id`、`focus_window`、`focus_thread_id`、`focus_process_id`。

**激活（`ForegroundTargetHandle.activate`）**

1. `IsWindow(hwnd)` 为假 → False。
2. `_validated_windows_target`：重新取 `(tid, pid)`，为 0 或与快照不符 → 记 warning
   `Captured Windows target identity is stale; hwnd=...` → False（HWND 被复用保护）。
3. 校验焦点窗口 `_validated_windows_focus`：`IsWindow`、TID/PID 与快照一致、且
   `GetAncestor(focus, GA_ROOT) == target hwnd`（焦点必须是目标的后代）。
4. **仅在 `IsIconic(hwnd)` 为真时** `ShowWindow(hwnd, 9 /*SW_RESTORE*/)`。
   注释明确：SW_RESTORE 会取消最大化，因此**不能**对普通/最大化窗口使用，避免改变用户窗口状态。
5. `BringWindowToTop` → `SetForegroundWindow` → 比对前台。
6. 若已知焦点窗口且 `foreground_ready && GetGUIThreadInfo(focus_tid).hwndFocus == focus_hwnd` → 成功返回。
7. 否则启动**一次性焦点 helper**（`subprocess.run`，超时 **1.5 s**，`CREATE_NO_WINDOW`，
   stdin/stdout 丢弃、stderr 捕获）：
   * target 模式参数：`--mode target --target-hwnd --target-thread-id --target-process-id`
     [`--focus-hwnd --focus-thread-id --focus-process-id`]。
   * 退出码 0 视为成功；超时记 error 并返回 False；OSError 记 exception 返回 False；
     非 0 记 warning（含 stderr 摘要）返回 False。
8. helper 之后再核对前台与焦点；若前台已就绪但焦点仍不对 → `_adopt_current_windows_focus` 兜底
   （依次用 tid=0、目标 tid、原焦点 tid 调 `GetGUIThreadInfo`，取 hwndFocus，要求
   `IsWindow`、焦点 pid ∈ {原焦点 pid, 目标 pid}、`GA_ROOT == target`）。
9. 只要前台切换成功就返回 True，后续粘贴前由 `is_active()` 严格把关（见 §3.4 的 40/80/120 ms 重试）。

**helper 内部（`windows_focus_host.py`）**

* 退出码：`0` OK、`64` 用法错误、`65` 身份陈旧、`66` AttachThreadInput 失败、`67` 激活后复核失败、
  `68` 解绑失败、`69` 原生异常。
* `_run_attached_transaction`：`PeekMessage(PM_NOREMOVE)` 确保自身消息队列存在 → 取当前 TID →
  对 `foreground_tid`、`target_tid`、(可选)`focus_tid` 去重后依次 `AttachThreadInput(cur, tid, True)`；
  任一失败 → 66；身份复核不符 → 65；否则执行 activate（`IsIconic`→`SW_RESTORE(9)`、
  `BringWindowToTop`、`SetForegroundWindow`、可选 `SetFocus`）→ 65 号以外皆 0。
* `finally` 逆序解绑，每个 tid 最多 2 次尝试；仍失败 → 68（进程退出即最终兜底，绝不把解绑失败当成功）。
* 最终复核 `foreground == target && (focus is None || GetGUIThreadInfo(focus_tid).hwndFocus == focus)`，
  否则 67。

**前台激活许可**：热键宿主在触发的同一瞬间调用 `AllowSetForegroundWindow(父进程 pid)`，
把"允许设置前台窗口"的特权转交给主进程，结果通过 `foreground_granted` 字段上报；主进程仅在 debug 记录失败。

**面板自身激活（`request_window_activation`）**

* 必须 `IsWindow` 且 `GetWindowThreadProcessId(hwnd).pid == os.getpid()`，否则记 warning
  `Refusing to activate a panel window not owned by ClipSoon; hwnd=...` 并返回 False。
* `ShowWindow(5 /*SW_SHOW*/)` → `BringWindowToTop` → `SetForegroundWindow` → 前台一致即成功；
  否则起 helper `--mode panel --panel-hwnd --panel-process-id`，再比对前台。

**1.5 s 硬超时**：`FOCUS_HELPER_TIMEOUT_SECONDS = 1.5`，同时用于 helper 内部无阻塞预期与
`subprocess.run(timeout=1.5)`；超时后主进程**不重试**，直接认为激活失败。

---

## 5. 粘贴合成按键

### 5.1 macOS

`PynputPasteAdapter.paste()`：`pynput.keyboard.Controller()`，`modifier = Key.cmd`；
`with controller.pressed(modifier): controller.press("v"); controller.release("v")`；
**异常 → 返回 False；否则返回 True**（pynput 在 macOS 上通过 Quartz
`CGEventCreateKeyboardEvent` + `CGEventPost` 合成，语义等价 Cmd↓ V↓ V↑ Cmd↑，但本实现对系统返回值不可见，
不做二次校验）。

### 5.2 Windows

`send_windows_paste_input(user32, kernel32)`：

* 一次 `SendInput` 传 **4 个事件**：`Ctrl↓ (VK_CONTROL=0x11)`、`V↓ (VK_V=0x56)`、
  `V↑`（`KEYEVENTF_KEYUP=0x0002`）、`Ctrl↑`。
* 调用前 `SetLastError(0)`；返回值为实际插入事件数。
* `sent == 4` → 成功（日志 `Windows paste input injected; events=4`）。
* 否则记 warning（`events={sent}/4 error={errno}`）；若 `sent > 0`（可能是部分插入，Ctrl 或 V 卡住），
  追加一次 best-effort `V↑ + Ctrl↑` 再返回 False。
* helper 进程退出码：`0` 成功、`64` 用法错误（非 win32 或带参数）、`69` 注入失败。

---

## 6. Windows 目标应用纯文本兼容

**设置**：`plain_text_compat_enabled`（默认 False）+ `plain_text_target_apps`（绝对 `.exe` 路径元组）。
路径规范化 `normalize_windows_app_path`：strip 空白与双引号、拒绝空/含 `\0`/长度 > 32767、
`ntpath.normpath` 后必须有盘符、必须以 `\` 或 `/` 开头、必须以 `.exe` 结尾（casefold）；
列表版本按 `ntpath.normcase` 去重。

**启用条件**：Windows 且开关为真且目标列表非空，否则停止监听并清空活动目标。

**监听**：`SetWinEventHook(EVENT_SYSTEM_FOREGROUND=0x0003, 0x0003, None, cb, 0, 0,
WINEVENT_OUTOFCONTEXT|WINEVENT_SKIPOWNPROCESS)`，即**只订阅前台窗口变更**，不装键盘/鼠标钩子、不轮询。
回调中仅当 `event == EVENT_SYSTEM_FOREGROUND` 且 hwnd 非 0 才 emit。
`UnhookWinEvent` 失败被 suppress。启动失败（一次）→ `无法启动目标应用纯文本兼容监测`（只报一次）。

**匹配与触发（带 generation 防抖）**

1. `_plain_text_foreground_changed(hwnd)`：
   * 开关/目标列表为空 → `generation += 1`、清活动目标、返回。
   * `path = window_executable_path(hwnd)`（`OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION=0x1000)` +
     `QueryFullProcessImageNameW`，缓冲区 32768）→ 规范化 → `replace("/", "\\").casefold()`。
   * 与目标集合比较；不匹配 → 若此前有活动目标则 `generation += 1`，清空。
   * 与当前活动目标相同 → 直接返回（**同一目标每次进入只做一次转换**）。
   * 匹配 → `generation += 1` 并记为活动目标，`QTimer.singleShot(80, ...)`。
2. **80 ms 后复核**：
   * `generation` 必须未变；
   * 目标身份仍等于活动目标；
   * `foreground_window_id() == 捕获时的 hwnd`。
   任一不满足 → 放弃。
3. 调 `clipboard.request_plain_text_compatibility(cb)`。

**宿主行为（`normalize_clipboard_text`）**

* 参数：`request_id`（32 hex）+ 正 `sequence`，否则 `invalid_request`。
* `read_text(sequence)`：`OpenClipboard` 失败 → `clipboard_busy`；加锁后再比对 sequence，不符 →
  `clipboard_busy`（`clipboard sequence changed before text conversion: a -> b`）。
* **跳过条件**（全部在写之前判定，绝不改内容）：
  * 存在 `ClipSoon.InternalWrite` → 返回 `("", "internal", seq)`，结果 `ok=true, code="already_normalized"`；
  * 私有格式（含 `CanIncludeInClipboardHistory == 0`）→ `("", "private", seq)`，结果 `ok=false`；
  * 取不到文本 → `("", "unsupported", seq)`，结果 `ok=false`，
    错误说明 `private or non-text clipboard content was not converted`。
* 仅文本：把 `\r\n`、`\r` 统一为 `\n`，再整体转 `\r\n`，写成
  `CF_UNICODETEXT(UTF-16LE + \0\0)` + `ClipSoon.InternalWrite(request_id + \0)` 两个格式。
* `_commit_write(expected_sequence=stable_sequence)`：先查"当前是否已匹配本请求"（幂等短路）→
  再比对 `before_sequence != expected_sequence` → `source_changed`
  （`clipboard changed before plain-text conversion`）→ 分配 HGLOBAL → `OpenClipboard`（4 次重试）→
  再次比对 sequence → `EmptyClipboard` → 逐格式 `SetClipboardData` → 失败则 `EmptyClipboard` 回滚 →
  `CloseClipboard` → 校验 sequence 已前进、owner/marker/格式齐全 → `ignore_sequence` → `write_result ok`。
* **整条链路不发送 Ctrl+V**，不改变历史，不 mark_used。
* 成功只记 info 日志 `Normalized clipboard text for compatibility target: {path}`，失败记 debug 并静默
  （用户可见性为零）。

---

## 7. 设置项与副作用映射

设置文件：`<data_dir>/settings.json`，UTF-8、`json.dumps(indent=2, ensure_ascii=False)` + `\n`，
写 `*.tmp` 后 `os.replace`。读取时只接受已知字段，反序列化后一律 `validated()`；任何 `OSError/ValueError/
TypeError/JSONDecodeError` → 返回全部默认值。

| 字段 | 默认 | 取值域（validated） | 变化时的副作用 |
| --- | --- | --- | --- |
| `hotkey` | `double:ctrl`（Windows 迁移为 `combo:ctrl+shift+space`） | `valid_hotkey` 否则回退默认 | 需要重注册：Windows 重启热键宿主（含冲突回退链）；macOS 重建状态机（监听器不动）。改动经 180 ms 定时器合并后执行 |
| `double_tap_interval_ms` | 420 | 180–900 | **仅非 Windows** 触发热键重启；Windows 忽略（UI 隐藏） |
| `max_history_items` | 500 | 50–10000 | 立即 `repository.cleanup(...)` 并重载列表 |
| `retention_days` | 90 | 0–3650（0=永久） | 同上 |
| `paste_delay_ms` | 180 | 60–2000 | 仅在下次发送读取（激活后等待时长） |
| `image_batch_interval_ms` | 100 | 20–1000（非法回退 100） | 仅在下次图片批次读取 |
| `paste_after_selection` | True | bool | 无即时动作；发送时读取（False → 只复制） |
| `hide_on_deactivate` | True | bool | 无即时动作；Windows 面板监视器每 35 ms 读取 |
| `capture_enabled` | True | bool | 变化时 `clipboard.sync_cursor()`：丢弃 pending、推进序列（Windows 还 epoch+1 并重启宿主）；托盘"暂停记录"勾选状态、状态栏 `已暂停记录`/`正在记录` |
| `remember_selection` | False | bool | 面板隐藏时是否保存选择记忆（不触发额外动作） |
| `selection_memory_seconds` | 3 | 1–300 | 同上；UI 在 `remember_selection=False` 时禁用 |
| `launch_at_login` | False | bool | 立即 `LaunchAtLoginManager.set_enabled(...)`；失败 → 回滚该字段并以 `无法更新开机自启动：{exc}` 提示 |
| `panel_x` / `panel_y` | None | -100000–100000 或 None | 面板拖动结束（`position_changed`）时保存；与当前值相同则跳过 |
| `theme` | `frosted` | `light|dark|frosted` | `panel.apply_theme()`（纯 UI） |
| `plain_text_compat_enabled` | False | bool | `_sync_plain_text_compatibility()`：启动/停止 WinEvent 监听，并对当前前台立刻跑一次检查 |
| `plain_text_target_apps` | () | 规范化 + 去重的 `.exe` 列表 | 同上（任一变化都重新同步） |

保存流程（`_apply_settings`）：

1. 若 `launch_at_login` 变化 → 先尝试注册；失败则把该字段改回旧值（其余改动照常保存）。
2. `settings.update(**values)`；`OSError` → 状态栏 `无法保存设置：{exc}` 并让对话框回滚到旧值。
3. 成功 → 对话框回填 → `apply_theme` → 热键重启（按需）→ `capture_enabled` 变化同步游标 →
   纯文本兼容同步 → 历史容量/保留变化清理并重载 → 若第 1 步有提示则显示。

平台特定设置：`plain_text_*` 仅 Windows 在 UI 中暴露（其他平台即使文件里有值也不会生效，
`_sync_plain_text_compatibility` 首条判断就是 `is_windows()`）；Windows UI 隐藏"双击间隔"，
非 Windows UI 隐藏"剪贴板兼容"整节。

---

## 8. 后台任务

| 任务 | 触发 | 周期/阈值 | 行为 |
| --- | --- | --- | --- |
| 文件记录扫描 | 应用启动后立即、`show_panel` 时、定时 | `_FILE_HISTORY_SWEEP_INTERVAL_MS = 3000` | 守护线程 `ClipSoon-file-history-sweep` 调 `prune_missing_file_items()`；单飞（`_file_history_sweep_active`）；只删"definitively missing"且 revision CAS 命中的行；有删除时重载列表并提示 `已移除 {n} 条源文件不存在的记录`；异常只记 warning |
| 历史清理 | 每次采集成功后、设置变更时 | 立即 | `cleanup(max_items, retention_days)`：先按保留天数删非收藏过期项，再按容量保留（`allowed_non_favorites = max(0, max_items - favorite_count)`，按 `updated_at DESC`）；收藏项永不因容量被删 |
| 图片孤儿清理 | 仓库初始化（每次进程启动） | 一次性 | 删除 `images/` 下所有未被 `clips.image_name` 引用的 `*.png`，以及所有 `.*.tmp` |
| 图片单条清理 | 删除某条图片记录 | 即时 | 无其它行引用同一 `image_name` 才 unlink |
| Windows IPC 孤儿 | 启动/重启剪贴板宿主前 | 一次性 | 清理 6 类前缀文件（含临时 `.` 前缀），保留活跃 session |
| 日志 | 进程启动 | 轮转 1 000 000 B × 2 备份 | `<data_dir>/logs/clipsoon.log`，`%(asctime)s %(levelname)s %(name)s: %(message)s`，级别 INFO，仅文件 |
| 崩溃日志 | 进程启动 | 追加 | `faulthandler.enable(open('<data_dir>/logs/native-crash.log','a'), all_threads=True)`；未捕获异常写 critical 并转 `sys.__excepthook__` |
| 默认值 | — | — | `RotatingFileHandler(maxBytes=1_000_000, backupCount=2)`；`QThreadPool.waitForDone(3_000)` 在退出时 |

其它超时/阈值：热键存活检查 2 000 ms / 15 s 退避（非 Windows）；Windows 子进程 250 ms 健康检查、
4 s 启动握手、1.75 s 心跳、10 s 原生事务、120 s 落盘、350 ms 优雅退出；面板监视 35 ms；
状态栏文案 4 000 ms 后自动清除；设置对话框关闭后 35 ms 再次修复搜索焦点。

数据目录：`Path(os.environ.get("CLIPSOON_DATA_DIR") or platformdirs.user_data_path("ClipSoon", appauthor=False))`，
启动即 `mkdir(parents=True, exist_ok=True)`。

---

## 9. 开机自启

### 9.1 macOS

* 路径：`~/Library/LaunchAgents/com.clipsoon.app.plist`（`LaunchAtLoginManager._MACOS_LABEL = "com.clipsoon.app"`）。
* plist 内容（XML，`sort_keys=True`）：

```xml
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>Label</key><string>com.clipsoon.app</string>
    <key>ProgramArguments</key>
    <array><!-- command 元组逐项 --></array>
    <key>ProcessType</key><string>Interactive</string>
    <key>RunAtLoad</key><true/>
</dict>
</plist>
```

* 写入流程：`launch_agents.mkdir(parents=True, exist_ok=True)` → 写
  `<target>.plist.tmp` → `os.replace` → `finally` 删除残留 tmp。
* 关闭：`target.unlink(missing_ok=True)`（不调用 `launchctl`）。
* `command`：冻结 `(exe,)`；源码 `(python_executable, "-m", "clipsoon")`。

### 9.2 Windows

* 键：`HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run`，值名 **`ClipSoon`**，
  类型 `REG_SZ`，数据为 `subprocess.list2cmdline(command)`。
* 开启：`winreg.CreateKey` + `SetValueEx(..., 0, REG_SZ, ...)`。
* 关闭：`OpenKey(..., KEY_SET_VALUE)` + `DeleteValue`；`FileNotFoundError` 视为成功。
* `command`：Win32 且非冻结时，若同目录存在 `pythonw.exe` 则优先使用它；冻结 `(exe,)`，
  否则 `(python, "-m", "clipsoon")`。

### 9.3 结果与文案（共有）

* 成功：`已开启开机自启动` / `已关闭开机自启动`。
* 异常：`无法更新开机自启动：{exc}`（并记录 exception）。
* 不支持平台：`当前平台不支持开机自启动`。
* 启动时若 `launch_at_login=True` 会重新执行一次 `set_enabled(True)`（幂等修复），失败走 `_notify_error`。

---

## 10. 单实例、托盘、面板显示/隐藏与位置

### 10.1 单实例

* `QLockFile(<data_dir>/ClipSoon.lock)`，`setStaleLockTime(0)`，`tryLock(50)` 失败 → 记 warning
  `Another ClipSoon instance is already running` 并 `return 2`（不弹窗、不进托盘）。
* Qt 应用标志：`setQuitOnLastWindowClosed(False)`；`applicationName/OrganizationName = "ClipSoon"`。
* Windows 子进程分派发生在 QApplication 与单实例锁之前（`launcher.py` 识别 `--windows-helper`），
  不会递归启动完整应用。

### 10.2 托盘

* 图标：64×64 透明底，圆角矩形填充主题 accent 色，白色 5 px 圆头线段画三条横线（长度递减）。
* tooltip：`ClipSoon`。
* 菜单项顺序：`显示窗口` / `暂停记录`（checkable）/ `设置…` / 分隔线 / `退出`。
* `显示窗口` → `show_panel()`；`暂停记录` toggled → `_toggle_capture(paused)`；`设置…` → `show_settings()`；
  `退出` → `qt_app.quit()`。
* 托盘激活（`Trigger` 或 `DoubleClick`）→ `toggle_panel()`。
* 托盘不可用时（`QSystemTrayIcon.isSystemTrayAvailable()` 为假）不显示，但面板/热键照常工作。

### 10.3 面板显示 / 隐藏与焦点策略

`toggle_panel(context)`：

* 若面板可见且（非 Windows 或 面板正是前台窗口）→ `hide_panel()`。
* 否则 `show_panel(context)`。

`show_panel` 顺序：文件扫描 → `set_native_deactivation_managed(windows)` → 权限恢复则清辅助功能警告 →
捕获目标 → `panel.show_panel()`（返回耗时，>100 ms 记 warning `Hotkey-to-visible budget exceeded`）→
Windows 额外：`_panel_show_generation += 1`、`_panel_guard.arm(...)`、启动 35 ms 面板监视器、
`QTimer.singleShot(0, _activate_windows_panel)`。

`_activate_windows_panel(attempt, generation)`：generation/可见性校验 → 若前台已是面板或
`request_window_activation(panel_hwnd)` 成功 → 标记 `saw_panel_foreground`、`activateWindow()`、
`search.setFocus()`；否则按 `(45, 120)` ms 重试两次。

`hide_panel()`：不可见则直接返回；先 `_prepare_selection_for_hide()`（按 `remember_selection` 捕获或清除
选择记忆）再 `hide()`。

**Windows 失焦自动隐藏**（`_WindowsPanelGuard`，35 ms 轮询）：

* 若 `hide_on_deactivate == False`、存在模态窗口/弹出窗口、或面板 `is_kept_open()`（设置对话框打开期间）
  → 只同步鼠标状态，不隐藏。
* `should_hide(foreground, primary_down, cursor_inside)`：
  1. 前台是面板 → `saw_panel_foreground = True`，不隐藏。
  2. 本次新出现左键按下且光标在面板外 → 隐藏（应对首次呼出后点击别处）。
  3. 曾经见过面板成为前台 → 只要前台非空且不是面板 → 隐藏。
  4. 否则后备：初始前台非空且当前前台非空且与初始前台不同 → 隐藏。
* 鼠标状态：`GetAsyncKeyState(0x01) & 0x8001`（高位当前状态，低位捕获两次轮询之间的短点击）。
* 触发隐藏后停止监视计时器。

**焦点**：面板显示后 `activateWindow()` + `search.setFocus(ActiveWindowFocusReason)`；
设置对话框关闭后 `_restore_panel_search_focus()` 立即执行一次，并在 35 ms 后再执行一次
（对抗 Windows `QDialog.exec()` 把焦点还给已关闭子控件的平台行为）。设置对话框打开期间
`keep_open(True)` + `set_settings_interaction_blocked(True)` 阻止面板输入与自动隐藏。

### 10.4 面板位置记忆与多显示器约束

* 尺寸（`_ui_metrics`）：macOS `min 720×500 / max 920×630`，宽高比 `0.68 / 0.66`；
  Windows `min 620×420 / max 840×560`，比 `0.60 / 0.58`。即 `w = clamp(screen_w*ratio, min, max)`，
  `h = clamp(screen_h*ratio, min, max)`。
* 目标屏幕选择：有保存坐标且该坐标落在某屏幕 → 该屏幕；否则光标所在屏幕；否则主屏。
* 默认位置（无记忆）：`x = left + (width - w)/2`，`y = top + max(34, height*0.13)`。
* 位置约束 `_bounded_position`：`x ∈ [left, max(left, right - w + 1)]`，
  `y ∈ [top, max(top, bottom - h + 1)]`（相对 `availableGeometry`，即排除菜单栏/任务栏）。
* 拖动：左键在非交互区按下开始拖动（`ClosedHandCursor`），移动时按当前屏幕可用几何约束，
  释放时若位置变化则 `position_changed.emit(x, y)` → `settings.update(panel_x=..., panel_y=...)`
  （值未变不写盘）。
* 显示器拔插后：保存坐标可能不再属于任何屏幕 → 自动回落到光标/主屏并重新居中，
  **不会**出现在屏幕外（因为每次都重新计算尺寸并按可用几何约束）。

---

## 11. 错误与降级文案（用户可见中文）

### 11.1 剪贴板

| 文案 | 场景 |
| --- | --- |
| `剪贴板记录失败：{error}` | 采集重试耗尽 / Windows manifest 落库失败 |
| `系统剪贴板暂时不可用` | 上述 error 缺省值（`mimeData` 为 None） |
| `剪贴板记录失败：{message 或 无法读取当前内容}` | Windows 采集错误放弃重试 |
| `图片记录失败：{exc}` | 图片异步落库失败（`_ImageStoreTask`；`{exc}` 可能是 `图片无法转换为 PNG`） |
| `剪贴板宿主返回了无效数据` | Windows 宿主协议字段非法 |
| `剪贴板清单大小不合法` / `剪贴板清单格式不合法` / `剪贴板清单序号不匹配` / `剪贴板清单类型不匹配` / `剪贴板文本为空` / `剪贴板文件列表不合法` / `不支持的剪贴板清单类型：{kind}` / `剪贴板临时文件名不合法` / `剪贴板临时文件路径不合法` / `剪贴板图片大小不合法` / `剪贴板图片无法解码` / `剪贴板图片尺寸不匹配` / `剪贴板图片无法转换为 PNG` | 主进程 manifest 校验失败（会追加到 `剪贴板记录失败：` 之后） |
| `剪贴板文本为空` / `剪贴板文件列表为空` / `剪贴板 PNG 数据不合法` / `剪贴板 PNG 无法解码` / `剪贴板写入清单大小不合法` / `Windows 剪贴板请求标识不合法` | 写剪贴板前的清单构造失败 |
| `图片尺寸超出 Windows 剪贴板限制` / `图片像素缓冲区不完整` | DIB 构造失败 |
| `无法写入系统剪贴板` / `无法写入系统剪贴板：{error}` | 写入失败 |
| `剪贴板内容已变化` / `无法验证剪贴板内容` / `剪贴板验证失败，已取消自动粘贴[：{error}]` | verify 失败 |
| `Windows 剪贴板宿主不可用` / `Windows 剪贴板写入确认超时` / `Windows 剪贴板验证超时` / `Windows 剪贴板宿主在写入期间中断` / `Windows 剪贴板宿主在验证期间中断` / `Windows 剪贴板宿主已停止` | Windows 宿主异常 |
| `无法准备剪贴板内容：{error 或 无效的写入清单}` / `无法发送 Windows 剪贴板写入请求` / `无法发送纯文本兼容请求` / `无法重试剪贴板验证` / `无法发送剪贴板验证请求` / `剪贴板验证请求已在处理中` | IPC 发送失败 |
| `剪贴板重写失败，已取消自动粘贴[：{error}]` | 唯一一次重写失败 |

### 11.2 发送

| 文案 | 场景 |
| --- | --- |
| `已有发送任务正在进行，请稍候` | 并发发送 |
| `一次批量发送只支持同一类型；请分别选择文本、图片或文件` | 混合类型 |
| `一次最多批量发送 20 张图片` | 图片批次超限 |
| `未找到原目标窗口，无法批量发送图片` | 图片批次无目标 |
| `批量发送图片需要开启“选择后自动粘贴”` | 图片批次未启用自动粘贴 |
| `原文件仍在验证，请稍后重试` / `后台文件验证繁忙，请稍后重试` | 文件验证并发控制 |
| `原文件验证超时，请重试` / `批量文件验证超时，请重试` / `原文件已不存在，已从历史移除` / `原文件已不存在，已停止批量发送` / `无法确认原文件` / `无法确认原文件：{exc}` / `无法验证原文件：{error}` / `无法验证批量文件：{error}` / `文件记录持续变化，请稍后重试` / `批量文件列表为空` / `一次最多批量发送 1000 个文件或目录` | 文件批次 |
| `已复制，但无法恢复目标窗口` / `已复制，但目标窗口未激活` / `已复制，但自动粘贴失败` / `已复制，但无法更新历史使用次数：{exc}` | 降级为已复制 |
| `已复制到剪贴板` / `已触发粘贴` / `已发送` | 成功或仅复制 |
| `已触发 {k}/{N} 张图片粘贴` / `已触发 {k}/{N} 张图片粘贴；{原因}` / `已触发 0/{N} 张图片粘贴；第 1 张图片发送失败：{原因}` | 图片批次结果 |
| `剪贴板已变化，已停止图片批次[：{error}]` / `剪贴板已变化，已停止后续图片[：{error}]` / `目标窗口已变化，已停止后续图片` / `图片批量发送超时，已停止后续图片` | 图片批次中止 |
| `已合并复制 {n} 条文件记录（{m} 个文件或目录）` / `已触发 1 次文件粘贴（{n} 条记录，共 {m} 个文件或目录）` / `{n} 条文件记录批量发送失败：{原因}` | 文件批次结果 |
| `已合并复制 {n} 项` / `已合并发送 {n} 项` / `已触发 1 次粘贴（{n} 项）` / `{n} 项合并发送失败：{原因}` | 多文本结果 |

### 11.3 热键与权限

| 文案 | 场景 |
| --- | --- |
| `需要在系统设置中授予 ClipSoon 辅助功能权限` | macOS 监听器未受信任（同时把面板状态换成链接式警告 `需要授予 ClipSoon 辅助功能权限 · <a href="accessibility">打开系统设置</a>`） |
| `全局快捷键不可用：{exc}` | 监听器启动异常 |
| `已打开辅助功能设置；请启用 ClipSoon 后返回` | 用户点击打开权限设置成功 |
| `当前平台不需要 macOS 辅助功能权限` | 非 macOS 请求权限 |
| `Windows 已停用不可靠的双修饰键监听，当前使用 Ctrl+Shift+Space；可在设置中修改组合键。` | Windows 上配置为 `double:*` |
| `Windows 呼出快捷键已更新为 Ctrl+Shift+Space；可在设置中修改为其他组合键。` | 首次启动热键迁移 |
| `无法注册全局快捷键：{exc}` | RegisterHotKey 失败 |
| `Windows 仅支持由系统注册的组合快捷键，不支持：{hotkey}` | 传给宿主的不是 combo |
| `正在等待旧的 ClipSoon 热键宿主退出` | `already_active` 互斥 |
| `{失败原因}；已恢复上一个快捷键[；但无法保存恢复结果：{exc}]` / `{失败原因}；已改用 Ctrl+Shift+Space[；但无法保存替代配置：{exc}]` | 冲突回退 |
| `Windows 热键宿主启动失败：{exc}` / `Windows {role} 宿主无法启动` / `Windows {role} 宿主协议数据过大` / `Windows {role} 宿主协议消息过大` / `Windows {role} 宿主发生错误` | 子进程故障 |
| `快捷键无效` + `Windows 不支持该全局组合键：{exc}` / `组合键必须包含 Ctrl/Shift/Alt/Command 和一个普通键。` | 设置对话框校验 |

### 11.4 其它

| 文案 | 场景 |
| --- | --- |
| `无法保存设置：{exc}` | settings.json 写失败 |
| `无法打开数据目录` | reveal 失败 |
| `已清空 {n} 条非收藏历史` / `已清空 {n} 条{收藏|文本|截图|文件}历史` / `已删除 {n} 条` / `已收藏 {n} 条` / `已取消收藏 {n} 条` / `已记录：{item.title}` / `已移除 {n} 条源文件不存在的记录` / `正在记录` / `已暂停记录` | 常规状态栏 |
| `无法启动目标应用纯文本兼容监测` | Windows 前台监听启动失败（只报一次） |
| `已开启开机自启动` / `已关闭开机自启动` / `无法更新开机自启动：{exc}` / `当前平台不支持开机自启动` | 自启 |
| `图片无法转换为 PNG` | QImage 存 PNG 失败 |

托盘气泡：发送失败/预检拒绝 → 标题 `ClipSoon`，Warning，3 000 ms；热键/权限 → 标题
`ClipSoon 需要权限` 或 `ClipSoon 快捷键不可用`，6 000 ms；热键回退 → `ClipSoon 快捷键已恢复` /
`ClipSoon 快捷键已切换`，6 000 ms。

---

## 12. 常量总表（便于逐项转写为 Rust 常量）

```text
# 采集（跨平台）
CLIPBOARD_SETTLE_MS                    = 70
CLIPBOARD_RETRY_DELAYS_MS              = (90, 180)
MAC_POLL_INTERVAL_MS                   = 220
SECRET_MARKERS                         = concealed | transient |
                                         excludeclipboardcontentfrommonitorprocessing |
                                         canincludeinclipboardhistory | org.nspasteboard.promised
CLIPSOON_REQUEST_MIME                  = "application/x-clipsoon-request-id"

# 热键
DEFAULT_HOTKEY_MAC                     = "double:ctrl"
WINDOWS_DEFAULT_HOTKEY                 = "combo:ctrl+shift+space"
DEFAULT_DOUBLE_TAP_MS                  = 420     # 180..900
MACHINE_INTERVAL_S                     = clamp(ms/1000, 0.18, 0.9)
STALE_KEY_S                            = max(1.0, interval*2)
HOTKEY_HEALTH_INTERVAL_MS               = 2000
HOTKEY_RESTART_BACKOFF_S               = 15.0
HOTKEY_RESTART_DEBOUNCE_MS              = 180
MOD_NOREPEAT                            = 0x4000
REGISTERED_HOTKEY_ID                    = 1
HEARTBEAT_TIMER_ID (hotkey)             = 0xC501
HOTKEY_MUTEX_NAME                       = r"Local\ClipSoon.GlobalHotkeyHost"
HOTKEY_HEARTBEAT_INTERVAL_MS            = 500

# 发送
ACTIVATE_DELAY_MS                       = 35
PASTE_DELAY_MS                          = 180     # 60..2000
WINDOWS_FOCUS_RETRY_DELAYS_MS           = (40, 80, 120)
FILE_VALIDATION_TIMEOUT_MS              = 3000
FILE_BATCH_VALIDATION_DEADLINE_MS       = 10000
MAX_CONCURRENT_FILE_VALIDATIONS         = 2
MAX_FILE_BATCH_PATHS                    = 1000
IMAGE_BATCH_DEADLINE_MS                 = 60000
MAX_IMAGE_BATCH_ITEMS                   = 20
IMAGE_BATCH_INTERVAL_MS                 = 100     # 20..1000
BATCH_VALIDATION_MAX_RESTARTS           = 3       # >3 即失败
WINDOWS_WRITE_DEADLINE_MS               = 22000
WINDOWS_VERIFY_DEADLINE_MS              = 5000
WINDOWS_MAX_WRITE_ATTEMPTS              = 2
FOCUS_HELPER_TIMEOUT_SECONDS            = 1.5
PASTE_HELPER_TIMEOUT_SECONDS            = 1.5

# Windows 剪贴板宿主
MAX_IMAGE_BYTES                         = 256 MiB
MAX_MANIFEST_BYTES                      = 64 MiB
MAX_FILE_COUNT                          = 10000
MAX_FILE_PATH_CHARS                     = 32767
SETTLE_INTERVAL_MS                      = 70
INITIAL_RETRY_INTERVAL_MS               = 80
MAX_RETRY_INTERVAL_MS                   = 1000
HEARTBEAT_INTERVAL_MS (clipboard)       = 500
MAX_MATERIALIZATION_SECONDS             = 120
WRITE_OPEN_RETRY_DELAYS_SECONDS         = (0, 0.005, 0.015, 0.03)
IDENTITY_VERIFY_ATTEMPTS                = 4
WINDOWS_BITMAP_PIXEL_MAX_BYTES          = 128 MiB
INTERNAL_WRITE_FORMAT                   = "ClipSoon.InternalWrite"

# 子进程监督
HEALTH_CHECK_INTERVAL_MS                = 250
STARTUP_TIMEOUT_SECONDS                 = 4.0
HEARTBEAT_TIMEOUT_SECONDS               = 1.75
CLIPBOARD_NATIVE_OPERATION_TIMEOUT_S    = 10.0
CLIPBOARD_MATERIALIZATION_TIMEOUT_S     = 120.0
STABLE_UPTIME_SECONDS                   = 10.0
MAX_PROTOCOL_BUFFER_BYTES               = 1048576
RESTART_BACKOFF_MS                      = min(5000, 125 * 2**n)

# 应用
PANEL_WATCH_INTERVAL_MS                 = 35
FILE_HISTORY_SWEEP_INTERVAL_MS          = 3000
STATUS_TIMEOUT_MS                       = 4000
LOG_MAX_BYTES / LOG_BACKUPS             = 1000000 / 2
SINGLE_INSTANCE_LOCK                    = "<data>/ClipSoon.lock" (staleLockTime=0, tryLock 50ms)
```

---

## 13. 重写时必须保留的行为约定（检查清单）

1. **任何失败都不得清掉已写入的剪贴板内容**；最差只提示"已复制…"。
2. **写剪贴板与读剪贴板必须互斥且有 ACK**：写入返回 `(request_id, kind, sequence)`，粘贴前必须用
   sequence + 私有 marker 双重校验；Windows 还要求 owner 与会话标识。
3. **自身写入绝不回采**：macOS 靠标记 MIME + 抑制 sequence，Windows 靠 `ClipSoon.InternalWrite` +
   `ignore_sequence`。
4. **隐私/排除格式一律静默跳过**，不得提示用户"已忽略密码"之类信息。
5. **批量发送是单一事务**：期间设置快照不变，失败即整批终止（图片是"已成功 k 张后中止"），
   不允许部分成功却继续粘贴后续项。
6. **文件聚合必须走 revision CAS + 最终路径复核**，且必须容忍断开的网络卷/移动盘（不误删历史）。
7. **Windows 不得在主 UI 线程调用 `OpenClipboard`/`AttachThreadInput`/`SendInput` 之外的阻塞原生调用**；
   焦点与粘贴各用一次性进程兜底。
8. **`SW_RESTORE` 只用于真正最小化的窗口**，不得改变最大化/普通状态。
9. **粘贴注入前必须重新确认前台仍是目标**（macOS 比对 frontmost PID，Windows 比对 foreground hwnd
   且校验焦点 HWND 归属）。
10. **热键冲突必须可恢复**：先回滚到上一个已确认配置，再退到默认组合键，最后才报错；不得循环重启。
11. **主机必须能感知子进程死掉**（4 s 握手 / 1.75 s 心跳 / 10 s 原生事务 / 120 s 落盘），
    并按 125 ms 起、5 s 封顶的指数退避重建。
12. **所有用户可见文案为中文**，且与本文 §11 的字符串逐字一致（这是既有测试与验收的比对基线）。

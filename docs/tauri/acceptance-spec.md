# ClipSoon Tauri 2 重写行为验收清单

> 来源：`tests/test_core.py`、`tests/test_ui.py`、`tests/test_system.py`、`tests/test_app.py`、`tests/test_launcher.py`、`tests/test_release.py`、`tests/test_windows_*.py`（共 12,318 行）。
> 目的：把旧版 Python + PySide6 的可观察行为固化为**与实现无关的验收契约**，用于 Rust + TypeScript/React 重写版的逐条验收。
> 原则：**只约束可观察行为、数值契约和副作用顺序**；不要求照抄 Qt 类名、信号名或 QSS 字符串，但凡是本清单给出数值/文案/顺序的，必须一致。测试文件路径以 `core / ui / system / app / launcher / release / win-hotkey / win-focus / win-paste / win-workers / win-clipboard` 简写引用。

---

## 0. 使用说明

### 0.1 编号与验收层级

| 前缀 | 模块 | 主要旧测试文件 |
| --- | --- | --- |
| `CORE-` | 数据模型、设置持久化 | `test_core.py`、`test_app.py` |
| `SEARCH-` | 搜索、评分、排序 | `test_core.py` |
| `REPO-` | 仓储、去重、删除、清理 | `test_core.py` |
| `FILE-` | 文件失效判定与后台清理 | `test_core.py`、`test_app.py` |
| `PANEL-` | 主面板 UI 行为 | `test_ui.py`、`test_app.py` |
| `SET-` | 设置窗口 | `test_ui.py`、`test_app.py` |
| `THEME-` | 主题 token 与像素断言 | `test_ui.py` |
| `SEND-` | 发送链路（单条/多选/批量/失败） | `test_system.py`、`test_app.py` |
| `HOT-` | 全局快捷键与面板快捷键 | `test_system.py`、`test_ui.py`、`win-hotkey` |
| `PLAT-` | 平台策略、Windows 宿主、权限、启动项 | `test_system.py`、`test_app.py`、`win-*` |
| `REL-` | 发布、打包、启动器 | `test_release.py`、`test_launcher.py` |

验收层级：

- **L1 纯逻辑**：可在 Rust 单元测试或前端纯函数测试中直接复现，不启动窗口。
- **L2 UI 集成**：需要真实 WebView/窗口与事件循环；旧版用 pytest-qt，重写版用 Playwright（或 Tauri 驱动的端到端测试）。
- **L3 原生平台**：必须调用真实 Win32 / macOS API 或可在 CI 中以 mock syscall 层验证；像素级断言需真实渲染后端。
- **L4 真机/打包**：必须真机（Windows 10/11、macOS 13+）与真实目标应用（记事本、WeLink 等）确认。

每条条目的格式为：**行为 → 期望结果；边界：……**。方括号内为旧测试引用与层级。

### 0.2 必须保住的“数值总表”（先看这张表）

| 项 | 值 | 出处 |
| --- | --- | --- |
| 版本号 | `1.1.12` | `release` |
| 默认主题 | `frosted`（磨砂） | `core` |
| 双击修饰键默认窗口 | `420 ms` | `core` |
| 双击间隔可调范围 | `180–900 ms` | `core` |
| 历史上限默认/范围 | `500` / `50–10 000` | `core` |
| 保留天数默认/范围 | `90` / `0–3 650`（0=不限） | `core` |
| 粘贴延迟默认/范围 | `180 ms` / `60–2 000 ms` | `core` |
| 图片批量间隔默认/范围 | `100 ms` / `20–1 000 ms` | `core` |
| 状态记忆默认/范围 | 关闭；`3 s` / `1–300 s` | `core` |
| 面板坐标范围 | `-100 000…100 000`，非数字→`null` | `core` |
| 面板最小/初始/最大尺寸（mac） | `720×500` / `900×610` / `920×630` | `ui` |
| 面板最小/初始/最大尺寸（Win） | `620×420` / `780×520` / `840×560` | `ui` |
| 设置窗口宽（mac / Win） | `580 px` / `520 px` | `ui` |
| 列表行高 / 缩略图（mac） | `38 px` / `26×26 px` | `ui` |
| 列表行高 / 缩略图（Win） | `38 px` / `26×26 px` | `ui` |
| 主圆角 / 设置窗口圆角 | `18 px` / `16 px` | `ui` |
| 搜索图标尺寸（mac / Win） | `22 px` / `22 px` | `ui` |
| 滚动条宽 | `12 px`，轨道全透明 | `ui` |
| 缩略图 LRU 预算 | `32 MiB`，仅存最终 pixmap | `ui` |
| 大图 LRU | `64 MiB`，最多 `12` 项，按 `64 px` 分桶 | `ui` |
| 图片查看器 LRU / 解码上限 | `128 MiB` / `3` 项；解码上限 `128 MiB` | `ui` |
| 文件记录 revision 检查 | `(id, kind, revision)` CAS | `core` |
| 文件验证单条超时 | `3 s` | `system` |
| 文件批量验证总预算 | `10 s` | `system` |
| 文件验证并发上限 | `2` | `system` |
| 文件批量路径上限 | `1 000`（去重后）；`1 001` 拒绝 | `system` |
| 图片批量上限 | `20` 张；`21` 拒绝 | `system` |
| 图片批次总预算 | `60 s` | `system` |
| Windows 写入尝试上限 | `2`（首发 + 1 次重放） | `system` |
| Windows 焦点 helper 超时 | `1.5 s` | `system` |
| Windows 焦点重建重试 | `40/80/120 ms`，合计 `240 ms` | `system` |
| Windows 原生剪贴板硬超时 | `10 s` | `win-workers` |
| 剪贴板转换落盘超时 | `120 s` | `win-workers` |
| Windows 采集初始延迟 | `70 ms`；繁忙重试 `80→160→320 ms` | `win-clipboard` |
| macOS/Linux 采集读取重试 | `90 ms → 180 ms`（最多 3 次读取） | `system` |
| 文件历史后台扫描 | 启动 + 每 `3 s` + 每次面板显示 | `app` |
| 面板外部点击轮询 | `35 ms` | `app` |
| 状态消息自动清除 | `≈4 000 ms` | `ui` |
| 图片原生格式上限 | 32-bit 像素总量 `≤128 MiB` | 规格 + `win-clipboard` |

---

## 1. 核心数据模型与设置

### 1.1 ClipItem 展示派生

- 文本标题取首个非空行并去首尾空白 → “Hello world”；边界：文本含前导 `\n` 时不得把空行当标题 [`CORE-01`, core:test_clip_item_presentations_and_bytes，L1]
- 多文件标题 → `a.txt 及另外 1 个文件`；单文件标题为文件名；空文件列表标题 → `文件`；边界：路径分隔符按各平台解析，文件名取 basename [`CORE-02`, L1]
- 图片标题 → 含 `640 × 480`；图片详情 → 含 `1.5 KB`；空尺寸图片详情 → `PNG 图片` [`CORE-03`, L1]
- `format_bytes`：`0 → "0 B"`，`2 MiB → "2.0 MB"`，`3 GiB → "3.0 GB"`；边界：使用 1024 进制、保留一位小数 [`CORE-04`, L1]
- 文本检索字段为文本原文；文件检索字段为所有路径以空格连接；图片检索字段为合成串 `图片 image {w}x{h}`；`source_app` 始终作为第二检索字段；边界：合成串必须让 `image` 与 `图片` 都能命中 [`CORE-05`, L1]
- 收藏切换返回新对象/新状态且不改变 `updated_at` 与列表排序 [`CORE-06`, L1]

### 1.2 设置默认值与校验（clamp）

| 字段 | 默认 | 校验/范围 | 非法输入行为 |
| --- | --- | --- | --- |
| `hotkey` | `double:ctrl` | 见 1.3 | 回退 `double:ctrl` |
| `double_tap_interval_ms` | `420` | `180–900` | 非数字→`180`（下限） |
| `max_history_items` | `500` | `50–10 000` | 非数字→`50`；`1→50` |
| `retention_days` | `90` | `0–3 650` | 非数字→`0` |
| `paste_delay_ms` | `180` | `60–2 000` | 非数字→`60`；`9 999→2 000` |
| `image_batch_interval_ms` | `100` | `20–1 000` | 非数字→`100`；`0→20` |
| `paste_after_selection` | `true` | 布尔化 | 任意真值→`true` |
| `hide_on_deactivate` | `true` | 布尔化 | — |
| `capture_enabled` | `true` | 布尔化 | — |
| `remember_selection` | `false` | 布尔化 | — |
| `selection_memory_seconds` | `3` | `1–300` | 非数字→`1`；`999→300` |
| `launch_at_login` | `false` | 布尔化 | — |
| `panel_x` / `panel_y` | `null` | `-100 000…100 000` | 非数字→`null`；`200 000→100 000` |
| `theme` | `frosted` | `light`/`dark`/`frosted` | 其他值→`frosted` |
| `plain_text_compat_enabled` | `false` | 布尔化 | — |
| `plain_text_target_apps` | `()` | 见 1.4 | 非法项被丢弃 |

- 一次性更新 `hotkey/max_history/paste_delay/image_batch/remember/memory/launch/panel/plain_text` → 逐项 clamp 后整体持久化，订阅者只收到 1 次新值 [`CORE-07`, core:test_settings_round_trip_validation_and_observation，L1]
- 更新时夹带未知键（如已删除的 `neon_border_enabled`）→ 被忽略且不写回磁盘；边界：旧 JSON 中存在该键时加载也不得报错或复活该字段 [`CORE-08`, core:test_removed_neon_border_setting_is_ignored_from_legacy_json_and_updates，L1]
- 旧主题值 `liquid_glass` / `system` → 一律迁移为 `frosted`；`dark`/`light` 保留 [`CORE-09`, core:test_frosted_material_theme_is_the_default_and_legacy_themes_migrate，L1]
- 设置文件为数组、坏 JSON、`null`、字符串 → 全量回退默认 `AppSettings()`，不得抛异常 [`CORE-10`, core:test_corrupt_or_wrong_shape_settings_fall_back，L1]
- 保存必须原子：先写 `.tmp` 再 rename，UTF-8、缩进 2、末尾换行；边界：写入失败时内存值也不得替换为未持久化值（应用层反馈“无法保存设置：{err}”） [`CORE-11`, L1]
- 订阅/退订：`subscribe` 后每次 `update` 推送 1 次；退订后不再推送；边界：重复退订无副作用 [`CORE-12`, L1]

### 1.3 快捷键字符串语法

- `double:` 后缀只允许 `ctrl`/`shift`/`alt`/`meta` → `double:ctrl`、`double:shift` 合法；`double:space` 非法 [`CORE-13`, core:test_hotkey_validation，L1]
- `combo:` 必须同时含 ≥1 个修饰键与 ≥1 个普通键 → `combo:ctrl+shift+v` 合法，`combo:v`、`no-prefix` 非法 [`CORE-14`, L1]
- Windows 只接受 `RegisterHotKey` 可解析的组合键；`combo:ctrl+print` 非法，`combo:ctrl+,` 合法；旧 `double:*` 在 Windows 装配时迁移为 `combo:ctrl+shift+space` [`CORE-15`, ui:test_windows_rejects_custom_keys_not_supported_by_register_hotkey，L1]
- Windows 迁移只改 `hotkey`，必须保留 `double_tap_interval_ms` 等其余设置原值（例：650 保留） [`CORE-16`, app:test_windows_application_migrates_and_persists_invalid_hotkey，L1]

### 1.4 Windows 纯文本兼容目标路径规范化

- 输入字符串先去空白与包裹引号；空串、含 `\0`、长度 `>32 767` → 丢弃 [`CORE-17`, L1]
- 使用 **Windows 路径语义**（`ntpath`）规范化：必须含盘符、根相对 tail、且扩展名 casefold 后为 `.exe`，否则丢弃（`relative.exe` 丢弃） [`CORE-18`, core:test_plain_text_compatibility_defaults_off_and_rejects_invalid_targets，L1]
- 案例：`C:/Tools/Remote.exe` 与 `c:\tools\REMOTE.EXE` → 大小写不敏感去重，只保留首项 `C:\Tools\Remote.exe`；非字符串项（`9`）丢弃 [`CORE-19`, L1]
- 默认关闭且目标列表为空；旧 JSON 中 `true` + 非法目标 → 开关保留、列表只留合法项 [`CORE-20`, L1]

---

## 2. 搜索与排序

### 2.1 归一化与匹配契约

- 归一化 = Unicode **NFKC + casefold**；`normalize("  ＡｂＣ  ") == "  abc  "`（全角→半角、大小写折叠、**不裁剪空格**） [`SEARCH-01`, core:test_search_unicode_filter_browse_and_stable_tie_break，L1]
- 非空查询：查询的每个字符必须**按顺序**出现在**同一个检索字段**内，允许不连续；跨字段拼凑不算命中 [`SEARCH-02`, core:test_search_source_app_and_ordered_match_rejection，L1]
- 查询含空格时按字面匹配：`score_text("a  b", "a b") is None`（双空格不折叠） [`SEARCH-03`, L1]
- 乱序排除：`score_text("abc", "acb") is None`；完全不相关查询返回空列表 [`SEARCH-04`, L1]
- 空查询：**不重新排序**，严格保留调用方传入顺序（仓储按 `updated_at DESC, created_at DESC, id DESC` 提供）；`now` 参数不参与排序 [`SEARCH-05`, core:test_search_unicode_filter_browse_and_stable_tie_break，L1]
- 类型过滤 `kind`、收藏过滤 `favorites_only`、`limit` 在评分前/后应用且互不干扰；`limit=1` 只返回 1 条 [`SEARCH-06`, L1]

### 2.2 精确评分公式（必须逐位复现）

```text
EXACT_SCORE       = 1_000_000
LENGTH_WEIGHT     = 5_000
CONTINUITY_WEIGHT = 3_500
COMPACTNESS_WEIGHT= 1_500

若 query == content（归一化后完全相等）:
    score = 1_000_000

否则，在所有“有序匹配路径”中取综合分最高者:
    length_ratio = len(query) / len(content)
    continuity   = adjacent_pairs / (len(query) - 1)      # len(query)==1 时取 1.0
    compactness  = len(query) / span                      # span = 首末命中位置之差 + 1
    score = 5000*length_ratio + 3500*continuity + 1500*compactness
```

- 路径选择必须是**全局最优**，不能用前向/后向贪心：`score_text("abab", "abbaab")` 的唯一最优路径为下标 `0,1,4,5`，期望值 `5000*(4/6) + 3500*(2/3) + 1500*(4/6) = 6666.666…`（允许 `1e-9` 误差） [`SEARCH-07`, core:test_search_chooses_globally_best_continuity_alignment，L1]
- 完全相等 → `1_000_000`，必须高于任何其他组合 [`SEARCH-08`, L1]
- 长度优先：`score_text("abc","abc") > score_text("abc","xabcx") > score_text("abc","prefix abc long suffix")`；参考值 `1e6`、`8000`、约 `5682` [`SEARCH-09`, L1]
- 连续性优先：`score_text("abc","a-b-c") > score_text("abc","a--b--c")`；参考值 `8000`、`7142.86` [`SEARCH-10`, L1]
- 首项固定排序案例：查询 `invoice 2026`，条目 `invoice 2026`（精确）、`invoice 2026 final notes`（前缀）、`archive invoice 2026 paid`（子串）、`i_n_v_o_i_c_e 2_0_2_6`（离散子序列）、`meeting notes`（不匹配） → 结果顺序恰为前四者，噪声项排除 [`SEARCH-11`, core:test_search_contract_exact_prefix_substring_subsequence_and_rejection，L1]
- 短条目高于长条目、连续命中高于离散命中、离散项仍可能入选（只要有序命中） [`SEARCH-12`, L1]

### 2.3 排序决胜与字段

- 排序键固定为 `(score, updated_at, created_at, id)` 全部**降序**；得分相同才看新近度，再同则 `created_at`，再同则 `id` 字典序降序 [`SEARCH-13`, search.py，L1]
- 搜索得分**不得**混入新近度、使用频率、收藏加成；收藏只影响“收藏”Tab/筛选，不影响“全部”排序 [`SEARCH-14`, L1]
- `source_app` 可被搜索：`Visual Studio Code` 条目对查询 `visual studio` 命中且排第一 [`SEARCH-15`, L1]
- 图片条目可被 `image` / `图片` 命中；文件条目可被路径片段命中 [`SEARCH-16`, L1]
- 性能基线：500 条、查询集 `i/in/inv/invoice/invoice 42` × 4 轮，`limit=500`，p95 `< 50 ms`；边界：该指标在 Rust 版应换算为同等数据量下的 p95 目标，不得引入阻塞 IO [`SEARCH-17`, L1]

---

## 3. 仓储、去重与生命周期

### 3.1 内容哈希与去重（唯一索引）

| 类型 | 哈希输入 | 前缀 | 备注 |
| --- | --- | --- | --- |
| 文本 | UTF-8 原文（不裁剪、不换行归一） | `text:` | `Text\n` 与 `text\n` 是两条 |
| 文件 | 绝对路径序列的 **紧凑 JSON**，每项 `normcase(normpath(abspath(expanduser(path))))` | `files:` | 顺序敏感；仅大小写/路径规范差异视为同一条 |
| 图片 | 无损 PNG 字节 | `image:` | 同时作为 `images/<sha256>.png` 文件名 |

- 文本二次采集相同 UTF-8 → 不新增行、复用 `id`、`updated_at` 更新为当前时钟、`source_app` 更新、`revision+1`；`use_count` 不增加 [`REPO-01`, core:test_repository_text_file_image_dedup_and_persistence，L1]
- 文本大小写不同 → 不同记录（哈希按原文） [`REPO-02`, L1]
- 文件记录保存**绝对路径**且保留输入顺序；`byte_size` = 所有“是普通文件”的路径大小之和（目录计 0，stat 失败计 0） [`REPO-03`, L1]
- 图片写入先写临时文件 `.name.uuid.tmp`，事务提交前 rename 到 `images/<sha>.png`；相同 PNG 二次采集复用同一行与同一文件 [`REPO-04`, L1]
- 新增（非重复）时 `created_at == updated_at == now`，`revision` 初始 `0`，`use_count=0`，`last_used_at=0` [`REPO-05`, L1]
- 数据库 `content_hash` 唯一；8 线程并发写同一文本 → 最终恰好 1 行 [`REPO-06`, core:test_concurrent_same_content_is_one_row，L1]

### 3.2 输入校验与图片一致性

- `add_text("")`、`add_files([])`、`add_files` 全为空串项、`add_image(b"",…)` → 抛 `ValueError`，不得落库 [`REPO-07`, core:test_repository_rejects_empty_inputs_and_removes_startup_orphan，L1]
- 图片数据库写入失败 → 已创建的 PNG 必须删除，`images/` 不得留下孤儿 [`REPO-08`, core:test_image_write_failure_does_not_leave_orphan，L1]
- 启动时清理 `images/` 下无引用的 `*.png` 与所有 `.*.tmp`；边界：有引用（任何行 `image_name` 相同）不得删除 [`REPO-09`, L1]
- 删除图片历史后仅当无其他行引用同一 `image_name` 才删磁盘文件 [`REPO-10`, L1]

### 3.3 使用次数、收藏、删除、清空

- `mark_used_many((id,id,other))` → 先按首次出现去重，每个 id 只 `use_count+1` 一次、写同一 `last_used_at`、`revision+1` [`REPO-11`, core:test_repository_text_file_image_dedup_and_persistence，L1]
- 收藏/取消收藏 → 只改 `favorite` 与 `revision+1`，**不改** `updated_at`，因此“全部”列表顺序不变、当前选中不跳顶 [`REPO-12`, L1]
- 单条使用（双击该行，或仅选中一条按 Enter/Return）后：该条若不在“全部”浏览顺序的前 10 项，则把 `updated_at` 刷新为**严格最新**（大于库内任何时间戳），使其成为第 1 项；若已在前 10 项则顺序完全不变。五个 Tab 共用同一顺序，因此该变化在“收藏/全部/文本/截图/文件”中同步生效（文本项本就不会出现在“截图/文件”Tab） [`REPO-25`, repo:test_promotion_moves_a_buried_item_to_the_front、test_promotion_leaves_items_inside_the_window_untouched、test_promotion_is_first_in_every_applicable_tab，L1]
- 提升是**新近度刷新而非永久钉顶**：后续新采集会把被提升项按时间自然压下；下次使用若又掉出前 10 会再次提升；多选批量发送**不改变**任何顺序（逐张图片的 `mark_used` 也不触发提升） [`REPO-26`, repo:test_promotion_decays_as_newer_captures_arrive、test_promotion_sorts_above_every_stored_timestamp，L1]
- `delete_many((a,b,a,"missing"))` → 返回实际删除数 `2`，重复与不存在项被忽略；`delete("missing")` 返回 `false` [`REPO-13`, core:test_batch_delete_and_clear_all，L1]
- `clear_all` → 删除全部并返回条数（含收藏）；`clear_kind(kind)` → 只删该类型并清理孤立图片，其他类型原样保留 [`REPO-14`, core:test_clear_kind_keeps_other_history_and_removes_orphan_image，L1]
- `clear_non_favorites` / `clear_favorites` → 精确按收藏位删除并返回条数 [`REPO-15`, L1]

### 3.4 容量与保留期清理

- 收藏项永不因容量或保留期被删；可用非收藏预算 = `max(0, max_items - 收藏数)`；超出预算的最旧非收藏被删 [`REPO-16`, core:test_cleanup_keeps_favorites_and_reports_actual_count，L1]
- 保留期 `>0` 时，`updated_at < now - days*86 400` 的非收藏先删；`retention_days=0` 表示不按时间清理 [`REPO-17`, core:test_cleanup_retention_and_clear_non_favorites，L1]
- 返回值必须是**实际删除行数**；边界：同一条被容量与保留期同时命中不得重复计数 [`REPO-18`, L1]

### 3.5 revision 与并发安全

- 每次采集更新、`mark_used`、`set_favorite` 都使 `revision+1`；删除/失效判定必须带 `revision` 条件（CAS），不得仅凭旧快照删除 [`REPO-19`, core:test_prune_missing_file_items_does_not_delete_concurrently_refreshed_row，L1]
- 文件扫描在数据库锁外进行；回库后按 `(id, kind, revision)` 删除；扫描期间记录被重新采集（新 revision）→ 不删，返回 `()` [`REPO-20`, L1]
- `validate_file_item` 在并发刷新时最多循环 8 次重新读取最新 revision；最终返回刷新后的最新条目，而非旧快照 [`REPO-21`, core:test_validate_file_item_retries_after_concurrent_refresh，L1]
- `claim_validated_file_item` 三种结果：`ACCEPTED`（revision 相同）、`REFRESHED`（行存在但 revision 变了，回传最新条目）、`MISSING`（行已删）[`REPO-22`, core:test_claim_validated_file_item_is_revision_cas_without_consumer，L1]
- 旧库迁移：缺 `favorite`/`revision` 列时自动 `ALTER TABLE` 补齐，旧数据的收藏值保留，迁移后可继续插入 [`REPO-23`, core:test_repository_migrates_existing_history_with_favorite_column，L1]
- 关闭并重新打开数据库 → 历史、收藏、使用次数、`last_used_at` 全部还原；`list_items(limit=n)` 生效 [`REPO-24`, L1]

---

## 4. 文件失效判定与清理

### 4.1 判定算法（必须逐分支复现）

对每条文件历史中的每个路径执行：

1. `stat(path)` 成功 → 路径有效（目录也算有效）。
2. 抛 `FileNotFoundError` / `NotADirectoryError` → 计算该路径的“存储根”：
   - Windows 盘符：`Z:\projects\missing.txt` → `Z:\`
   - UNC：`\\server\share\projects\missing.txt` → `\\server\share\`
   - macOS 卷：`/Volumes/Archive/projects/missing.txt` → `/Volumes/Archive`
   - 其他 POSIX 绝对路径 → `/`
   - 相对路径 → 无存储根（`null`）
3. 无存储根，或路径与存储根本身相同 → **不判定为失效**（无法证明）。
4. 存储根不可访问（`stat(root)` 失败）→ **不判定为失效**（断网/拔盘/卸载）。
5. 存储根可访问 → 对同一路径**第二次** `stat`；仍缺失 → 再确认一次存储根可访问，两次都成立才判定为**确定缺失**；第二次探测成功（恢复）→ 不失效。
6. 任何其他 `OSError`（`PermissionError`、`EIO`、超时等）→ **不判定为失效**。

- 上述顺序保证“共享短暂恢复后再次断开”的竞态不会误删；UNC 子路径删除时探测序列恰为 `[child, root, child, root]` [`FILE-01`, core:test_file_missing_probe_removes_unc_child_when_share_is_reachable，L1]
- 第一次子路径失败、第二次恢复 → 不失效且恰好探测子路径 2 次 [`FILE-02`, core:test_file_missing_probe_preserves_child_that_recovers_on_second_probe，L1]
- 第二次确认前存储根断开 → 不失效，根探测恰好 2 次 [`FILE-03`, core:test_file_missing_probe_preserves_child_if_root_disconnects_during_confirmation，L1]
- 存储根不可达场景：`Z:\` 盘未挂载、`\\server\share\` 断连、`/Volumes/Archive` 未挂载 → 全部保留 [`FILE-04`, core:test_file_missing_probe_preserves_items_when_storage_root_is_unavailable，L1]
- 存储根解析必须使用**路径自身语义**，不能使用宿主 `Path` flavor：在 Windows 上解析 `/Volumes/...` 仍按 POSIX 规则 [`FILE-05`, core:test_file_storage_root_uses_the_paths_own_flavor，L1]
- 根路径比较大小写语义随平台：POSIX 下 `/Volumes/Archive ≠ /Volumes/archive`；Windows 盘符/UNC 大小写不敏感 [`FILE-06`, core:test_same_storage_path_keeps_posix_case_semantics，L1]
- 权限拒绝（`PermissionError`）→ 记录保留，扫描返回空 [`FILE-07`, core:test_prune_missing_file_items_keeps_indeterminate_os_errors，L1]
- `NotADirectoryError`（父目录被替换为文件）→ 视为确定缺失，删除整条 [`FILE-08`, core:test_prune_missing_file_items_treats_not_a_directory_as_missing，L1]

### 4.2 记录级清理行为

- 单文件路径确定缺失 → 删除整条记录，**收藏项也删** [`FILE-09`, core:test_prune_missing_file_items_removes_favorite_missing_file，L1]
- 多文件记录中任一路径确定缺失 → 删除**整条**记录，不得只删该路径 [`FILE-10`, core:test_prune_missing_file_items_removes_whole_multi_file_record，L1]
- 所有路径存在（含目录）→ 不删，`prune_missing_file_items()` 返回 `()` [`FILE-11`, core:test_prune_missing_file_items_keeps_complete_files_and_directories，L1]
- 扫描结果只返回**实际删除**的 id 元组；空输入 `()` 立即返回空，不触发任何文件探测 [`FILE-12`, L1]
- 后台扫描时机：应用启动立即一次、常驻期间每 `3 s`、每次呼出面板前；单守护线程，不得阻塞 GUI 线程 [`FILE-13`, app:test_file_history_sweep_removes_deleted_source_without_blocking_panel，L2]
- 挂起的文件系统扫描不得占用全局线程池、不得阻塞退出（`shutdown` 在 1 s 内返回，扫描线程为守护线程） [`FILE-14`, app:test_hung_file_history_sweep_does_not_occupy_global_pool_or_block_shutdown，L2]
- 扫描删除后必须刷新当前面板列表；有删除时状态栏提示“已移除 N 条源文件不存在的记录” [`FILE-15`, L2]

---

## 5. 主面板 UI

### 5.1 窗口与布局骨架

- 无标题栏常驻面板：初始隐藏；`show_panel()` 后显示并抢焦点；`Esc` 隐藏；失焦按设置隐藏 [`PANEL-01`, ui:test_panel_search_keyboard_send_and_escape，L2]
- 每次显示默认回到“全部”Tab、清空搜索、选中完整列表第 1 行；边界：状态记忆开启且未过期则按 5.11 恢复 [`PANEL-02`, ui:test_panel_defaults_to_first_item_each_time_it_is_shown，L2]
- 空白区域可拖动窗口：按下/移动/释放后仅在实际移动并松开时发出一次新坐标；“搜索框、列表、预览、按钮”等交互区不得触发拖动 [`PANEL-03`, ui:test_panel_drag_from_blank_area_emits_and_restores_position，L2]
- 保存的坐标在下次显示时复用；越界坐标必须约束回当前可用屏幕内（面板 frame 必须完整落在可用屏幕矩形内） [`PANEL-04`, ui:test_panel_saved_position_is_clamped_to_available_screen，L2]
- 外缘仅 `1 px` 静态细线边框，圆角 `18 px`，无投影/发光/脉冲；不得存在 `neon_border` 类似开关或效果 [`PANEL-05`, ui:test_main_panel_uses_static_thin_border_without_shadow_or_neon，L2]
- 内容区：搜索区 / 分类 Tab / 列表+详情 / 底部提示；搜索与内容、内容与底部之间各一条 `1 px` 分隔线；Tab 与内容之间**无**分隔线 [`PANEL-06`]
- 列表与详情之间恰有 1 条 `1 px` 垂直分隔线：宽度 1、左右间隙等宽（`divider_left-history_right == detail_left-divider_right`）；无条目时隐藏 [`PANEL-07`, ui:test_every_panel_theme_uses_one_visible_vertical_divider_without_a_detail_card，L2]
- 详情列透明、无整圈边框，不得成为“第二张卡片”；信息区上方有低对比细分隔线 [`PANEL-08`, ui:test_standard_detail_has_no_card_edge_and_its_divider_paints，L2]
- 底部版本提示固定为 `↑↓ 选择  |  ↵ 发送  |  Esc 隐藏  |  v1.1.12`（版本从单一来源读取，不得硬编码两份） [`PANEL-09`, ui:test_panel_footer_places_version_after_hide_hint，L1]

### 5.2 分类 Tab

- 视觉顺序固定为 `收藏`、`全部`、`文本`、`截图`、`文件`；默认选中“全部”（内部 kind=`null`） [`PANEL-10`, ui:test_favorites_tab_is_left_of_all_but_all_remains_default，L2]
- Tab 键在搜索框焦点下正向循环：`全部→文本→截图→文件→收藏→全部`；Shift+Tab（Backtab）反向：`全部→收藏→文件→截图→文本`；切换后搜索框仍可输入 [`PANEL-11`, ui:test_filter_tabs_cycle_forward_and_backward，L2]
- “截图”Tab 文案必须是“截图”（不是“图片”） [`PANEL-12`, ui:test_image_filter_tab_is_named_screenshot，L2]
- 点击“收藏”只显示收藏项，但“全部”列表的顺序不得因收藏而改变 [`PANEL-13`, L2]

### 5.3 空状态

- 无任何历史 → 标题 `还没有剪贴板历史`，说明 `复制文本、图片或文件后，内容会出现在这里。`，无“清除搜索”，详情区隐藏、信息区全部为空 [`PANEL-14`, ui:test_empty_history_uses_an_explanatory_state_without_inert_details，L2]
- 搜索无匹配 → 标题 `没有找到匹配内容`，显示“清除搜索”；详情隐藏；点击后清空搜索、回到列表、选中第 0 行、详情恢复 [`PANEL-15`, ui:test_no_match_empty_state_can_clear_search_and_restore_the_list，L2]
- 分类为空 → 标题 `暂无截图历史`（按类型替换），说明 `切换分类或继续复制内容。`，不显示“清除搜索” [`PANEL-16`, ui:test_empty_filter_state_does_not_offer_an_irrelevant_clear_action，L2]

### 5.4 列表渲染与交互

- 行高与缩略图尺寸遵循 0.2 节平台值；列表内容在行内严格垂直居中，上下留白相等（`content.top-row.top == row.bottom-content.bottom`） [`PANEL-17`, ui:test_list_item_content_has_equal_top_and_bottom_padding，L1]
- 文件图标在缩略图容器内水平/垂直居中且不得越界 [`PANEL-18`, ui:test_file_icon_is_centered_inside_thumbnail，L1]
- 图片缩略图为直角矩形、无圆角裁剪；深浅主题使用各自 `thumbnail` token（深色 `#343A48`） [`PANEL-19`, ui:test_dark_list_thumbnails_use_the_dark_surface_token，L2]
- 列表项**不得**提供系统 Tooltip；长文本单行省略（`ElideRight`），完整内容只在右侧预览 [`PANEL-20`, ui:test_hover_background_is_visible_but_weaker_than_selection，L2]
- 悬停行显示弱于选中态的半选中背景；`hovered_row` 在进入时更新、离开（Leave）时重置为 `-1`；悬停色不得等于强调色 `#5264E8`，也不得等于底色 [`PANEL-21`, L2]
- 选中/悬停必须使用同一套材质语言：磨砂下选中填充 alpha `154`、悬停 alpha `42`，两者 `blue-red` 分别 `>140`、`>100`（详见 7.5） [`PANEL-22`, ui:test_frosted_list_selection_and_hover_share_one_blue_material_language，L2]
- 双击只发送“被点击的那一行”，即使此前有多选；不得模拟 Enter [`PANEL-23`, ui:test_panel_double_click_signal_sends_only_the_clicked_row，L2]
- Shift/Ctrl（macOS 为 Meta/Ctrl 物理键）鼠标点击可扩展多选；Ctrl/Cmd+A 全选当前 Tab 下可见项 [`PANEL-24`, ui:test_physical_ctrl_mouse_modifier_toggles_selection、test_extended_keyboard_selection_and_batch_delete_signal，L2]
- 键盘 Enter/小键盘 Enter 发送**当前全部选中项**，按可见列表从上到下排序；边界：当前焦点行已被取消选中时，仍以“已选集合”为准 [`PANEL-25`, ui:test_panel_return_sends_all_selected_items_in_visible_order、test_panel_return_uses_selection_when_current_row_was_deselected，L2]
- 输入法：IME 面板可见但**没有** preedit → Enter 正常发送；正在组字（有 preedit）→ 第一次 Enter 只确认候选、不发送 [`PANEL-26`, ui:test_panel_search_return_sends_when_input_method_ui_is_visible、test_panel_search_return_waits_for_active_input_method_composition，L2]

### 5.5 搜索框与焦点

- 主面板激活时搜索框是唯一且持续的输入焦点：点击分类、列表、预览、滚动条、放大镜、空白区均不得改变焦点 [`PANEL-27`, ui:test_active_panel_keeps_search_focus_after_every_in_panel_interaction，L2]
- 列表、预览、放大镜的 `focusPolicy` 必须是 `NoFocus`；放大镜 tooltip `打开设置`，点击发出设置请求且焦点留在搜索框 [`PANEL-28`, ui:test_search_icon_click_keeps_the_main_panel_typing_focus，L2]
- 搜索框无外框（NoFrame），左右边缘与内容区左边界、详情右边界对齐；首个分类 Tab 左边缘、搜索框左边缘、列表视口左边缘必须同一条线；上方无额外空带，输入区高度 = 文字紧包围盒高度 ×2 [`PANEL-29`, ui:test_filter_and_list_background_align_with_borderless_search_region、test_main_panel_uses_readable_raycast_like_font_hierarchy，L2]
- 上下键、修饰键扩展选择等列表键盘操作由搜索框统一路由（焦点不转移） [`PANEL-30`, L2]
- 搜索框自绘闪烁光标：原生光标宽度必须为 `0`（`PM_TextCursorWidth == 0`），自绘颜色 = 主题 `text` token，闪烁周期 = 系统 `cursorFlashTime // 2`（`cursorFlashTime < 2` 时不强制），不得常亮 [`PANEL-31`, ui:test_search_uses_an_app_owned_themed_blinking_caret，L2]
- 打开设置后主窗口必须被强模糊 + 中性淡化遮罩：文字/文件名/小图标不可辨认，遮罩为圆角物理 mask，且屏蔽 hover、点击、滚轮、右键、搜索输入、上下键与发送 [`PANEL-32`, app:test_open_settings_blocks_panel_hover_keyboard_and_search_input、ui:test_settings_shield_blur_removes_readable_detail，L2]

### 5.6 详情区与预览

- 文本详情：类型 `文本`，标签 `字数`，值 `{n} 字`（含空格与换行）；图片：类型 `图片`，标签 `图片大小`，值 `format_bytes`；文件：类型 `文件`，标签 `路径`，值为完整路径 [`PANEL-33`, ui:test_detail_information_for_text_and_image、test_copied_image_file_uses_detail_image_preview，L2]
- 文本文件预览：最多读取开头 `4 KiB`，展示前 `220` 字符；未完整展示时末尾另起一行显示 `...`，总长度 `≤224`；只读、纵向滚动条始终关闭、滚轮事件被接受但不滚动滚动条 [`PANEL-34`, ui:test_text_file_uses_bounded_read_only_preview，L2]
- 二进制/无法识别文件 → 保持文件图标预览，不得当文本解码 [`PANEL-35`, ui:test_binary_file_keeps_file_icon_preview，L2]
- 图片预览：始终等比居中；小图**不得放大**（40×24 原样显示）；高 DPI 按物理像素映射（DPR=2 时 162×126 → 逻辑 81×63）；仅当物理像素超出预览区才等比缩小（800×400 在 360×320 内 → 340×170） [`PANEL-36`, ui:test_detail_image_preview_does_not_upscale_small_images、test_detail_image_preview_treats_image_pixels_as_physical_on_high_dpi、test_detail_image_preview_scales_large_images_down_to_fit，L2]
- 预览正文可选中复制：macOS `Cmd+C`、Windows `Ctrl+C` 在搜索框焦点下仍复制预览选区，且焦点不离开搜索框；若搜索框自身有选区，则**搜索框优先**，事件不得被预览拦截 [`PANEL-37`, ui:test_selected_text_preview_copies_with_platform_shortcut_while_search_keeps_focus、test_preview_copy_keeps_a_fresh_search_selection_as_the_priority，L2]
- 预览右键菜单固定为中文 `复制`、`全选`（顺序固定），无选区时“复制”禁用 [`PANEL-38`, ui:test_preview_context_menu_uses_chinese_copy_and_select_all_actions，L2]

### 5.7 图片查看器

- 点击右侧图片预览打开应用内查看器；查看器内不得有“图片预览/适应/1:1/关闭”等工具栏文字、不得有按钮或标签、不得绘制可见外边框 [`PANEL-39`, ui:test_clicking_detail_image_preview_opens_plain_image_viewer，L2]
- 查看器窗口尺寸 = 图片尺寸 + 固定边距，受“当前屏幕可用区域 − 96 px 边距”约束；下限 `180×140`；不受主面板高度限制；Windows 下为 `Tool + FramelessWindowHint`，父窗口为面板，**不得** `WindowStaysOnTopHint` [`PANEL-40`, ui:test_image_viewer_defaults_to_image_size_and_requires_control_wheel_to_zoom、test_windows_image_viewer_is_owned_by_panel_without_global_topmost，L2]
- 缩放：只有按住 Ctrl（macOS Control）滚动滚轮才缩放；普通滚轮不缩放；缩放范围 `0.05–8.0`，初始为适配缩放（`<1.0`） [`PANEL-41`, L2]
- 拖动：任何尺寸图片按住左键移动都必须连续更新偏移；鼠标指针始终保持系统默认箭头（不得切换抓手） [`PANEL-42`, ui:test_image_viewer_drag_moves_equal_height_image_with_default_cursor，L2]
- 关闭：单击图片、Esc、点击主窗口区域均隐藏；打开期间主面板不得因失焦隐藏（keep_open），关闭后搜索框恢复焦点 [`PANEL-43`, L2]
- 本地文件形式的单张常见图片：列表缩略图与详情大图都显示内容预览，同时仍保留“文件”发送语义 [`PANEL-44`, ui:test_copied_image_file_uses_image_thumbnail、test_copied_image_file_uses_detail_image_preview，L2]

### 5.8 异步解码与缓存

- 缩略图与大图解码必须在后台线程；选中变化时先立即更新选中背景/类型/路径，预览显示 `正在加载预览…`，解码完成再替换；不得因大图阻塞选中（选中耗时 `<20 ms`，缩略图首次取用 `<20 ms` 返回空） [`PANEL-45`, ui:test_large_image_decode_does_not_block_selection，L2]
- 缩略图 LRU：字节预算 `32 MiB`，仅存最终 pixmap；大图 LRU：`64 MiB`、最多 `12` 项；预览尺寸按 `64 px` 分桶（`301×449 → 320×512`，`319×500 → 320×512`） [`PANEL-46`, ui:test_byte_lru_cache_enforces_cost_entry_limit_and_recency、test_preview_size_is_bucketed_to_avoid_resize_cache_churn，L1]
- 缓存键必须包含文件 revision（size+mtime，TTL `1 s`）：文件大小或修改时间变化后不得命中旧内容；超预算单张不得入缓存 [`PANEL-47`, ui:test_scaled_image_cache_is_byte_bounded_lru_and_revision_aware，L1]
- 历史删除 → 缩略图缓存与详情图缓存同步失效（计数归 0） [`PANEL-48`, ui:test_history_removal_invalidates_thumbnail_cache，L2]
- 解码失败 → 负缓存，同一路径多次请求只尝试解码一次；不同窗口尺寸也不重复尝试 [`PANEL-49`, ui:test_failed_thumbnail_decode_is_negatively_cached，L2]
- 快速切换 → 排队旧任务被撤销或结果被丢弃；只有当前路径的结果可写入缓存 [`PANEL-50`, ui:test_outdated_detail_tasks_do_not_fill_cache，L2]
- 任务失效时必须容忍底层对象已被销毁（不得抛“对象已删除”错误） [`PANEL-51`, ui:test_scaled_image_loader_discards_qt_deleted_task_on_invalidate，L2]

### 5.9 状态栏

- 空闲时文本必须为空，不得显示“准备就绪”等占位 [`PANEL-52`, ui:test_status_is_empty_when_idle_and_transient_messages_clear，L2]
- 普通消息（记录/删除/暂停/错误）约 `4 s` 后自动清除；新消息重启计时且“最新一条为准”；辅助功能权限警告**常驻**直到授权或 clear [`PANEL-53`, ui:test_new_status_restarts_timer_and_permission_warning_persists，L2]
- 应用层消息文案（至少这些必须一致）：`已记录：{title}`、`已删除 N 条`、`已收藏 N 条`、`已取消收藏 N 条`、`已清空 N 条历史`、`已清空 N 条{文本|截图|文件|收藏}历史`、`已清空 N 条非收藏历史`、`已暂停记录`/`正在记录`、`无法打开数据目录`、`无法保存设置：{err}`、`已打开辅助功能设置；请启用 ClipSoon 后返回`、`当前平台不需要 macOS 辅助功能权限` [`PANEL-54`, app.py，L2]

### 5.10 上下文菜单

- 可见项顺序固定为：`全选` ‖ 分隔线 ‖ `收藏`、`取消收藏` ‖ 分隔线 ‖ `删除`、`清空`、`清空NF` ‖ 分隔线 ‖ `设置`；其中“全选”为独立第一组 [`PANEL-55`, ui:test_list_context_menu_actions_use_their_own_semantic_icons，L2]
- 快捷键提示：macOS `⌘A / ⌘D / ⇧⌘D / ⌘⌫ / ⇧⌘⌫ / ⌥⌘N / ⌘,`；Windows `Ctrl+A / Ctrl+D / Ctrl+⇧+D / Del / Ctrl+⇧+Del / Ctrl+Alt+N / Ctrl+,` [`PANEL-56`, ui:test_menu_shortcut_text_uses_compact_platform_labels，L1]
- 每项必须有单色语义图标（不得为 null）、图标可见；文字与快捷键提示颜色必须使用主题 `text`/`muted` 且二者不同 [`PANEL-57`, L2]
- 菜单紧凑定宽：宽度 `≥ 文本宽 + (图标 14 + 间隔 3) + 2×(外壳 0 + 项边距 6 + 项内边距 8)`；项左右外边距等值（`action_rect.x == width - x - width`），项宽 `≥ menu.width()-2`；圆角 `10 px`；外壳上下内边距 5；项垂直 padding 6；图标 `left: 10 px`；像素图标尺寸 14 [`PANEL-58`, ui:test_list_context_menu_uses_compact_content_width，L2]
- “全选/删除”仅在有可见选中项时可用；“收藏”在选中集合已全为收藏时禁用，“取消收藏”在全为非收藏时禁用；“清空/清空NF”始终可用（即使搜索无结果），“设置”始终可用 [`PANEL-59`, ui:test_list_context_menu_keeps_clear_scoped_to_tab_and_routes_settings，L2]
- “清空”只清当前 Tab 的**全部**历史，不受搜索词/可见结果限制；“清空NF”清全部非收藏并保留收藏 [`PANEL-60`, L2]
- 右键菜单与设置下拉必须显式使用当前主题背景/前景：普通、悬停、选中、禁用四态可读；实体强调色上的文字使用可读前景色 [`PANEL-61`, L2]

### 5.11 状态记忆（remember_selection）

- 默认关闭；关闭时每次显示都重置为“全部 + 空搜索 + 第 1 行” [`PANEL-62`, ui:test_disabled_state_memory_never_restores_search，L2]
- 开启后有效期 `1–300 s`，默认 `3 s`；计时从面板**真正隐藏**时刻开始，使用单调时钟 [`PANEL-63`]
- 未过期时恢复：Tab、搜索词、同时按稳定 id 恢复完整多选集合与当前焦点项；即使搜索无结果也恢复 Tab 与搜索词（列表仍为空、当前项无效） [`PANEL-64`, ui:test_panel_restores_multi_selection_by_id_before_memory_expires、test_panel_restores_filter_search_and_selection_before_state_memory_expires、test_state_memory_preserves_a_search_with_no_results，L2]
- 恢复前列表变化：按 id 匹配，找不到的被忽略并回退到结果第 1 行；全部记忆项消失 → 清空记忆并选第 1 行 [`PANEL-65`, ui:test_missing_remembered_items_fall_back_to_first_result，L2]
- 过期（含隐藏期间到期）→ 主动清空记忆与搜索、恢复“全部”、选中完整列表第 1 行，**即使面板仍隐藏**也同步重置；再次显示不得复用旧选择 [`PANEL-66`, ui:test_hidden_selection_memory_is_actively_cleared_when_timer_expires、test_default_three_second_state_memory_with_real_qt_interactions，L2]
- 过期计时不得因“期间重新打开面板”而重置；已恢复的面板在计时到期时保持当前选择不变 [`PANEL-67`, ui:test_selection_expiry_does_not_reset_a_panel_reopened_within_the_limit，L2]
- 全局快捷键隐藏、失焦隐藏、Esc 隐藏、发送后隐藏都必须走同一 `hide` 流程记录快照与时间；`hideEvent` 只做系统原生隐藏兜底且不得刷新时间戳 [`PANEL-68`, L2]
- 每次显示时按单调时钟复核是否过期；条目不存在的场景、关闭开关场景都回退到“全部+无搜索+第 1 项” [`PANEL-69`, L2]

### 5.12 托盘

- 托盘菜单文案固定：`显示窗口`、`暂停记录`（可勾选）、`设置…`、`退出`；边界：不得写成“打开剪贴板”等特定功能名 [`PANEL-70`, ui:test_tray_menu_uses_generic_show_window_label，L1]
- 托盘图标点击/菜单“显示窗口”必须能再次呼出；退出必须干净释放后台与热键 [`PANEL-71`]

### 5.13 列表操作后的选中与滚动回退

- 收藏/取消收藏后“全部”列表顺序不变，当前焦点项与滚动位置不得跳回顶部；在“收藏”Tab 取消收藏使列表变空时展示空态 [`PANEL-72`, app:test_favorite_many_preserves_current_selection_without_jumping_to_top，L2]
- 删除一条或多条选中项后，焦点落到被删位置的下一项；删除末尾项时落到新的末尾（前一项），不得跳回顶部；滚动位置保持稳定 [`PANEL-73`, app:test_delete_many_selects_next_or_previous_without_jumping_to_top，L2]

---

## 6. 设置窗口

### 6.1 外壳与生命周期

- 无系统标题栏、非模态、非阻塞；顶部仅显示标题 `ClipSoon 设置`；底部右侧依次“关闭”“重置”（同一 top、关闭在左），无 `QDialogButtonBox` 式系统按钮区 [`SET-01`, ui:test_settings_and_custom_hotkey_validation、test_frameless_settings_footer_has_an_app_owned_close_control，L2]
- 关闭按钮文案 `关闭`、无障碍名 `关闭设置`；重置按钮 `重置`；不得有“取消/保存”；关闭不提供回滚，所有修改已即时生效 [`SET-02`, L2]
- 可复用：已打开时再次请求设置 → 复用同一窗口，不新开、不叠层 [`SET-03`, app:test_show_settings_reuses_existing_non_blocking_window，L2]
- 由主面板打开时必须精确居中于面板可见卡片（中心偏差 `≤1 px`） [`SET-04`, app:test_show_settings_centers_dialog_on_visible_panel，L2]
- 初始焦点停留在窗口外壳，不得落到下拉框/输入框/按钮；裸按 ↑/↓ 不得改设置、不得关窗、不得触发主面板选中切换 [`SET-05`, app:test_settings_up_key_and_reset_keep_dialog_open，L2]
- 三种关闭路径（关闭按钮、Esc、点击外部）都必须生效且不回滚；Esc 从任意子控件（含按键录制框）都能关窗 [`SET-06`, ui:test_frameless_settings_can_close_with_escape_from_child_editor、test_frameless_settings_can_close_when_clicking_outside，L2]
- 从托盘菜单打开时，第一次外部点击也必须关闭（先等待打开点击的鼠标释放，再武装外部点击） [`SET-07`, ui:test_frameless_settings_from_tray_waits_for_open_click_release_then_closes_outside，L2]
- 设置打开期间主面板是模糊背景层，不响应任何交互（见 `PANEL-32`）；关闭后搜索框恢复焦点；Windows 下关闭后需先重新激活面板再恢复焦点 [`SET-08`, app:test_closing_settings_returns_focus_to_the_permanent_search_target、test_windows_settings_close_reactivates_panel_before_restoring_search_focus，L2]
- 不支持拖动/最大化/全屏；不得引入“保存/取消”；版本信息不在设置窗口重复出现 [`SET-09`, L2]
- 重置只恢复“设置面板中的默认偏好”且窗口保持打开：主题 `frosted`、历史上限 `500`、图片批量间隔 `100`、记录开关恢复默认 `true`、纯文本兼容关闭且目标清空；不得复活已删除的 `neon_border_enabled` [`SET-10`, app:test_settings_dialog_applies_changes_and_reset_without_a_save_step、ui:test_settings_changes_and_reset_are_emitted_immediately，L2]
- 任意修改立即持久化并生效（主题切换主面板/设置窗口同步变化）；数字框不显示原生步进按钮 [`SET-11`]

### 6.2 字段与布局

- 分区：`快捷键`、`历史与行为`、`数据管理`；Windows 额外 `剪贴板兼容`（共 4 个分区，其他平台 3 个） [`SET-12`, ui:test_windows_plain_text_compatibility_targets_are_generic_and_immediate，L2]
- Windows 快捷键分区只显示一个 `快捷键` 标签 + 组合键录入框，**不显示**“呼出方式”下拉、不显示“自定义组合键”标签；macOS 保留 5 项模式选择：`双击 Ctrl`、`双击 Shift`、`双击 Alt / Option`、`双击 Command / Win`、`自定义组合键` [`SET-13`, ui:test_windows_settings_only_offer_registered_combo_and_hide_double_interval，L2]
- 字段标签中“主题”必须存在，“外观”不得存在；行为复选项两列三行：`记录新的剪贴板内容`、`选择后自动粘贴到原应用`、`面板失去焦点时自动隐藏`、`记住上次状态`、`登录时自动启动`（第三行仅“登录时自动启动”） [`SET-14`, L2]
- 控件宽度：可见的快捷键/间隔/上限/保留/主题/记忆秒数控件等宽；`粘贴延迟` 与 `图片批量间隔` 等宽且小于 `历史上限` 宽度 [`SET-15`, ui:test_settings_layout_is_compact_and_controls_are_aligned，L2]
- 字体（mac 与 Windows 同字号，单位 px）：窗口标题 14 px、分区标题 13 px、控件/复选/按钮 13 px、字段标签 12 px、说明 11 px [`SET-16`, ui:test_settings_typography_and_component_scale_matches_main_panel，L2]
- 控件最小高度 `30 px`；复选框行高 `24 px`；复选框方块 `12 px`，且必须**小于**同字号文字高度 [`SET-17`, L2]
- 复选框行不得重叠：`capture.bottom < hide_on_deactivate.top`、`paste.bottom < remember_selection.top`、`hide_on_deactivate.bottom < launch_at_login.top`；三主题同样成立 [`SET-18`, ui:test_settings_behavior_checkboxes_have_stable_non_overlapping_rows，L2]
- 设置窗口高度必须 `<720 px`（macOS 辅助功能提示出现时也 `≤720`），紧凑但不重叠 [`SET-19`, ui:test_macos_permission_note_keeps_the_settings_dialog_below_a_720px_work_area，L2]
- 数字/下拉/按键框、复选、按钮必须有当前主题的普通/悬停/聚焦/禁用/勾选态；聚焦描边使用主题 `accent_focus` [`SET-20`, ui:test_settings_controls_and_confirmation_buttons_show_theme_focus，L2]
- 复选框勾选态：指示器填充主题 `accent`，勾选符号取 `accent_foreground`（普通/磨砂浅色为 `#FFFFFF`；磨砂+深色组合为 `#0A192F`）；取消勾选后不得残留勾选像素 [`SET-21`, ui:test_settings_checkboxes_use_the_active_theme_and_keep_a_visible_checkmark，L2]

### 6.3 快捷键录入与校验

- 组合键解析：`Control + Shift + V → combo:ctrl+shift+v`；`Ctrl + Shift + V` 在 macOS 必须映射为物理 `meta`（`combo:shift+meta+v`），Windows 为 `combo:ctrl+shift+v` [`SET-22`, ui:test_settings_and_custom_hotkey_validation，L1]
- 显示：`combo:ctrl+shift+v` → macOS `Meta+Shift+V`，Windows `Ctrl+Shift+V`；`combo:ctrl+plus` 显示以 `++` 结尾 [`SET-23`, L1]
- 单独普通键（`V`）→ 空串/非法；`Ctrl++` → `combo:{ctrl|meta}+plus` [`SET-24`, L1]
- Windows 无效组合键 → 应用内警告 `组合键必须包含 Ctrl/Shift/Alt/Command 和一个普通键。`，窗口保持打开，值不落库 [`SET-25`, ui:test_windows_settings_only_offer_registered_combo_and_hide_double_interval，L2]
- 修改快捷键后旧组合立即失效、新组合无需重启生效（macOS 仅用组合键启动时也必须能重注册 Carbon 热键，不得因为未启用双击监听而跳过）；热键重启必须延后到输入事件之外（不得在按键回调内同步重启监听） [`SET-26`, app:test_settings_hotkey_restart_is_deferred_out_of_the_input_event，L2]
- Windows 关闭设置后迟到的“空快捷键编辑完成”不得弹警告、不得改设置 [`SET-27`, ui:test_windows_settings_close_ignores_late_empty_hotkey_editing_finished，L2]

### 6.4 行为项、数据管理与平台提示

- `图片批量间隔` 数值框：最小 `20`、最大 `1000`、默认 `100`，无障碍名 `图片批量发送间隔`，标签文案 `图片批量间隔`；修改立即持久化并用于下一批 [`SET-28`, ui:test_image_batch_interval_setting_is_immediate_and_applies_live，L2]
- `记住上次状态` 默认不勾；秒数默认 `3`、未勾选时禁用，勾选后可编辑并立即生效 [`SET-29`, ui:test_state_memory_setting_is_an_optional_three_second_default，L2]
- `登录时自动启动` 默认关闭，无障碍名 `登录时自动启动 ClipSoon`，切换即调用启动项管理器；失败时设置保持原值并反馈原因 [`SET-30`, ui:test_launch_at_login_setting_round_trips_through_dialog，L2]
- 数据目录按钮：macOS `在 Finder 中打开`，Windows `在资源管理器中打开`；点击必须先关闭设置窗口再打开目录（信号发出时设置窗口已不可见） [`SET-31`, ui:test_open_data_directory_closes_settings_before_emitting，L2]
- macOS 未授权辅助功能 → 显示 `platformNote` 与直达按钮；已授权 → 按钮与 note 都不存在；Windows → 无辅助功能按钮但有平台说明（管理员权限不对等时自动粘贴受限） [`SET-32`, ui:test_macos_accessibility_prompt_only_when_not_granted、test_windows_settings_has_platform_note_without_accessibility_button，L2]
- Windows 纯文本兼容分区：开关默认关；说明文案保持通用；运行中应用列表可刷新并用于添加目标；添加/移除目标立即持久化；目标按完整 `.exe` 路径大小写不敏感去重；`重置` 恢复关闭 + 空列表 [`SET-33`, ui:test_windows_plain_text_compatibility_targets_are_generic_and_immediate，L2]
- 非 Windows 平台不得显示纯文本兼容控件，但读取/保存时必须原样保留这些 Windows 值（避免跨平台配置丢失） [`SET-34`, ui:test_non_windows_settings_preserve_windows_compatibility_values，L2]

### 6.5 主题相关

- 主题下拉仅 3 项且顺序固定：`磨砂`、`浅色`、`深色`；默认/首项 `frosted`；不得出现“跟随系统”“玻璃半透/液态玻璃/柔光半透（随系统）” [`SET-35`, ui:test_frosted_material_theme_is_selectable_and_uses_a_readable_popup_palette，L1]
- 深色主题下所有弹出下拉：Base `#292D39`、Text `#F2F4F8`、选中 `background:#5264E8; color:#FFFFFF`；下拉列表窗口本身也必须是 `#292D39`，渲染像素在该行右侧仍为 `#292D39` [`SET-36`, ui:test_dark_settings_combo_popups_use_readable_theme_colors，L2]
- 浅色弹出：Base `#EEF2F8`、Text `#171A24`；磨砂弹出：Base `#EAF2FA`、Text `#142039`、选中 `#2C63D9` 白字 [`SET-37`, ui:test_light_settings_combo_popups_keep_dark_text_on_light_background，L2]
- 深色设置窗口在 macOS 上使用应用自绘不透明深色壳：根透明、`Window` 调色板 alpha 0、渲染 x=4 中线像素为 `#1C1F27`；实时切到磨砂再切回深色仍不露浅底 [`SET-38`, ui:test_dark_settings_uses_an_app_owned_opaque_shell_on_macos_after_a_live_theme_switch，L2]
- 设置中的所有文本编辑器（含按键录制、数字框内 line edit）必须使用主题正文/占位/选择 token，并使用与主搜索一致的自绘光标（原生宽度 0、闪烁、颜色 = `text` token） [`SET-39`, ui:test_settings_text_editors_use_the_same_app_owned_blinking_caret，L2]

---

## 7. 主题与视觉 token

> 所有颜色必须来自单一 token 表，不得在各组件内散落硬编码。以下数值是旧版可观察像素契约。

### 7.1 主题解析

- `frosted` 是默认主题；在应用内**永远解析为浅色**（`dark=false`），不随系统明暗变化；不得启用 macOS `NSVisualEffectView` 或 Windows DWM Acrylic [`THEME-01`, ui:test_fixed_frosted_theme_uses_light_app_material，L1]
- 主题下拉/设置中不得出现“跟随系统”；旧 `liquid_glass`/`system` 迁移为 `frosted` [`THEME-02`, L1]
- 三主题必须共享同一套几何尺寸（卡片尺寸一致），仅颜色/材质不同 [`THEME-03`]

### 7.2 语义色 token（必须逐值一致）

| token | light | dark | frosted-light |
| --- | --- | --- | --- |
| `window` | `#F7F8FC` | `#1C1F27` | `#EEF4FF` |
| `card` | `rgba(248,249,253,250)` | `rgba(29,32,40,248)` | `rgba(247,251,255,248)` |
| `panel` | `#F0F2F8` | `#252934` | `rgba(225,236,253,244)` |
| `control` | `#E9ECF4` | `#303541` | `rgba(255,255,255,238)` |
| `text` | `#171A24` | `#F2F4F8` | `#142039` |
| `muted` | `#62697A` | `#B1B7C6` | `#53637A` |
| `border` | `rgba(45,53,76,32)` | `rgba(255,255,255,28)` | `rgba(58,87,134,72)` |
| `accent` | `#5264E8` | `#5264E8` | `#2C63D9` |
| `accent_focus` | `#6677F5` | `#7180F5` | `#3D78EE` |
| `hover` | `#E3E8F4` | `#3A4050` | `#DCE9FC` |
| `thumbnail` | `#E7EBF5` | `#343A48` | `#D6E4FA` |
| `popup` | `#EEF2F8` | `#292D39` | `#EAF2FA` |
| `menu` | `#F8F9FD` | `#2A2F3B` | `#F7FAFF` |
| `menu_hover` | `#E0E6F3` | `#444B5C` | `#DCE9FC` |
| `menu_separator` | `#D5DAE5` | `#454C5C` | `#C8D7EF` |

- 深色确认弹窗标题与取消按钮文字必须亮色 `#F2F4F8`，不得黑字 [`THEME-04`, ui:test_dark_confirmation_uses_bright_title_and_cancel_text，L2]
- 磨砂深色（仅内部函数演示态，应用不产生）：accent `#6B9DFF`，实体强调前景 `#0A192F`；磨砂浅色实体强调前景 `#FFFFFF` [`THEME-05`, ui:test_dark_frosted_combo_popup_uses_the_dark_foreground_for_its_solid_accent，L1]

### 7.3 分隔线、卡片边框与阴影

- 共享分隔线 token：浅色/磨砂浅色 `rgba(35, 65, 98, 38)`；深色 `rgba(224, 238, 255, 46)`；设置分区外框、内容竖线、搜索下/内容底部/信息区分隔线必须共用 [`THEME-06`, ui:test_settings_sections_share_the_main_panel_divider_material，L1]
- 主卡片规则必须匹配：`#card { background: …; border: 1px solid …; border-radius: 18px; }`；外缘内容边距四边均为 `1 px`；磨砂下 `#card { background: transparent; border: 1px solid rgba(58, 87, 134, 72); … }` [`THEME-07`, ui:test_main_panel_uses_static_thin_border_without_shadow_or_neon、test_frosted_panel_uses_one_custom_painted_primary_shell，L2]
- 任何主题下：无 `QGraphicsDropShadowEffect`/投影、无流动光带/发光晕/点击脉冲、无“霓虹边框”设置项；非 Windows 不得保留投影 gutter（不得有第二层灰底） [`THEME-08`, L2]
- 搜索框无边框（`background: transparent; border: none;`），但搜索下、内容底两条 1 px 横线存在；Tab 与内容之间无横线 [`THEME-09`, ui:test_every_panel_theme_keeps_search_and_footer_section_rules_without_a_search_frame，L2]
- 信息区分隔线：使用共享分隔线 token（浅色 `rgba(35,65,98,38)`）、`margin: 3px 8px 1px`、`min/max-height: 1px`；信息标签/值使用 `muted` token（浅色为 `#62697A`）、字号 12 px、字重 500；标题 13 px、字重 650、`padding: 4px 0 0 0`；标题与标签严格左对齐 [`THEME-10`, ui:test_main_panel_uses_readable_raycast_like_font_hierarchy，L2]
- 标准主题下详情区上边缘与左边缘相对相邻像素 RGB 差 `≤1`（即不得有第二张卡片边框） [`THEME-11`, L2]

### 7.4 磨砂材质绘制（像素级）

`_paint_frosted_material` 的契约（320×220 画布，卡片 rect 20,20,280,180）：

- 浅色基底：`rgb(239,247,252)`、alpha 255；深色基底：`rgb(19,29,43)`、alpha 255（应用固定走浅色） [`THEME-12`, L1]
- 上缘 rim：在 `y=21` 采样必须 `alpha==255`，且与内侧 `y=44` 的 RGB 分量绝对差之和 `≥8`（可见上缘高光） [`THEME-13`, ui:test_frosted_material_has_environmental_depth_rim_and_subtle_pointer_sheen，L1]
- 环境色非均匀：左上 `(64,58)` 与右下 `(260,176)` 像素必须不相等 [`THEME-14`, L1]
- 指针柔光：`light_strength=1.0` 时指针处 `(112,84)` 的 RGB 之和必须比静息态 `> +4`；强度增量限定 alpha `5 + strength*18`，不得形成聚光灯 [`THEME-15`, L1]
- 下半部保持浅亮中性：在透明画布上渲染时 `(64,58)/(160,120)/(260,176)` 三处 `alpha==255` 且 `lightness ≥176`；右下 `blue-green <22`（不得变深蓝色块） [`THEME-16`, ui:test_frosted_material_keeps_lower_fields_light_and_neutral，L1]
- 顶部 gloss、下部 shade、上/下 radial field 的静态参数（浅色）：base `rgba(239,247,252,255)`、top tint `rgba(111,169,246,54)`、warm `rgba(121,220,207,24)`、lower `rgba(208,225,238,24)`、top gloss `rgba(255,255,255,126)`、bottom shade `rgba(41,66,94,14)`、top field α34、lower field α22 [`THEME-17`, L1]
- 磨砂材质不得读取/截取/上传屏幕内容，不得申请屏幕录制权限 [`THEME-18`]
- 材质只允许出现在主壳与搜索框（唯一次级材质）；列表/详情/设置分区不得堆叠多层玻璃卡片 [`THEME-19`]
- 主题切换/动画被 Qt 销毁后再次 hover 必须能恢复，不得访问已销毁动画对象 [`THEME-20`, ui:test_frosted_surface_recovers_when_qt_tears_down_its_hover_animation，L2]

### 7.5 列表选中/悬停（磨砂）

- 选中/悬停胶囊必须横向铺满视口宽度（`rect.width == viewport.width`） [`THEME-21`, L2]
- 选中填充：alpha 恰为 `154`，且 `blue - red > 140`；悬停填充：alpha 恰为 `42`，且 `blue - red > 100`；两者同一蓝调、无描边，选中 alpha 必须大于悬停 [`THEME-22`, ui:test_frosted_list_selection_and_hover_share_one_blue_material_language，L2]
- 标准主题悬停色 token 为 `hover`（浅 `#E3E8F4`/深 `#3A4050`），不得等于选中蓝 [`THEME-23`, L2]

### 7.6 滚动条

- 历史列表滚动条宽 `12 px`，轨道/翻页区/两端按钮全透明（中线采样 `alpha==0`），仅窄拇指，拇指浅色 `rgba(52,65,86,132)`、深色 `rgba(224,232,244,132)` [`THEME-24`, ui:test_frosted_history_scrollbar_is_narrow_and_has_no_opaque_track、test_standard_history_scrollbars_are_narrow_and_has_no_opaque_track，L2]
- 长文本预览滚动条在所有主题同样宽 `12 px`、轨道透明；文本文件预览纵向滚动条始终关闭 [`THEME-25`, ui:test_long_text_preview_scrollbar_is_narrow_and_transparent_in_every_theme，L2]

### 7.7 Windows 顶层与遮罩

- Windows 主面板/设置窗口：不得 `WA_TranslucentBackground`、不得分层窗口/`UpdateLayeredWindowIndirect`、不得顶层投影；必须 `autoFillBackground` 且调色板 Window 等于主题 `window` [`THEME-26`, ui:test_windows_frosted_keeps_qt_non_layered_with_app_owned_material、test_windows_panel_uses_opaque_backing_store_without_drop_shadow，L2]
- 必须用顶层物理圆角 mask 裁切：`mask` 非空、`(0,0)` 与右上角不在 mask 内、中心在 mask 内；圆角外不得有直角底色或黑色角点 [`THEME-27`, ui:test_windows_panel_and_settings_windows_clip_top_level_corners，L2]
- 顶层 mask 边缘不得额外描边：渲染时 `draw_border` 必须为 `false`，可见边框只来自主卡片内侧 1 px 线；设置窗口同理 [`THEME-28`, ui:test_windows_settings_frosted_avoids_mask_edge_border，L2]
- Windows 确认弹窗保持不透明非分层 backing、根 alpha 255 且 `lightness<40`（深色）；其卡片不得有 `graphicsEffect` [`THEME-29`, ui:test_windows_dialogs_keep_non_layered_backing_without_qt_drop_shadows，L2]
- 非 Windows 确认弹窗：根透明（`(1,1)` alpha 0），卡片左右/下边缘 alpha `<96`，卡片中心 alpha `≥200`；不得出现不透明矩形底；磨砂主题下必须使用完整磨砂材质（`frosted=true`），不得退化为纯色卡片 [`THEME-30`, ui:test_confirmation_has_no_opaque_rectangular_root_ring，L2]

### 7.8 确认弹窗按钮与危险色

- 危险操作确认按钮背景 `#C13749`；普通确认/知识性提示按钮背景 `#5264E8`；危险色只用于不可逆最终操作 [`THEME-31`, ui:test_confirmation_reserves_danger_color_for_irreversible_actions，L2]
- 按钮紧凑：不得有 `min-width`，内边距必须为 `padding: 7px 10px`；取消按钮 `取消` 且为默认按钮；确认 `确定`；单按钮提示 `知道了` 且无取消按钮 [`THEME-32`, ui:test_destructive_confirmation_uses_the_clipsoon_dialog，L2]
- 获得焦点的下拉/按钮必须在左边缘中点像素呈现主题焦点色：深色 `#7180F5`（容差 ±18） [`THEME-33`, ui:test_settings_controls_and_confirmation_buttons_show_theme_focus，L2]
- 设置遮罩模糊：下采样倍数 `≥40`（实现为 96），浅色 veil alpha `≥180`（实现 230），深色 234；黑白 4 px 条纹源相邻像素亮度差 `>200`，模糊后 `<55` [`THEME-34`, ui:test_settings_shield_blur_removes_readable_detail，L2]

### 7.9 字号与视觉尺度

- 字号统一为 px：根 13、搜索 15、正文 13、空态标题 13 / 说明 12、弱化 11、缩略字母 12、弹出项 12；macOS 列表行高 38、缩略图 26、列表最小宽 410、搜索图标 22、搜索行高 34 [`THEME-35`, L2]
- Windows 与 macOS 同字号；差异仅在窗口与内边距：列表行高 38、缩略图 26、列表最小宽 350、搜索图标 22、搜索行高 30；面板最小尺寸 `620×420`；设置窗宽 520；字体栈 `"Segoe UI", "Microsoft YaHei UI"` [`THEME-36`, ui:test_windows_themes_use_compact_visual_metrics，L2]
- 所有字号必须使用 **px**（`font-size: Npx`），**不得使用 `pt`**（WebView 会把 1 pt 渲染为 4/3 px，导致整体放大约 33%）；持久化字体 size 必须为正数（不得向样式传 `-1`） [`THEME-37`, L2]
- 弹出菜单字体必须与设置下拉一致（`--font-popup` 12 px），不得明显小于列表文字；弹出项最小高度 mac 28 / Win 26 [`THEME-38`, L2]
- 磨砂主题下设置控件的**闲置**边框必须使用共享分隔线 token（`1 px`、圆角 `10 px`、padding `6px 8px`；下拉箭头区 `border-left: 1px`、宽 `27 px`），不得使用高亮白描边；聚焦/选中态才使用强调色 [`THEME-39`, ui:test_frosted_settings_controls_share_the_main_panel_divider_material，L1]
- Windows 磨砂主面板样式必须包含上缘/内线 token `rgba(232, 244, 255, 54)`，且不得包含 `#panelWindow { background: transparent; }`（顶层保持不透明非分层 backing） [`THEME-40`, ui:test_windows_frosted_keeps_qt_non_layered_with_app_owned_material，L2]

---

## 8. 发送链路（SelectionSender）

> 这是重写风险最高的模块。所有失败分支都要求在 `clipboard write`、`hide panel`、`use_count 更新` 之前零副作用或明确的部分副作用边界。

### 8.1 单项事务（文本/文件/图片单条）

- 顺序：写剪贴板 → 收到写 ACK → 隐藏面板（仅一次）→ 激活目标 → 等待焦点就绪 → 验证剪贴板 → 触发粘贴 → 更新使用次数 → 反馈；写 ACK 前不得隐藏/激活/粘贴 [`SEND-01`, system:test_selection_sender_waits_for_write_ack_and_verify_before_paste，L2]
- 目标激活失败但仍写入成功 → 反馈 `已复制，但无法恢复目标窗口`（`success=false`），内容保留在剪贴板 [`SEND-02`, system:test_selection_sender_success_and_activation_fallback，L2]
- 激活返回成功但 `is_active()` 为假 → `已复制，但目标窗口未激活`，不粘贴 [`SEND-03`, system:test_selection_sender_copy_only_write_failure_and_inactive，L2]
- 写入失败（无目标/仅复制）→ `无法写入系统剪贴板`；成功 → `已复制到剪贴板` [`SEND-04`, L2]
- 成功粘贴：非 Windows/普通路径反馈 `已发送`；Windows `SendInput` 恰好提交 4 个事件时才允许反馈 `已触发粘贴`（措辞不得宣称目标已消费） [`SEND-05`, system:test_selection_sender_success_and_activation_fallback、test_windows_paste_uses_one_checked_send_input_batch，L2]
- 重复或迟到 ACK/verify 回调必须被忽略，不得二次粘贴或二次计数；`busy` 在完成前保持，直到最后一步结束 [`SEND-06`, L2]
- 验证失败：只允许**原样重写同一负载一次**，重写后再次验证；第二次失败 → `剪贴板验证失败，已取消自动粘贴：{err}`（或重写失败文案），不得粘贴 [`SEND-07`, system:test_selection_sender_verify_failure_rewrites_once_then_cancels、test_selection_sender_rewrites_the_same_combined_payload_once，L2]
- 使用次数更新抛错 → 仍视为已复制，反馈 `已复制，但无法更新历史使用次数：{err}`（`success=false`），且必须释放 busy 允许下一次发送 [`SEND-08`, system:test_selection_sender_releases_busy_when_history_usage_update_fails，L2]
- 已有任务进行中再发 → 拒绝 `已有发送任务正在进行，请稍候`，不得写剪贴板/隐藏/计数 [`SEND-09`, system:test_selection_sender_rejects_a_second_request_while_busy，L1]
- 完成后面板保持隐藏；反馈成功与否都必须回到可发送状态 [`SEND-10`]
- 任何分支都**不得模拟 Enter**；双击仍只发送点击项 [`SEND-11`, release:test_multi_send_contract_is_documented，L4]

### 8.2 多文本（≥2 条）

- 预检：全部为 `TEXT`；混合类型 → 零副作用拒绝（见 8.5） [`SEND-12`]
- 负载：按当前可见列表从上到下取各项原文，用 `\n`（Windows 为 `\r\n`）连接；不得裁剪、不得 NFKC/换行归一、最后一项后**不得**追加末尾换行；空文本项也占一个连接位（例：`" item 0\n" + "" + "item 2"` → `" item 0\n\nitem 2"` 语义） [`SEND-13`, system:test_selection_sender_combines_text_items_into_one_paste、test_selection_sender_uses_crlf_in_one_combined_windows_paste，L1]
- 正常路径：恰好 1 次写、1 次 ACK、1 次目标激活、1 次验证、1 次系统粘贴；临时聚合负载**不写入历史** [`SEND-14`, L2]
- 首次 ACK 后：每条源记录各 `use_count+1` 一次（去重），重复 ACK 不重复计数；面板在 ACK 后隐藏一次 [`SEND-15`, L2]
- 关闭“选择后自动粘贴”或无原目标 → 只复制一次完整合并负载，反馈 `已合并复制 N 项`，不激活/不粘贴 [`SEND-16`, system:test_selection_sender_combines_multi_item_copy_only_mode、test_selection_sender_combines_multi_item_send_without_a_target，L1]
- 有目标且自动粘贴 → 反馈 `已合并发送 N 项`；混合“有目标但复制模式”分支保留 `已合并复制 N 项` [`SEND-17`, L2]
- 合并写失败 → 零使用次数、零隐藏、零粘贴，反馈 `N 项合并发送失败：无法写入系统剪贴板：{err}` [`SEND-18`, system:test_selection_sender_combined_write_failure_has_no_partial_side_effects，L1]
- 验证失败重写一次成功 → 仍只粘贴 1 次，最终 `已合并发送 N 项` [`SEND-19`, L2]

### 8.3 多文件（≥2 条 FILES）

- 预检：全部为 `FILES`；先在后台逐条复核仓库最新 revision 与**全部路径**，再按当前可见记录顺序 + 每条记录内部路径顺序稳定扁平化；`normcase(normpath)` 相同的路径只保留首次出现的位置 [`SEND-20`, system:test_selection_sender_combines_file_items_with_stable_normalized_deduplication，L2]
- 聚合写前必须对完整路径列表再做一次最终存在性复核，并再次 `claim` 全部 revision；整批共用 **10 s** 截止时间 [`SEND-21`, system:test_selection_sender_rechecks_all_file_paths_immediately_before_batch_write、test_selection_sender_applies_one_deadline_to_the_whole_file_batch，L2]
- 去重后上限 **1000** 个文件或目录；1001 及以上 → 在 write/hide/use_count 前失败，文案含 `1000`、`一次最多批量发送 1000 个文件或目录` [`SEND-22`, system:test_selection_sender_rejects_file_batch_over_path_limit_before_side_effects，L2]
- 任一路径确定缺失或超时 → 在写剪贴板/隐藏/计数前停止；失效历史按 4.2 移除；文案含 `原文件已不存在` 或 `批量文件验证超时` [`SEND-23`, system:test_selection_sender_file_batch_missing_member_stops_before_clipboard_write，L2]
- 全部通过 → 只生成 1 个临时 `FILES` 负载（id `__clipsoon_combined_files__`），正常路径 1 次写/ACK/激活/验证/粘贴 [`SEND-24`, L2]
- 成功反馈：自动粘贴 → `已触发 1 次文件粘贴（N 条记录，共 M 个文件或目录）`；仅复制 → `已合并复制 N 条文件记录（M 个文件或目录）` [`SEND-25`, L2]
- 首次 ACK 后每条源记录只 `use_count+1` 一次；重复 ACK 不重复计数 [`SEND-26`, L2]
- 仅复制模式不激活、不验证、不粘贴；仍隐藏面板一次 [`SEND-27`, system:test_selection_sender_combines_file_items_in_copy_only_mode，L2]
- 记录被并发刷新：`REFRESHED` → 重启验证，最多 3 次，仍持续变化 → `文件记录持续变化，请稍后重试` [`SEND-28`, L2]

### 8.4 多图片（≥2 条 IMAGE）

- 预检（三者缺一不可，全部在写剪贴板/隐藏/计数前判定）：`paste_after_selection=true`、存在原目标窗口、图片数 `≤20`；分别反馈 `批量发送图片需要开启“选择后自动粘贴”`、`未找到原目标窗口，无法批量发送图片`、`一次最多批量发送 20 张图片` [`SEND-29`, system:test_selection_sender_rejects_unsafe_image_batches_without_side_effects，L2]
- 不得转换为文件附件、内部图片路径或合成图；必须保持独立位图语义，按可见顺序逐张 `write → ACK → 目标核验 → verify → paste` [`SEND-30`, L2]
- 每张（**含最后一张**）粘贴触发后必须按批次启动时快照的 `image_batch_interval_ms` 预留消费等待，默认 100、范围 20–1000；等待结束后再次确认目标仍有效、当前负载未被覆盖；等待**不能**宣称目标已消费；最后一张等待结束前 `busy` 不得释放 [`SEND-31`, system:test_selection_sender_uses_snapshotted_image_batch_interval、test_selection_sender_keeps_busy_until_final_image_settle_finishes，L2]
- 批量中途修改设置只影响下一批（启动快照） [`SEND-32`, L1]
- 面板在首张 ACK 后只隐藏一次；目标只激活一次；每张各自写/验证/粘贴；每次粘贴后该条 `use_count+1`，重复回调不重复计数 [`SEND-33`, system:test_selection_sender_sends_image_batch_in_order_and_hides_panel_once，L2]
- 整批共用 **60 s** 预算；每个新写入/验证/粘贴/等待阶段开始及异步回调都检查；在途系统请求沿用自身硬超时，返回后停止批次，期间保持 busy [`SEND-34`, system:test_selection_sender_applies_one_deadline_to_the_whole_image_batch，L2]
- 失败即停：第 k 张失败后不再处理后续，反馈 `已触发 k/N 张图片粘贴；第 k+1 张图片发送失败：{reason}`；第一张写失败 → `已触发 0/N …` 且 0 计数、0 粘贴、0 隐藏（在首写 ACK 前） [`SEND-35`, system:test_selection_sender_image_batch_failure_stops_and_reports_progress、test_selection_sender_image_batch_reports_zero_progress_when_first_write_fails，L2]
- 检测到外部覆盖 → 直接停止批次且**不得重写**（避免覆盖用户新内容），保留外部内容；文案 `剪贴板已变化，已停止图片批次：{err}` [`SEND-36`, system:test_selection_sender_image_batch_does_not_rewrite_external_clipboard_before_paste，L2]
- 等待窗口内剪贴板变化 → 停止后续，已粘贴的计数与消息保留（例 `1/3`） [`SEND-37`, system:test_selection_sender_image_batch_stops_when_clipboard_changes_during_settle，L2]
- 成功反馈 `已触发 N/N 张图片粘贴`；迟到/重复回调用 generation 丢弃，不重复粘贴或推进 [`SEND-38`, L2]

### 8.5 混合类型多选

- 文本+图片、文本+文件、图片+文件（任意组合）→ 在写剪贴板、隐藏面板、增加使用次数之前**零副作用拒绝**，反馈 `一次批量发送只支持同一类型；请分别选择文本、图片或文件`，且当前可见选择保持不变 [`SEND-39`, system:test_selection_sender_rejects_mixed_multi_item_payloads、app:test_unsupported_multi_send_rejection_preserves_visible_selection，L1]
- 不得猜测转换方式、不得降级为单项发送 [`SEND-40`, L1]

### 8.6 单项文件验证与后台线程

- 单条文件发送前必须由后台线程重新 `stat`（GUI 线程不得执行可能阻塞的网络 `stat`）；`send()` 调用本身 `<100 ms` 返回，写发生在回调的 GUI 线程 [`SEND-41`, system:test_selection_sender_checks_file_paths_off_the_gui_thread，L2]
- 单条验证超时 **3 s** → `原文件验证超时，请重试`，释放 busy，忽略迟到结果；验证仍在途再次发送同一文件 → `原文件仍在验证，请稍后重试`；文本项不受影响可立即发送 [`SEND-42`, system:test_selection_sender_file_validation_timeout_releases_busy_and_ignores_late_result，L2]
- 并发验证上限 **2**；第 3 个挂起验证请求 → `后台文件验证繁忙，请稍后重试`；挂起任务不得占用全局线程池 [`SEND-43`, system:test_hung_file_validations_are_bounded_and_do_not_consume_global_pool，L2]
- 发送前已删除 / UI 残留已删除记录 → 删除并反馈 `原文件已不存在，已从历史移除`（`success=false`），不写剪贴板、不粘贴、不隐藏 [`SEND-44`, system:test_selection_sender_removes_file_item_deleted_before_send、test_selection_sender_rejects_row_already_removed_by_background_sweep，L2]
- 验证完成回调前记录被删 → 同上拒绝；记录被刷新 → 重新验证并使用最新记录写入（最多重试，最终成功反馈 `已复制到剪贴板`） [`SEND-45`, system:test_selection_sender_rejects_row_deleted_after_worker_validation、test_selection_sender_revalidates_row_refreshed_before_validation_callback，L2]
- 写失败且目标存在 → `无法写入系统剪贴板：{err}`，不隐藏/不计数 [`SEND-46`]
- Windows 目标焦点控件异重建：顶层恢复后在有界窗口（40/80/120 ms）内重试 `is_active()`；真正粘贴前仍要求焦点属于原根窗口与焦点进程；测试中第 3 次 `is_active` 才成功时仍必须粘贴 1 次并反馈 `已触发粘贴` [`SEND-47`, system:test_selection_sender_waits_for_async_windows_focus_recreation，L3]

### 8.7 面板与发送的接线

- 面板 `send_requested` 必须原样携带**完整选中集合**（可见顺序）与当前捕获目标，交由 sender 一次处理；不得在 UI 层裁剪成当前行 [`SEND-48`, app:test_application_routes_the_complete_panel_selection_to_sender，L2]
- 发送后刷新历史（使用次数变化）但不得跳顶/清空搜索；失败时保留选择与列表 [`SEND-49`]

---

## 9. 快捷键

### 9.1 双击修饰键状态机（macOS 默认）

- 420 ms 内完成两次“按下+松开”（左右修饰键等价）→ 只触发 1 次；例：`press ctrl_l@0.00, release@0.05, press ctrl_r@0.30, release@0.35` → 1 次 [`HOT-01`, system:test_double_modifier_state_machine_contract，L1]
- 不触发：自动重复（同一键连按两次不松开）、两次间隔超窗、长按、与其他键组成组合（`Ctrl+C`） [`HOT-02`, L1]
- 丢失普通键 release 后仍能恢复：先 `press("c")` 无 release，再完成两次 Ctrl → 必须触发 1 次 [`HOT-03`, system:test_hotkey_state_machine_recovers_from_a_missing_non_modifier_release，L1]
- 组合键模式：`ctrl+shift+v` 按下即触发一次；按住不放不重复；松开再按可再次触发；释放未知键不得崩溃；运行时 `configure("double:shift", 300)` 立即生效 [`HOT-04`, system:test_combo_state_machine_triggers_once_per_chord，L1]
- 双击间隔设置范围 `180–900 ms`，默认 420；超范围 clamp [`HOT-05`, L1]

### 9.2 监听生命周期（macOS / 非 Windows）

- 启动后 `is_running=true`；监听器 `IS_TRUSTED=false` 或启动抛异常 → 通过失败通道上报并保持不可用，不得崩溃 [`HOT-06`, system:test_hotkey_service_listener_lifecycle_and_failure，L2]
- 监听线程在启动后停止（`running=false`）→ `is_running` 立即变 `false`；线程已死但标志仍为 true（`is_alive()==false`）→ 同样判为不健康，供健康检查重启 [`HOT-07`, system:test_hotkey_service_detects_listener_that_stopped_after_start、test_hotkey_service_detects_listener_thread_that_died_with_running_flag，L2]
- 健康检查只在非 Windows 启动；停止后监听器必须被 stop 且 `is_running=false` [`HOT-08`, L2]
- 键名规范化：`Key.cmd_l → meta`；左右修饰键映射到同一语义 [`HOT-09`, L1]

### 9.3 Windows 全局热键

- 只允许 `RegisterHotKey + MOD_NOREPEAT` 注册并由独立宿主消费 `WM_HOTKEY`；不得安装 Raw Input、低级键盘 hook 或轮询 [`HOT-10`, release:test_windows_helper_smoke_uses_only_registered_combo_hotkeys，L4]
- 默认 `Ctrl+Shift+Space`；旧 `double:*` 在 Windows 无效并迁移，同时提示含“双修饰键”和“Ctrl+Shift+Space” [`HOT-11`, system:test_windows_services_use_supervised_native_workers，L2]
- 注册成功：宿主先发 `ready`，随后每次触发发 `hotkey`，事件含 `target_hwnd/target_thread_id/target_process_id/focus_hwnd/focus_thread_id/focus_process_id/foreground_granted`；`event_id` 从 1 单调递增，协议 `protocol=1`、`role=hotkey`、`session_id` 固定 [`HOT-12`, win-hotkey:test_json_protocol_emits_ready_heartbeat_and_hotkey_with_monotonic_ids，L1]
- 每次触发先快照前台窗口与真实焦点（`GetGUIThreadInfo`）；焦点为 0 时省略 `focus_*` 字段；快照失败按阶段降级（目标身份失败则只保留 target_hwnd + grant；其他失败保留 target 三件套） [`HOT-13`, win-hotkey:test_hotkey_context_omits_focus_fields_when_target_thread_has_no_focus、test_hotkey_context_focus_snapshot_failure_falls_back_to_top_level_target，L1]
- 键位映射：`Ctrl+, → VK 0xBC`、`Ctrl+/ → 0xBF`、`Ctrl+? → 0xBF+SHIFT`、`Ctrl+PgUp → 0x21`、`Ctrl+Del → 0x2E`、`Ctrl++ → 0xBB+SHIFT`；均带 MOD_CONTROL 与 MOD_NOREPEAT `0x4000` [`HOT-14`, win-hotkey:test_common_qt_custom_keys_map_to_register_hotkey，L1]
- 连续 250 次触发：250 条 hotkey 事件、250 次前台许可交接、最终注销且关闭宿主，无泄漏/漂移 [`HOT-15`, win-hotkey:test_register_hotkey_remains_stable_across_250_activations，L1]
- 500 ms 心跳（测试可注入 1250 ms 验证定时器创建）；启动握手 4 s、心跳 1.75 s 超时（生产值按规格）；超过即判定不健康并重建 [`HOT-16`, win-hotkey、win-workers，L1]
- 当前会话唯一互斥：已有实例 → 退出码 3，输出 fatal `already_active`，不建窗口；该错误可重试（等待旧宿主退出），不属于永久错误 [`HOT-17`, win-hotkey:test_existing_session_mutex_emits_fatal_without_creating_a_window、win-workers:test_stale_hotkey_mutex_is_retryable_but_registration_conflict_is_permanent，L1]
- 注册冲突 → 退出码 4，fatal `registration_failed`；非法组合 / 旧 double → 退出码 5，fatal `invalid_hotkey`；两者均不进入重启循环 [`HOT-18`, win-hotkey:test_combo_registration_failure_is_reported_without_restart_loop、test_invalid_custom_hotkey_is_reported_without_restart_loop，L1]
- 控制流：收到 `shutdown`（纯文本或 JSON）→ `PostMessage(WM_CLOSE)`；控制管道 EOF → 硬退出；父进程退出 → 硬退出（即使窗口线程卡住） [`HOT-19`, win-hotkey:test_host_control_reader_posts_close_for_shutdown_or_eof、test_parent_exit_uses_hard_exit_even_when_window_thread_is_stuck，L1]

### 9.4 应用层快捷键切换与回滚（Windows）

- 热键 ready 后才把候选写入 `_confirmed_windows_hotkey`；普通设置修改先持久化候选，等 ready 提交并清空回滚快照 [`HOT-20`, app:test_windows_hotkey_candidate_ready_commits_and_clears_rollback，L2]
- 候选注册失败且有上一个 ready 配置 → 恢复上一配置并重新注册，提示含 `已恢复上一个快捷键`；持久化也回滚 [`HOT-21`, app:test_windows_hotkey_registration_failure_rolls_back_to_last_ready_setting，L2]
- 恢复后的旧配置也失败 → 再退回内置 `Ctrl+Shift+Space` 一次；内置再失败只展示错误、不得默认→默认循环重启 [`HOT-22`, L2]
- 首次启动自定义组合冲突且无 ready 基线 → 直接回退内置，提示含 `已改用 Ctrl+Shift+Space`，持久化为内置 [`HOT-23`, app:test_initial_windows_custom_registration_failure_falls_back_to_default，L2]
- 注册成功事件与随后重复的失败展示必须去重：同一 fatal 只展示一次，后续独立失败仍要展示 [`HOT-24`, system:test_windows_hotkey_service_reports_ready_and_structured_registration_failure，L1]

### 9.5 面板内快捷键

| 动作 | macOS | Windows | 行为 |
| --- | --- | --- | --- |
| 全选 | `⌘A` | `Ctrl+A` | 选中当前 Tab 可见全部结果 |
| 收藏 | `⌘D` | `Ctrl+D` | 对选中项收藏（信号携带 id 集合与 true） |
| 取消收藏 | `⇧⌘D` | `Ctrl+⇧+D` | 对选中项取消收藏 |
| 删除 | `⌘⌫` | `Del` | 删除选中项 |
| 清空 | `⇧⌘⌫` | `Ctrl+⇧+Del` | 经确认后清空当前 Tab |
| 清空NF | `⌥⌘N` | `Ctrl+Alt+N` | 经确认后清空全部非收藏 |
| 设置 | `⌘,` | `Ctrl+,` | 打开设置 |

- 所有快捷键在搜索框焦点下必须由搜索框统一路由（事件过滤器/等价机制），不得要求先点列表；`⌘⌫` 在 macOS 上不得被解释为退格删字符 [`HOT-25`, ui:test_delete_shortcut_routes_selected_items_by_platform、test_panel_shortcuts_select_all_and_favorite_visible_results_from_search_focus，L2]
- 全选后收藏/取消收藏信号必须携带**当前可见顺序**的完整 id 列表（例 `("alpha-1","alpha-2")`） [`HOT-26`, L2]
- 清空/清空NF 必须先经应用内确认（不可用原生问号弹窗）；取消则无任何副作用 [`HOT-27`, L2]
- 空状态“清除搜索”后与右键菜单关闭后，焦点必须回到搜索框，且面板快捷键继续可用 [`HOT-28`, ui:test_empty_action_and_closed_context_menu_restore_the_permanent_search_focus，L2]

---

## 10. 平台策略

### 10.1 采集优先级与隐私

- 采集优先级：`FILES > IMAGE > TEXT`；同一剪贴板同时含三者时记录文件，且不得读取文本/图片数据 [`PLAT-01`, system:test_clipboard_capture_precedence_and_self_write、win-clipboard:test_hdrop_has_precedence_over_image_and_text，L1]
- 例外：表格应用（存在 `Biff*` 等表格标记）且含 `CF_UNICODETEXT` 时优先文本，保留 `\t` 与 `\r\n`（不保存样式/公式）；无表格标记时图片仍优先 [`PLAT-02`, win-clipboard:test_spreadsheet_unicode_text_precedes_excel_dib_preview、test_image_keeps_precedence_without_spreadsheet_marker，L1]
- HTML 表格回退 → 文本用 `\t` 分列、`\n` 分行；CSV 回退 → 支持引号内逗号，CRLF→LF；ANSI `CF_TEXT` 回退 → 截断于 NUL、保留尾部 CRLF [`PLAT-03`, win-clipboard:test_html_table_fallback_preserves_multiple_cells、test_csv_fallback_converts_rows_to_tab_separated_text、test_legacy_cf_text_fallback_records_plain_text，L1]
- 隐私格式：`org.nspasteboard.ConcealedType`、`ExcludeClipboardContentFromMonitorProcessing`、`ClipSoon.InternalWrite` 任一存在 → 忽略，不读取数据；`CanIncludeInClipboardHistory=0`（4 字节小端全 0）同样视为敏感，值为 1 时不敏感；`ExcludeClipboardContentFromMonitorProcessing` 优先级最高 [`PLAT-04`, system:test_sensitive_clipboard_opt_out_always_wins、test_clipboard_pause_secret_poll_and_write_formats、win-clipboard:test_private_marker_suppresses_payload_read，L1]
- 暂停采集（`capture_enabled=false`）→ 变化不落库；恢复后继续；自身 `write_item` 只写系统剪贴板、`use_count`/历史行数不变，且不得被再次采集 [`PLAT-05`, L2]
- 采集通知只记录 sequence 与来源窗口；`70 ms` 后读取；读取时 owner 未释放 → 指数退避重试，不得丢失最终内容；快速连续变化合并为**最新** sequence [`PLAT-06`, system:test_clipboard_capture_waits_for_owner_and_retries_without_losing_item、test_clipboard_capture_coalesces_rapid_changes_to_latest_sequence，L2]
- 延迟采集必须使用**变化通知时刻**的来源应用，而非读取时的前台应用 [`PLAT-07`, system:test_delayed_clipboard_capture_keeps_source_from_change_notification，L2]
- 图片采集异步解码，保留 alpha（例 alpha 136）；PNG 存储尺寸与像素一致 [`PLAT-08`, system:test_async_image_capture，L2]
- 图片写入磁盘/DB 前必须验证编码与尺寸；空/损坏数据不得入库 [`PLAT-09`]

### 10.2 剪贴板写入与验证

- 写入必须带请求 id 私有标记（macOS `application/x-clipsoon-request-id`）；验证 = sequence 相同 + 标记匹配；任一不匹配 → `剪贴板内容已变化` [`PLAT-10`, system:test_macos_clipboard_verify_requires_matching_sequence_and_request_marker，L1]
- 发送链路收到写 ACK 后才算写入成功；ACK 必须含正 sequence；重复/迟到/不匹配 request_id 的 ACK 一律忽略 [`PLAT-11`, system:test_windows_write_uses_broker_ack_and_never_qt_clipboard，L1]
- Windows 临时写失败（`clipboard_busy`/`verification_failed`/`close_failed`）允许以**同一 request id** 重放一次（最多 2 次尝试），重放前重建全部会话工件；仍失败则按错误码反馈 [`PLAT-12`, system:test_windows_transient_write_failure_replays_once_with_same_request_id、test_windows_transient_write_failure_never_retries_more_than_once，L1]
- 采集流水线繁忙/开始采集会抢占在途写入：重建宿主、丢弃旧 ACK、用同一 request id 重发，旧 manifest 必须被清理；预抢占与重放期间仍须保留恰好 1 次原生重放机会（不能因抢占吞掉唯一重试） [`PLAT-13`, system:test_windows_capture_event_preempts_inflight_write_and_ignores_late_ack，L1]
- 写入等待启动中的宿主时保留 request id，宿主 ready 后发送 [`PLAT-14`, system:test_windows_write_waits_for_starting_helper_and_keeps_request_id，L1]
- 验证：Windows 允许“同一内容、当前稳定 sequence”通过（内容身份 = owner + 标记 + 必需格式）；仅 sequence 变化不构成失败；内容身份不匹配（marker/owner/format 任一）→ 失败 [`PLAT-15`, system:test_windows_verify_accepts_broker_attested_current_sequence、win-clipboard:test_broker_verify_accepts_old_sequence_when_content_identity_matches、test_broker_verify_rejects_content_identity_mismatch，L1]
- 采集事件会 NACK 在途验证并忽略迟到结果；采集流水线繁忙时验证直接 NACK 不排队 [`PLAT-16`, system:test_windows_capture_event_nacks_inflight_verify_and_ignores_late_result、test_windows_verify_nacks_capture_pipeline_without_queueing，L1]

### 10.3 Windows 原生剪贴板宿主

- 独立进程通过原生 Win32 格式读写；UI 主进程不得调用 Qt MIME/OLE；文本 eager `CF_UNICODETEXT`，文件 `CF_HDROP + Preferred DropEffect(COPY=1)`，图片同时 eager `PNG + CF_DIBV5 + CF_DIB` [`PLAT-17`, win-clipboard:test_broker_eagerly_writes_png_dibv5_dib_marker_and_verifies_idempotently、test_broker_writes_files_and_directories_as_hdrop_with_effect_and_marker，L1]
- 所有格式使用非空可移动 `HGLOBAL/GHND` 全局内存、零初始化；不得依赖延迟渲染 [`PLAT-18`, win-clipboard:test_native_clipboard_allocations_are_moveable_and_zero_initialized，L1]
- `CF_DIBV5` 头：`biSize=124`、宽高、`planes=1`、`bpp=32`、`compression=0`、`sizeImage=0`，掩码 R `0x00FF0000`/G `0x0000FF00`/B `0x000000FF`/A `0xFF000000`、CSType `'Win '`（`0x57696E20`）；像素**自底向上 premultiplied BGRA**；例 `(10,20,30,40)` + `(50,60,70,80)` → 字节 `22,19,16,80, 5,3,2,40`；总长 `124 + 4*w*h` [`PLAT-19`, system:test_windows_bitmap_v5_payload_has_header_and_bottom_up_bgra_pixels、win-paste，L1]
- `CF_DIB` 由 DIBV5 头 40 字节 + 像素派生；旧 manifest 缺 `dib_*` 时自动派生 [`PLAT-20`, win-clipboard:test_broker_derives_eager_dib_for_legacy_protocol_one_image_manifest，L1]
- 三格式图片原始 32-bit 像素总量 `≤128 MiB`；超限拒绝，不得同时占满两个进程内存 [`PLAT-21`]
- 写入确认必须同时满足：`CloseClipboard` 成功、sequence 相对写前已推进、owner/request marker/必需格式全部验证通过；否则不得 ACK；`EmptyClipboard` 后格式提交失败 → 允许剪贴板为空，但必须明确失败，不得声称保留旧内容 [`PLAT-22`, win-clipboard:test_broker_initial_write_ack_requires_matching_request_marker、test_broker_initial_write_ack_still_requires_sequence_to_advance、test_broker_failed_format_write_clears_partial_transaction_and_never_acks，L1]
- 成功 ACK 的 sequence 必须是格式合成后的**稳定** sequence（读取 marker 导致 sequence 推进时，ACK 返回最终值且旧值被抑制） [`PLAT-23`, win-clipboard:test_broker_write_ack_returns_stable_sequence_after_format_synthesis，L1]
- manifest 必须限定在会话 IPC 目录内，路径穿越（`../manifest.json`）→ `manifest_error`，且不得打开剪贴板 [`PLAT-24`, win-clipboard:test_broker_rejects_manifest_outside_session_ipc_directory，L1]
- 会话/请求命名：`manifest-<session>-<seq>-<rand>.json`、`clip-<session>-<seq>-<rand>.png`、`write-png-<session>-<request>.*` 等；原子写、无 `.tmp` 残留；ACK 后清理全部 4 个工件（PNG/DIBV5/DIB/manifest）；采集 manifest 由后台任务消费：文本按 `source_app` 入库、图片解码入库，随后删除 manifest，epoch 已过期的任务丢弃且不落库（manifest 仍删除） [`PLAT-25`, system:test_windows_write_artifacts_use_session_scoped_atomic_manifest、test_windows_image_write_ack_cleans_all_prepared_artifacts，L1]
- 自身写回（含 `ClipSoon.InternalWrite`）→ 不打开剪贴板、直接记录 sequence 并输出 `ignored` manifest（reason `internal-write`） [`PLAT-26`, win-clipboard:test_host_skips_internal_write_without_opening_clipboard，L1]
- 采集读：打开失败 → `ClipboardBusyError` 且不 close、不读数据；打开成功后任何读取错误都必须 close；打开后 sequence 变化 → 重试（错误信息含 `旧 -> 新` 序号）；`CloseClipboard` 失败 → `ClipboardDataError` [`PLAT-27`, win-clipboard:test_open_failure_never_closes_or_touches_data、test_open_success_always_closes_on_read_error、test_sequence_change_after_open_is_retried_without_mislabelling、test_close_failure_is_reported，L1]
- 采集阶段心跳：`capture_started` 先于任何 `GetClipboardData`；`capture_materializing` 只在 close 之后；materializing 阶段允许后台心跳，测试注入 `3 s`（生产 `120 s`）超时后停止；完成后停止 [`PLAT-28`, win-clipboard:test_capture_started_precedes_any_get_clipboard_data、test_materialization_heartbeat_starts_only_after_clipboard_is_closed，L1]
- 宿主基线：无 `after_sequence` 时只记录当前 sequence、不发事件、不打开剪贴板；有 `after_sequence` 且当前已前进 → 70 ms 后采集；busy 重试 80/160/320 ms；新 sequence 到来重置 settle 为 70 ms 并更新 pending source；同一 sequence 不得重复发事件 [`PLAT-29`, win-clipboard:test_host_baselines_current_sequence_without_after_sequence、test_busy_retries_use_exponential_delays_and_new_sequence_resets_settle，L1]
- 原生操作硬超时 `10 s`（捕获/写入），转换落盘 `120 s`；超时必须杀掉并重建宿主，不得卡死主进程 [`PLAT-30`, win-workers:test_clipboard_native_capture_has_a_separate_bounded_timeout、test_clipboard_write_protocol_is_forwarded_and_has_a_bounded_native_timeout，L1]
- 孤儿 IPC 清理只保留活动会话（按 session id 前缀），删除旧 manifest/payload/临时文件 [`PLAT-31`, system:test_windows_ipc_cleanup_preserves_only_live_helper_sessions，L1]
- 宿主退出后剪贴板数据仍可读（eager 写入） [`PLAT-32`, release:test_windows_helper_smoke_exercises_eager_native_clipboard_formats，L4]

### 10.4 Windows 前台/焦点恢复

- 每次呼出时宿主在触发瞬间快照前台 HWND/TID/PID 与真实焦点 HWND/TID/PID，并尝试 `AllowSetForegroundWindow(parent_pid)` 交接前台许可 [`PLAT-33`, win-hotkey:test_default_hotkey_registers_and_emits_hotkey_and_heartbeat，L3]
- 面板激活：`IsWindow` 校验 → `ShowWindow(SW_SHOW=5)` → `BringWindowToTop` → `SetForegroundWindow` → 校验 `GetForegroundWindow == panel`；失败则调用一次性 helper（`--windows-helper=focus --mode panel --panel-hwnd … --panel-process-id …`），helper 超时 `1.5 s`，失败即 fail-closed [`PLAT-34`, system:test_windows_panel_activation_uses_and_verifies_foreground_window、test_windows_panel_activation_uses_one_shot_helper_on_denial、test_windows_focus_helper_timeout_fails_closed，L3]
- 目标激活：仅当窗口最小化才 `ShowWindow(SW_RESTORE=9)`；普通/最大化窗口不得改变尺寸状态，只做 `BringWindowToTop + SetForegroundWindow` [`PLAT-35`, system:test_windows_target_activation_preserves_non_minimized_window_state、test_windows_target_activation_restores_minimized_window，L1]
- 句柄复用防护：激活前后校验 `(thread_id, process_id)` 与快照一致；不一致（同 HWND 被复用）→ 拒绝激活 [`PLAT-36`, system:test_windows_target_rejects_reused_top_level_handle，L1]
- 焦点恢复：若快照有焦点窗口且当前焦点不匹配，helper 附加顺序为 当前线程 → 当前前台窗口线程 → 目标线程 → 焦点线程，逆序解除；解除失败重试 2 次并返回失败退出码，绝不谎报成功；第二次 attach 失败也必须先解除已附加队列 [`PLAT-37`, win-focus:test_target_activation_uses_short_lived_helper_queue_and_exact_focus、test_second_attach_failure_still_detaches_the_first_queue、test_detach_failure_is_retried_and_never_reported_as_success，L3]
- 焦点身份失效（焦点窗口根窗口已不属于目标）→ 在 attach 前返回 `EXIT_STALE_IDENTITY`，不做任何 attach/激活 [`PLAT-38`, win-focus:test_target_activation_rejects_stale_focus_identity_before_attach，L3]
- 跨进程嵌入焦点允许（焦点进程与目标进程不同，但必须是显式传入的精确身份） [`PLAT-39`, win-focus:test_target_activation_allows_exact_cross_process_embedded_focus，L3]
- 面板激活要求面板进程 id 匹配且窗口可见；隐藏面板拒绝激活（`EXIT_STALE_IDENTITY`） [`PLAT-40`, win-focus:test_panel_activation_validates_owner_and_never_shows_hidden_window，L3]
- 客户端异步重建焦点控件：顶层恢复后允许焦点在**同一根窗口、同一焦点进程**内变化并采纳新焦点 id；否则继续重试（40/80/120 ms） [`PLAT-41`, system:test_windows_target_adopts_recreated_focus_within_same_root，L3]
- 粘贴输入：单次 `SendInput` 批量提交 4 个事件：`Ctrl down (VK 0x11)`、`V down (0x56)`、`V up (flags 0x2)`、`Ctrl up (0x2)`；结构体大小 x64 `_WindowsInput=40`、`_WindowsKeyboardInput=24`；返回 4 才成功；返回 0 或部分（如 2）→ 第二次调用释放已按下按键并返回失败（调用次数 `[4,2]`） [`PLAT-42`, system:test_windows_paste_uses_one_checked_send_input_batch、test_windows_partial_send_input_fails_and_releases_keys、win-paste，L3]
- 鼠标主键状态必须识别两次轮询之间的短点击（`GetAsyncKeyState & 0x0001`），不只依赖“当前按下” [`PLAT-43`, system:test_windows_primary_button_detects_short_click_between_polls，L1]
- 外部点击隐藏（面板未取得前台也生效）：以初始前台 HWND 与面板 HWND 为基线；鼠标在面板外按下即隐藏；面板内按下不隐藏；`sync_primary_button(true)` 用于吞掉打开设置/菜单的点击边沿，之后需等到下一次按下才再次触发；`keep_open`（查看器/设置）期间不隐藏 [`PLAT-44`, app:test_windows_panel_guard_hides_on_first_outside_click_without_prior_activation、test_windows_panel_guard_tracks_activation_and_foreground_changes、test_windows_panel_guard_keeps_inside_click_and_can_sync_ignored_input、test_windows_panel_watch_keeps_main_panel_during_internal_preview，L2]
- 面板可见但非前台再次按快捷键 → 重新激活而不是隐藏；仅当面板确实在前台才隐藏（Windows） [`PLAT-45`, app:test_windows_toggle_reactivates_visible_background_panel_instead_of_hiding，L2]
- 呼出后无需点击即可输入与 Enter：面板显示后主动请求原生激活并等待成功；首次激活失败时不得被失焦逻辑提前隐藏，后续按快捷键重试 [`PLAT-46`, app:test_application_requests_verified_native_activation_after_show、test_hotkey_context_preserves_target_across_panel_activation_retry，L3]
- 热键上下文中的目标快照必须优先于“重新捕获”：`show_panel(context)` 只能用上下文里的 HWND/TID/PID 重建目标，不得再次调用 `capture_target`（测试中该调用会断言失败） [`PLAT-47`, app:test_hotkey_context_preserves_target_across_panel_activation_retry，L3]
- helper 启动命令必须含完整参数（mode/target-hwnd/target-thread-id/target-process-id/focus-hwnd/focus-thread-id/focus-process-id），并以 `timeout=1.5` 运行 [`PLAT-48`, system:test_windows_focus_helper_command_is_bounded_and_complete，L1]

### 10.5 Windows 纯文本兼容

- 只使用 `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` 监测前台切换；不得增加键鼠 hook 或轮询；只在“至少配置一个目标程序”时启用 [`PLAT-49`, system:test_windows_foreground_monitor_uses_event_hook_and_unhooks，L1]
- 进入目标程序 → 等待 `80 ms` → 重新核验当前 HWND 与完整可执行文件路径（`QueryFullProcessImageNameW`，不截断、关闭句柄）；路径比较大小写不敏感 [`PLAT-50`, system:test_windows_process_executable_uses_full_process_path_and_closes_handle，L1]
- 每次离开后重新进入最多转换一次；同一目标连续前台通知不重复转换 [`PLAT-51`, app:test_plain_text_compatibility_runs_once_per_target_entry，L2]
- 转换请求携带**当前 sequence**，只提交 `CF_UNICODETEXT + ClipSoon.InternalWrite`；`EmptyClipboard` 前再次核对 sequence，变化则 `source_changed` 失败且不改写；渲染源文本导致的合法 sequence 推进必须接受 [`PLAT-52`, system:test_windows_plain_text_compatibility_request_uses_current_sequence、win-clipboard:test_broker_plain_text_normalization_never_overwrites_a_newer_clipboard、test_broker_accepts_sequence_advance_caused_while_rendering_source_text，L1]
- 非文本、文件/图片、隐私格式、已带内部标记、新复制导致 sequence 变化 → 全部跳过，不得覆盖用户新内容；文本换行统一为 `\r\n` [`PLAT-53`, win-clipboard:test_broker_normalizes_rich_text_to_unicode_text_and_internal_marker、test_broker_plain_text_normalization_skips_private_content，L1]
- 转换不得自动 `Ctrl+V`、不得打开面板、不得双击历史、不得 `mark_used()`、不得改变排序 [`PLAT-54`]
- 采集流水线繁忙时兼容请求必须等待（不抢占），恢复后继续 [`PLAT-55`, system:test_windows_plain_text_compatibility_waits_for_capture_without_preemption，L1]

### 10.6 权限、启动项与目录

- macOS 辅助功能：`AXIsProcessTrusted()` 取状态；`request_accessibility_permission()` 调 `AXIsProcessTrustedWithOptions({prompt:true})`；打开系统设置 URL 含 `x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility`；返回是否已发起 [`PLAT-56`, system:test_macos_accessibility_status_prompt_and_settings_link，L2]
- Windows 不需要辅助功能权限：状态返回 `None`，请求返回 false；设置中只显示管理员权限说明 [`PLAT-57`, system:test_accessibility_permission_is_not_required_on_windows，L1]
- 授权完成后警告必须被清除（再次呼出时检查并 clear） [`PLAT-58`, app.py，L2]
- macOS 开机自启：写 `~/Library/LaunchAgents/com.clipsoon.app.plist`，`Label=com.clipsoon.app`、`ProgramArguments=[python, "-m", "clipsoon"]`（源码）或 `[ClipSoon 可执行文件]`（打包）、`RunAtLoad=true`；关闭删除文件；成功文案 `已开启开机自启动`/`已关闭开机自启动` [`PLAT-59`, system:test_macos_launch_at_login_writes_source_command_and_removes_it，L2]
- Windows 开机自启：`HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 值名 `ClipSoon`；源码运行使用 `pythonw.exe -m clipsoon`（`subprocess.list2cmdline` 引号规则），打包运行只含可执行文件路径；关闭删除值；删除不存在值不得报错 [`PLAT-60`, system:test_windows_launch_at_login_uses_pythonw_and_current_user_run_key、test_frozen_launch_at_login_command_only_contains_the_app_executable，L2]
- 启动项保存失败时设置必须保持原值并反馈原因；每次启动刷新已开启项的路径（源码/打包路径变化后仍正确） [`PLAT-61`, L2]
- 在 Finder/Explorer 中打开失败 → 返回 false，面板提示 `无法打开数据目录`；成功不提示 [`PLAT-62`, system:test_platform_reveal_failure，L1]
- 所有历史与设置只写本机应用数据目录：`history.sqlite3`、`images/`、`settings.json`；不得有网络请求或遥测 [`PLAT-63`]

### 10.7 启动器与子进程分派

- `--windows-helper=<role>` 必须在导入 UI/Qt 之前解析并分派；普通启动不加载 helper 模块 [`PLAT-64`, launcher:test_launcher_dispatches_helper_without_importing_the_qt_application，L1]
- 无 `--windows-helper` → 返回 `None`；出现多个 helper 标志（`--windows-helper=a --windows-helper=b`）→ 视为无效 `("", [])`，不得猜一个执行 [`PLAT-65`, launcher:test_windows_helper_request_is_parsed_before_the_ui，L1]
- 非 Windows 平台收到 helper 请求 → 退出码 `64`（用法错误），不得运行 [`PLAT-66`, launcher:test_launcher_rejects_helpers_outside_windows，L1]
- helper 参数必须原样透传（`--payload-dir` / `--ipc-dir` / `--after-sequence` / `--session-id` / `--parent-pid` / `--spec`/`--hotkey`） [`PLAT-67`, win-clipboard:test_frozen_helper_arguments_include_replay_cursor，L1]

### 10.8 子进程协议与健康判定

- 每条 JSON 事件必须校验 `protocol=1`、`role` 与当前角色一致、`session_id` 等于当前会话、`event_id` 相对上一事件严格递增；重复/旧 `event_id`、错误 role/session/protocol 一律丢弃；`fatal:true` 的 `error` 允许越过 event_id 规则接受 [`PLAT-68`, win-workers:test_worker_protocol_rejects_wrong_role_session_and_duplicate_events，L1]
- 健康判定按原因区分文案：进程已停止 → `进程已停止`；启动后 `4 s` 内未 ready → `启动握手超时`；ready 后 `1.75 s` 无活动 → `心跳超时`；原生读取超过 `10 s` → `原生剪贴板读取超时`；原生写入超过 `10 s` → `原生剪贴板写入超时`；转换落盘超过 `120 s` → `剪贴板内容转换落盘超时`；恢复活动后必须清除不健康状态 [`PLAT-69`, win-workers:test_worker_watchdog_distinguishes_startup_and_heartbeat_timeouts、test_clipboard_native_capture_has_a_separate_bounded_timeout、test_clipboard_write_protocol_is_forwarded_and_has_a_bounded_native_timeout，L1]
- 监督器收到结构化 fatal 时先转发原始 `message`、再发 `failed` 文案；永久错误（`invalid_hotkey`/`registration_failed`）停止重建，可重试错误（`already_active`/`startup_failed`）保持期望状态并按退避等待，同一 fatal 的配对失败只提示一次 [`PLAT-70`, win-workers:test_supervisor_emits_structured_fatal_error_before_display_failure、test_stale_hotkey_mutex_is_retryable_but_registration_conflict_is_permanent，L1]

---

## 11. 发布与打包

- 版本号 `1.1.12` 必须唯一来源、跨处一致：包元数据、README 的“当前发布版本：`v1.1.12`”、脚本文案 `v1.1.12`、产品规格底部提示；重写版改为 `package.json` + `tauri.conf.json` + `Cargo.toml` + 页面底部提示同源 [`REL-01`, release:test_release_version_is_consistent，L1]
- 标签发布工作流：`v*` 触发、`cancel-in-progress: true`、Windows x64 与 macOS arm64 两平台、`timeout-minutes: 30`、`MACOSX_DEPLOYMENT_TARGET=13.0`；产物名 `ClipSoon-<tag>-windows-x64.zip` / `ClipSoon-<tag>-macOS-arm64.zip`；`contents: write` 且 `gh release create` 上传 [`REL-02`, release:test_tag_release_workflow_builds_requested_platforms，L4]
- 兼容性矩阵必须覆盖 Windows + macOS 与受支持运行时版本；重写版须改为 Rust toolchain / Node / WebView2 版本矩阵，保留“同平台双架构 + lint + 测试”结构 [`REL-03`, release:test_python_compatibility_workflow_covers_supported_platform_matrix，L4]
- Windows 发布包保持 portable 目录形态（one-dir）且说明不可只拷贝单个 exe；若同时产出 one-file，必须保留运行时完整性检查/说明 [`REL-04`, release:test_windows_build_script_keeps_portable_runtime_contract_clear，L4]
- 打包冒烟必须覆盖：文本 `CF_UNICODETEXT`、文件 `CF_HDROP`、图片 `PNG + CF_DIBV5 + CF_DIB`、`verify_clipboard`/`verify_result`；粘贴 helper 真实触发 `WM_PASTE`；helper 退出后三种格式仍可读；超时 `20 s`；内置 `Win32 EDIT` 粘贴校验 [`REL-05`, release:test_windows_helper_smoke_exercises_eager_native_clipboard_formats，L4]
- macOS 构建产物必须为 `.app` 且最低系统 macOS 13；不得依赖 Python 运行时（重写后改为 Rust 静态链接 + WebView）；发布包不得包含测试数据 [`REL-06`]
- 旧文档契约必须保留的文案（重写版可改写但需在新文档中体现等价承诺）：多文本合并一次粘贴、文件稳定扁平化/去重/1000 上限、图片 ≤20 且非原子、`k/N` 进度、混合类型零副作用拒绝、`image_batch_interval_ms` 默认 100ms 且发送中修改只影响下一批、静态细线边框、不模拟 Enter、只报告“已触发粘贴” [`REL-07`, release:test_multi_send_contract_is_documented、test_static_panel_border_contract_is_documented，L1]

---

## 12. Python/Qt 实现依赖测试的迁移对照表

> 这些测试**不能照搬**：它们断言 Qt 类、QSS 字符串、QTest 事件模拟或 Python 运行时细节。重写时必须把“行为”重新表达为等价的新测试（Rust 单测 / React 组件测试 / Playwright E2E / Win32 mock 集成测试），而不是复刻旧实现。

| 旧测试依赖 | 涉及条目 | 为什么不能照搬 | 重写后的等价验证方式 |
| --- | --- | --- | --- |
| `pytest-qt` 的 `qtbot.mouseClick/keyPress/waitUntil/waitExposed` | `PANEL-*`、`SET-*`、`SEND-47` | 事件循环、控件坐标、焦点模型均为 Qt 特有 | Playwright 对 WebView 做真实鼠标/键盘/焦点断言；Rust 侧保留逻辑单测 |
| `QTest`/`QMouseEvent`/`QKeyEvent` 构造函数 | `PANEL-21/23/24/25/26/31`、`THEME-*` | 需要构造 Qt 原生事件对象，Web 端不存在 | `page.mouse`、`page.keyboard`、`dispatchEvent`；像素断言改用截图 + `pngjs`/Rust `image` 采样 |
| QSS 字符串正则（`re.search(r"#card \{...")`） | `THEME-06/07/09/10`、`SET-36/37` | QSS 是 Qt 专有样式语言 | 用 CSS 变量/Design Token 断言 DOM 计算样式（`getComputedStyle`）与截图色值；不要求字符串文本一致 |
| `QPalette` 颜色断言 | `SET-36/37`、`THEME-04` | Web 无 QPalette 概念 | 断言实际渲染像素（截图采样）或 `getComputedStyle` 结果 |
| `QWidget.grab().toImage().pixelColor()` 像素断言 | 所有 `THEME-*`、`PANEL-22/31`、`SET-36/38` | 截图 API 与 DPR 处理是 Qt 特有 | Playwright `screenshot({scale:'device'})` + 像素采样；磨砂材质可在 Rust/Canvas 渲染快照上做同点位采样 |
| `QStyleOptionButton` / `SE_CheckBoxIndicator` | `SET-17/21` | Qt 样式子元素枚举 | 以 DOM 复选框实际渲染尺寸与颜色断言；保持“方块小于文字高度”的约束 |
| `QThreadPool.globalInstance()` / `QRunnable` | `FILE-14`、`SEND-43`、`PANEL-45` | Qt 线程池语义 | 断言后台任务使用独立受限线程池/`spawn_blocking` 上限，且不占用共享池；用“人为阻塞任务 + 其他任务仍完成”验证 |
| `monkeypatch.setattr(ui_module.sys,"platform",...)` 平台注入 | 所有平台分支 | 通过改 Python 全局绕开平台 | Rust `#[cfg]`/运行时平台抽象 trait 注入 fake `Platform`，或将平台写入配置便于测试 |
| 注入 `sys.modules["pynput"]` / `ApplicationServices` | `HOT-06/07`、`PLAT-56` | Python 动态模块打桩 | macOS 使用 CoreGraphics/`AXIsProcessTrusted` 的真实 FFI + 可注入 trait；测试用 fake trait 实现 |
| `ctypes.windll` / `FakeNativeCall` / `FakeClipboardApi` | `PLAT-*`、`PLAT-19/34/37/42` | 直接伪造 Win32 函数 | Rust `windows` crate 调用封装在 trait 后，测试注入 mock；关键路径仍需 L3/L4 真机 |
| `plistlib` / 假 `winreg` | `PLAT-59/61` | Python 标准库解析 | 直接断言 plist 文件内容与注册表导出（或 mock registry trait）；保持字段/值完全一致 |
| `tomllib` 解析 `pyproject.toml` | `REL-01/03` | Python 打包元数据 | 改为解析 `package.json`/`tauri.conf.json`/`Cargo.toml`，保留“单一版本来源 + 一致性”断言 |
| `QApplication.inputMethod()` / `QInputMethodEvent` | `PANEL-26` | Qt IME 接口 | Playwright `page.keyboard` 无法直接模拟 IME，需 WebView2/WKWebView 原生 IME 集成测试或注入 composition 事件（`compositionstart/update/end`） |
| `QFontMetrics`/`pointSizeF()` 字体断言 | `SET-16/17`、`THEME-35/36` | Qt 字体度量 | `getComputedStyle().fontSize`（直接断言 px，禁止出现 pt）+ 布局尺寸断言；不要断言具体字体族在某些系统上存在 |
| `QDialog` 模态性 / `activeModalWidget()` | `SET-01/03` | Qt 模态窗口 | 断言 DOM 遮罩层存在、背景 `aria-hidden`/`inert`、无阻塞式原生模态 |
| `QSystemTrayIcon` 菜单 | `PANEL-70` | 托盘实现平台相关 | Tauri tray API 集成测试；文案与顺序断言 |
| `QTimer.singleShot` 内部延迟注入（`CapturingTimer`） | `SEND-31/34` | 直接替换 Qt 定时器 | 用可注入 Clock/调度器 trait，断言“快照值 + 调用顺序”，不要依赖真实等待 |
| 全局时钟 `time.monotonic` 替换 | `SEND-34`、`PANEL-63/66` | Python 全局打桩 | 注入 Clock trait；断言截止时间计算与过期行为 |
| `QRect`/`QPoint` 几何断言 | `PANEL-07/17/18/29/58` | Qt 坐标系 | DOM `getBoundingClientRect()` 断言等宽/居中/间距；允许亚像素误差 `≤1 px` |

### 12.1 迁移时特别容易漏掉的 Qt 行为

- **Qt 的 `WA_TranslucentBackground`、物理 mask、顶层 backing store** 在 WebView 中没有一一对应物；重写版应把这组断言转成“窗口圆角由系统/窗口管理器裁切、不得出现直角底色、不得使用透明分层窗口”的**平台级截图/真机检查**（`THEME-26/27/28`）。
- **QSS 中的 1 px 细线与半透明色** 在 WebView 中会受 DPR 取整影响；像素断言需固定 DPR=1 与 DPR=2 各跑一遍，并允许 `±1` 通道误差（旧测试对分隔线要求 `alpha>0`、对卡片边缘要求 RGB 差 `≤1`）。
- **Qt 的 `QLineEdit` 原生光标** 在 Web 端由浏览器绘制，无法禁用后自绘；重写版应改为“隐藏原生 caret + 自定义 caret 覆盖层”，并用截图在闪烁半周期采样验证（对应 `PANEL-31`、`SET-39`）。
- **Qt 的 `QMenu` 紧凑定宽** 依赖 `QFontMetrics`；Web 端用 `canvas.measureText` 或预置宽度表，但必须保留 0.2 节的定宽公式与“左右等距、上下小于左右”的视觉约束（`PANEL-58`）。
- **`QGraphicsDropShadowEffect` 不存在** 不等于“可以有阴影”：契约是**不得有投影**，重写版不得用 CSS `box-shadow` 替代（`THEME-08`）。

---

## 13. 覆盖矩阵与建议验收顺序

### 13.1 旧测试文件 → 本清单章节

| 旧测试 | 主要覆盖章节 |
| --- | --- |
| `test_core.py` | §1、§2、§3、§4（判定算法） |
| `test_ui.py` | §5、§6、§7、§9.5、§5.10 |
| `test_system.py` | §8、§9.1–9.2、§10.1–10.4、§10.6 |
| `test_app.py` | §5.9、§5.11、§5.13、§6、§8.7、§9.4、§10.4、§10.6 |
| `test_windows_clipboard_host.py` | §10.3、§10.5、§7.7 |
| `test_windows_hotkey_host.py` | §9.3、§10.4 |
| `test_windows_focus_host.py` | §10.4 |
| `test_windows_paste_host.py` | §10.4（SendInput） |
| `test_windows_workers.py` | §10.3（超时）、§10.8（协议/监督） |
| `test_launcher.py` | §10.7 |
| `test_release.py` | §11 |

### 13.2 建议验收顺序（先逻辑后像素）

1. **L1 纯逻辑**：§1、§2、§3、§4.1、§8.2/8.3/8.4 的纯函数部分、§9.1、§11 的版本文案。可用 `cargo test` + 前端 Vitest 快速回归。
2. **L2 UI 集成**：§5、§6、§7（非像素断言）、§8.1、§8.5、§9.5、§10.7。用 Playwright + Tauri 测试驱动。
3. **L3 原生**：§10.3、§10.4、§10.5、§10.8、§9.3。CI 用 mock trait，发布前必须真机。
4. **L4 真机/打包**：§11、§8.3/8.4 的实际目标应用粘贴、Windows 双平台磨砂、macOS 权限与启动项。

### 13.3 明确列为“不可省略”的 15 条红线

1. 相同内容去重且 `updated_at` 更新、`revision+1`，不新增行（`REPO-01`）。
2. 搜索精确分 `1_000_000`、公式三项权重 `5000/3500/1500`，且路径必须全局最优（`SEARCH-07/08`）。
3. 空查询保持仓储顺序，非空查询严格 `(score, updated_at, created_at, id)` 降序（`SEARCH-05/13`）。
4. 文件“确定缺失”只在“存储根可访问 + 二次子路径探测仍缺失 + 再次确认根可访问”时成立（`FILE-01/04/07`）。
5. 多文件记录任一缺失删整条，收藏也删（`FILE-09/10`）。
6. 文件批量发送：稳定扁平化去重、最终全量复核、10 s 总预算、1000 上限、任何失败在 write/hide/use_count 前停止（`SEND-20/21/22/23`）。
7. 图片批量发送：自动粘贴 + 原目标 + ≤20 三前提；逐张 write/ACK/verify/paste；每张（含末张）按快照间隔等待；末张等待结束才释放 busy；60 s 预算；失败 `k/N`（`SEND-29/31/34/35`）。
8. 混合类型多选零副作用拒绝（`SEND-39`）。
9. 多文本用 `\n`/`\r\n` 合并、无尾随换行、一次写入一次粘贴、不模拟 Enter（`SEND-13/14/11`）。
10. 写 ACK 之前不得隐藏面板、激活目标或 `Ctrl+V`（`SEND-01`）。
11. 设置 clamp 全表（`CORE-07`，见 1.2）。
12. 磨砂固定浅色、不得原生模糊/桌面采样；静态 1 px 边框、无投影（`THEME-01/08`）。
13. 磨砂选中 alpha `154` / 悬停 `42`、`blue-red >140` / `>100`、rim 与内侧 RGB 差 `≥8`（`THEME-13/22`）。
14. Windows `SendInput` 单批 4 事件、返回 4 才报“已触发粘贴”，部分提交释放按键（`PLAT-42`）。
15. Windows 热键只走 `RegisterHotKey + MOD_NOREPEAT`，失败回滚链：候选 → 上一 ready → 内置默认 → 仅提示（`HOT-10/21/22`）。

---

## 14. 备注：旧版已知实现细节（重写可选，不属验收契约）

以下为阅读旧代码时确认、但**不应**成为重写版强制约束的实现细节，仅供理解测试数值来源：

- 旧版 SQLite 使用 WAL + `synchronous=NORMAL`、单连接 + `RLock`；重写可改用 `rusqlite` 连接池/单写线程，但必须保留 revision CAS 与唯一索引语义。
- 旧版 macOS 采集走 `pynput` + `QClipboard` 轮询混合；重写版在 macOS 上可用原生 pasteboard 轮询/`NSPasteboard` 通知替代，但须保留“70 ms 延迟 + 去重 + 私有标记 + 自身写回忽略”。
- 旧版 Windows helper 通过 stdin/stdout JSON Lines 通信、`protocol=1`；重写版可用任意 IPC，但必须保留事件 id 单调、session/role 校验、心跳/启动超时、fatal 分类与重建语义。
- 旧版 `_FrostedSurface` 使用 `QVariantAnimation` 驱动指针柔光；重写版可用 CSS/Canvas 动画，但需满足 `THEME-15` 的强度约束与 `THEME-20` 的销毁恢复安全性。
- 旧版图标为代码绘制（单色语义图标）；重写版可用 SVG，但需保证 14 px 下清晰、单色、与文字基线对齐。

---

*本清单由旧版测试逐条提取；若重写版有意改变某条行为，必须在此文件记录“有意偏离（intentional divergence）+ 原因 + 新验收值”，否则视为回归。*

# 历史面板与剪贴板功能核对

> 这是 0.1.x 的对照基线。请在 [0.2.0 实现与验收记录](implementation.md) 查看最新进度。

对照 PasteDepot macOS 1.0.23（`46d83e5`）和 GGGclip 0.1.2（`2ff05af`）。本页依据两仓库代码、锁定版本的依赖源码和独立内存 SQLite 验证。未运行桌面应用，未接触真实剪贴板、历史库或备份。涉及系统权限、窗口焦点、拖放及跨平台的结论仍需对应系统实测。

**0.1.2 中风险最高的四项是误贴内容、暂停捕获被覆盖、旧预览误写新片段和未保存的 Markdown 丢失。** 日常操作中最明显的差异是追加复制只更新历史、外拖长文本被截断，以及全局快捷键隐藏后无法一起恢复辅助窗口。下表保留审计时的版本表现，后续修复单独标注。

P0 表示可能误写、误贴、丢失工作或违反用户的捕获选择，P1 表示常用流程改变或功能缺失，P2 表示细节、边界或性能风险。「新增」标明 GGGclip 独有的操作，优先级是修复建议。

表格最后一列按原版 → 新版列出文件和关键函数。Swift 文件在 [PasteDepot](../../PasteDepot-macOS/Sources/PasteDepot/) 或 [PasteDepotCore](../../PasteDepot-macOS/Sources/PasteDepotCore/) 中，Rust 文件在 [src-tauri/src](../src-tauri/src/) 中，前端文件在 [src](../src/) 中。

## 0.1.3 的改动

下表的行号均按 0.1.2 基线定位。链接指向当前文件，按函数名可定位新实现。当前版本的代码入口和验证结果见[总表](feature-audit.md)。

- H01 已在发送粘贴按键前增加变更检查。macOS、Windows 优先核对系统剪贴板变更计数，计数不可用时和 Linux 一样重新读取内容比较哈希。变更或无法确认时放弃回贴。目标轮询和防重入仍有差异。
- H02 改为只提交变更的字段，由 Rust 持锁合并最新设置。捕获和置顶变化也同步到设置窗口。字段合并有回归测试。
- H04、H21 已加未保存确认、保存中保护、保存成功通知主面板。H06 的追加编辑保护已加，追加超时和回写未完成。
- H27 文件卡片能显示文字节选、图片缩略图或媒体类型。链接预览可对照现有共享记录定位文件。视频首帧、卡片状态及右键快捷操作仍缺失。
- H43 增加空搜索框空格预览、回车回贴和重复按键保护。末行翻页和上下键体验仍有差异。

### 存储升级

**H03 已修复。** 在 [store.rs](../src-tauri/src/store.rs) 中，片段和分类都改用 SQLite 的 `AUTOINCREMENT`。删除后再新增不再复用刚删除的 ID。旧窗口保存已删除的片段会收到错误，追加会话遇到已删除的目标会新建记录。

- 首次打开时，`Store::open` 在事务中将本机库从版本 1 升至版本 2。已有记录和分类保留原 ID，继续关联图片、搜索索引、分类快照和设置。失败时回滚，保留原表与版本号。
- H54 涉及的版本标记有变化。本机库升级后与导出的备份版本不同。新导出的备份仍标为版本 1，支持导入原有版本 1 的备份，写入本机时重新分配新增记录的 ID。
- 改前在 Rust 回归测试中复现旧预览把新记录改写的问题，改后运行 `cargo test --locked --manifest-path src-tauri/Cargo.toml store::tests`，9 项通过。新增用例覆盖旧预览与追加、旧备份兼容、存量库升级和重开、外键校验失败回滚。所有数据库均为临时测试库。

## 一、需要先验证的风险

| 编号 | 情景 | PasteDepot | GGGclip 0.1.2 | 代码依据 |
| --- | --- | --- | --- | --- |
| H01 · P0 | 回贴等待期间剪贴板被改写 | 记录写入后的变更计数，最多轮询 16 次，每次间隔 25 ms。内容变更即取消，向目标进程投递按键，并以 `isPasting` 防重入。 | 写入后等 180 ms，仅核对前台目标，再模拟粘贴。等待时如果别的程序复制了 B，原本想贴的 A 可能变成 B。连续触发也没有覆盖整个回贴过程的互斥。 | `AppDelegate.swift` transfer、applyPaste → [commands.rs](../src-tauri/src/commands.rs) clip_copy、[platform.rs](../src-tauri/src/platform.rs) paste |
| H02 · P0 | 暂停捕获后改别的设置 | 面板和设置共用 AppModel。开关变更时只切对应状态。 | 设置窗保存时从整张表单读取开关，且没有订阅主面板的变更。开着设置窗从主面板暂停，再改卡片选项，原表单中的「捕获」可能被重新保存为开启。置顶也有同样问题。 | `SettingsView.swift`、`AppDelegate.swift` toggleListening → [main.ts](../src/main.ts) preferences、change、initializeAuxiliary，`commands.rs` apply_settings |
| H03 · P0（本轮已修复） | 删除片段后旧窗口仍开着 | 用 UUID 标识片段，按分类和 ID 查找，已删除时编辑会报错。 | 片段 ID 使用可复用的 SQLite 整数主键。删除最大 ID 再捕获后，新片段可能拿到相同 ID。旧预览仍可凭该 ID 保存至新文本，缩略图缓存和追加会话也只认数字 ID。已在内存库验证 ID 复用和误写路径。 | `HistoryStore.swift` capture、entry、editText → [store.rs](../src-tauri/src/store.rs) SCHEMA、append、edit，`main.ts` showPreview、thumbnail |
| H04 · P0 | 有未保存 Markdown 时关闭、切换预览或退出 | 保存中阻止关闭，已修改时询问继续编辑或放弃。打开另一项、退出也执行检查。 | 关闭直接销毁辅助窗，切换片段复用窗口并替换内容，托盘退出直接退出。未保存的编辑可能消失。磁盘文件变更检查只在点击保存时生效。 | `AppDelegate.swift` windowShouldClose、showPreview、applicationShouldTerminate → [main.ts](../src/main.ts) showMarkdown、modal、preview-item，`commands.rs` auxiliary、run |

## 二、捕获、追加与剪贴板写回

两版都支持暂停与恢复，跳过 macOS 的临时、隐藏和自动生成标记，识别文本、链接、颜色、图片、富文本和单个文件。都没有主动把启动前的内容补录为一条新历史。GGGclip 另检查 Windows 和 KDE 的部分排除标记。

| 编号 | 情景 | PasteDepot | GGGclip 0.1.2 | 代码依据 |
| --- | --- | --- | --- | --- |
| H05 · P1 | 追加复制 A、B 后直接粘贴 | 追加写入同一条记录，并在剪贴板仍未变化时把合并文本写回，粘贴得到两行。 | 数据库已有两行，但捕获函数更新记录后直接返回，系统剪贴板仍是 B。需主动再复制合并卡片。 | `AppDelegate.swift` capturePasteboard → [clipboard.rs](../src-tauri/src/clipboard.rs) capture、`store.rs` append |
| H06 · P1 | 追加会话结束与编辑 | 开启后 60 秒自动结束，可手动结束，追加中的条目暂时禁止编辑。暂停捕获时会话计时继续。 | 没有到期时间，手动结束或暂停捕获才清除。暂停时不能开启。追加中仍可编辑，旧预览保存可能覆盖刚追加的段落。 | `AppDelegate.swift` toggleAppend、tick，`AppModel.swift` saveEditedText → `commands.rs` toggle_append、apply_settings，`store.rs` edit |
| H07 · P1 | 连续快速复制、暂停边界 | 每 250 ms 检查变更计数，打开面板也检查。读取前后校验计数，暂停或恢复时更新基线和捕获代次。 | macOS 监听间隔 300 ms，通知队列容量 1。格式与各内容分次读取，中间没有复核变更计数。暂停前排队的事件和正在读取的内容没有代次检查，快速切换存在漏记或混合不同次复制的风险。 | `AppDelegate.swift` tick、capturePasteboard、toggleListening → `clipboard.rs` start、capture、read |
| H08 · P1 | 捕获失败与超限提示 | 写入异常会报告错误，等待 2 秒再尝试捕获。数据库打开失败时面板显示原因。 | 监听器创建或停止有提示，但读取上下文创建失败会直接返回。单次捕获错误被 `unwrap_or(true)` 转为刷新，不显示原因或重试。数据库初始化失败会使应用构建失败。 | `AppDelegate.swift` capturePasteboard，`AppModel.swift` connect → `clipboard.rs` start，`commands.rs` run |
| H09 · P1 | 回写后防止再次收录 | 写入临时标记和本应用元数据，用变更计数、原始图片标识和首选片段定位当前卡片。 | 仅在进程内忽略下一次内容相同且不超过 2 秒的通知。短时间内用户再次复制相同内容可能被忽略，延迟或转换后的回写可能被重新捕获。其他剪贴板工具也看不到原版的临时标记。 | `PasteboardAccess.swift` write、readOwnContent → `clipboard.rs` Writer::write、capture |
| H10 · P2 | 当前剪贴板虚线 | 即使暂停捕获，面板显示时也更新指示。纯文本可匹配有相同正文的富文本，优先标识主动复制的片段。 | 暂停时清除标识，默认按完整内容哈希比较。追加记录用独立标识，合并文本另行复制时也可能匹配不到。 | `AppModel.swift` currentCopyID，`PasteboardAccess.swift` matches → `clipboard.rs` capture、`store.rs` clip、append |
| H11 · P1 | 来源归属 | 优先采用经过校验的 `org.nspasteboard.source`，否则取前台应用。保存应用标识和名称。 | 只采读取时的前台信息。macOS 优先应用名，Windows 用进程文件名，X11 用窗口类名，Wayland 返回未知。后台应用复制或刚切换应用时可能归错来源。 | `AppDelegate.swift` pasteboardSource → `clipboard.rs` capture、`platform.rs` foreground |
| H12 · P1 | 仅含 RTF、RTFD 或 HTML | 将 RTF、RTFD 转成 HTML，并提取纯文本。仅含 HTML 时以 HTML 生成预览。 | 分别保存读到的 HTML 和 RTF，回写可带 RTF。没有 RTFD 转换，也不从 RTF 补正文。仅含富文本时卡片可能只显示「富文本片段」，正文搜索和追加受影响。 | `PasteboardAccess.swift` readAttributedText，`Clip.swift` ClipDraft.text → `clipboard.rs` read、Writer::write，`model.rs` preview |
| H13 · P1 | 图片格式与尺寸 | 明确识别 PNG、TIFF、JPEG、GIF，保存原始资产。回贴保留 PNG、TIFF，其他格式转 PNG。 | macOS 依赖只显式探测 PNG、TIFF，单独提供 JPEG 或 GIF 时可能漏收。捕获图像统一转 RGBA PNG，限制 4000 万像素和 48 MiB。回贴及导入解码还限制单边 12000 像素，可能出现能捕获但不能回贴的超长截图。 | `PasteboardAccess.swift` imageTypes，`Clip.swift` pasteboardImage → `clipboard-rs 0.3.6` platform/macos.rs has，`clipboard.rs` read、decode_image、encode_image |
| H14 · P1 | 文件引用 | 识别文件 URL 及旧式文件列表，限单个可读普通文件，保留符号链接路径，写回再次校验。 | macOS 依赖显式查询文件 URL。捕获只要求绝对路径且可转 UTF-8，写回允许现存目录或文件。文件已不可读、目录及旧式文件列表行为不同。 | `PasteboardAccess.swift` read，`Clip.swift` ClipDraft.file → `model.rs` Draft::file、`clipboard.rs` read、Writer::write |
| H15 · P1 | 色样与宽松颜色格式 | 能从 macOS 色样读 sRGB，支持裸 `336699ff`、`HEX: 003366`、百分比、空格分隔、全角等。 | 识别带 `#` 或 `0x` 的 HEX 及逗号分隔的整数 RGB 和 RGBA。无原生色样分支。旧备份中的部分颜色仍标为颜色但无法正确还原色块。 | `PasteboardAccess.swift` read、`ClipColor.swift` → `model.rs` color_value、`ui.ts` color |
| H16 · P2 | 链接与大文本 | 文本以 HTTP(S) 开头即可归链接，打开时再校验。剪贴板读取还支持 URL 类型。正文没有相同的硬性字节上限。 | 归类时就要求可解析、有主机且无空白。macOS 仅读字符串时缺少 URL 后备。正文限 8 MiB，HTML 或 RTF 超限时单独丢弃该表示。 | `Clip.swift` classify、browserURL，`PasteboardAccess.swift` read → `model.rs` web_url、MAX_TEXT，`clipboard.rs` read |
| H17 · P1 | 自动回贴目标与权限 | 持续跟踪最近激活的外部应用，权限不足时底栏可直接授权。 | 主要在启动和显示面板时记录目标，置顶面板常驻时目标可能过期。仅 macOS 主动请求激活，其他系统依赖焦点恢复。Wayland 仅支持手动粘贴。macOS 权限状态和入口在设置中。另有关闭自动回贴的选项。 | `AppDelegate.swift` appActivated、requestPastePermission → `commands.rs` show_panel、clip_copy，`platform.rs` activate、paste |
| H18 · P2 | 应用内部复制 | 启用捕获时，译文和共享链接进入历史，图片识别文字单独复制不入库。 | 共享链接主动入库。译文和识别文字都调用 `copy_text`，不主动入库。 | `AppDelegate.swift` copyPreviewText、recordCopiedText → `main.ts` sendText、`commands.rs` copy_text、write_text |

## 三、历史、分类与卡片

两版都有独立的分类快照、分类溢出菜单、重命名、置顶、删除、文本编辑和按需分页。默认保留 30 天，可选 7、14、30、90 天或不限。两版都只清理历史中到期且未置顶的记录，并在没有引用后回收图片。

| 编号 | 情景 | PasteDepot | GGGclip 0.1.2 | 代码依据 |
| --- | --- | --- | --- | --- |
| H19 · P1 | 同样正文先富文本后纯文本 | 非空正文相同即复用记录。再次复制纯文本时保留已有 HTML、名称与置顶。 | 类型、正文、HTML 和 RTF 共同计算去重标识。正文相同而格式不同可产生多张卡片。 | `Clip.swift` ClipDraft.text、`HistoryStore.swift` capture → `model.rs` Draft::hash、`store.rs` capture |
| H20 · P1 | 编辑后与已有文本相同 | 合并至已有片段，保留可用标题、置顶与顺序，选中合并后的记录。 | 直接更新唯一键，同分类有相同内容时 SQLite 报唯一约束冲突，编辑未保存。已在内存库验证。 | `HistoryStore.swift` editText、`AppModel.swift` saveEditedText → [store.rs](../src-tauri/src/store.rs) edit |
| H21 · P1 | 预览编辑后回到主面板 | 保存后刷新共享数据模型，选中项跟随编辑结果。 | `clipAction` 只调用当前窗口的 `load`。独立预览窗编辑时后端没有广播变更，主面板可继续显示旧内容，直到下次刷新。 | `AppModel.swift` saveEditedText → `main.ts` showPreview、clipAction，`commands.rs` clip_action |
| H22 · P1 | 「最近使用」顺序 | 仅历史按复制和回贴时间的较晚值排序，单纯点击「复制」不记回贴。 | 点击复制也写入使用时间。只要曾经使用过，就优先用旧的使用时间，后续重新复制不一定回到列表顶部。自定义分类同样受影响。 | `HistoryStore.swift` lastUsedAt、recordPaste、readPage → `commands.rs` clip_copy、`store.rs` used、page |
| H23 · P1 | 多条置顶及分类内顺序 | 最近置顶的排在前面。保存到分类按保存时刻打时间戳，新快照插在未置顶列表前端。 | 只保存置顶布尔值，组内仍按复制或使用时间排序。分类快照沿用原捕获时间，今天保存的旧片段可能在「今天」筛选中看不到。 | `HistoryStore.swift` setPinned、save、readPage → `store.rs` pin、save_to、page |
| H24 · P2 | 清理时机 | 启动、每天、修改保留期时清理。 | 启动、每小时、每次保存设置时清理，修改无关选项也会触发。 | `AppModel.swift` connect、changeRetention，`AppDelegate.swift` tick → `commands.rs` run、apply_settings |
| H25 · P1 | 分类名、图标与建议 | 允许 1 至 40 个字符，分类按 UUID 区分。自动模式在 15 个图标中按名称匹配，未命中时可用已授权模型推荐。 | 限 32，名称受 SQLite NOCASE 唯一约束，含内置「历史」。可手动选 6 个图标。自动仅四组正则匹配，未命中用文件夹。 | `HistoryStore.swift` categoryName、`CategoryIcon.swift`、`AppModel.swift` scheduleCategoryIcons → `store.rs` category、`main.ts` categorySymbol、categoryEditor |
| H26 · P2 | 保存到分类、删除及编辑入口 | 右键子菜单直达目标，当前分类禁用，禁止拖回原分类。片段删除无需确认。编辑纯文本有专用编辑表单。 | 另开选择框，不排除当前分类。重复保存可能显示成功但没有新增。删除片段要确认。编辑纯文本打开预览窗。 | `HistoryView.swift` clipMenu、`CategoryDropTarget.swift` clipID → `main.ts` chooseCategory、deleteClip、menuFor、renderSidebar |
| H27 · P1 | 文件卡片和共享链接 | 文件卡片按需显示文本、缩略图或媒体类型，可显示共享状态和发送情况。链接能定位原文件，文件菜单按状态提供时长、复制、暂停或继续。 | 文件卡片主要显示文件名，详情列没有文件共享状态。右键提供定位和生成共享链接，其他操作移到共享管理。历史里的分享链接缺原文件关联。 | `ClipCardPreview.swift` load、`HistoryView.swift` clipMenu、`AppModel.swift` sharedFilePath → `main.ts` cardBody、menuFor，`store.rs` COLUMNS |
| H28 · P2 | 文字预览和时间 | 预览合并空白，取前 180 个字符。超 16 KiB 的文本显示字节大小。当日相对时间，跨日显示含年份和秒的日期。 | 预览去首尾空白后保留换行，取前 500 个 Unicode 标量。详情按 SQLite 字符长度，24 小时内显示相对时间，之后显示月日时分。 | `Clip.swift` previewText、`ClipCard.swift` cardCaption、`ClipTimestamp.swift` → `model.rs` preview、`store.rs` COLUMNS、`main.ts` cardDate |
| H29 · P2 | 长列表和高速滚动 | 回收视野外的卡片，快速滚动时延迟解码，最多两个预览工作任务，缓存按数量和内存限制。 | 复用已有 DOM，但保留所有已加载卡片。图片按可见性请求，缓存 96 个，刷新上限 10000 条。无对应高速滚动暂停和解码并发限制，实际开销需量测。 | `HistoryGrid.swift` didScroll、`ClipCardPreview.swift` → `main.ts` renderCards、thumbnailObserver、load，`store.rs` page |

## 四、检索与日期筛选

两版都在分页前组合分类、内容类型、日期、来源和关键词，文本类型包含富文本。每页默认 50 条。GGGclip 已有今天、昨天、最近 7 天、最近 30 天和自定义日期范围，也有按日、按月选择界面。自定义范围均包含起止日期，以次日零点为上界。

| 编号 | 情景 | PasteDepot | GGGclip 0.1.2 | 代码依据 |
| --- | --- | --- | --- | --- |
| H30 · P1 | 按类型名和来源名搜索 | 索引中包含中英文类型名、标题、预览和正文，来源有独立筛选。 | 关键词索引增加来源名，未加入类型名。搜索「图片」或 `image` 不会仅凭类型命中。输入框和后端限制 300。 | `HistoryStore.swift` searchText → `store.rs` reindex、`commands.rs` list、`main.ts` query |
| H31 · P2 | Unicode 及短中文词 | 系统折叠大小写、重音和宽度。双汉字可走短词索引，长词走三元索引，再校验实际子串。支持取消旧查询。 | 采用 NFKD、去组合标记和小写。少于三个标量用 `instr`，较长词用 FTS5。旧请求只在前端丢弃结果，不会中断库内查询。 | `ClipSearchIndex.swift` candidates、`HistoryStore.swift` fold、page → `model.rs` fold、`store.rs` page、`main.ts` load |
| H32 · P1 | 输入后结果仍在刷新 | 检查结果与当前查询一致后才允许回贴、预览和键盘删除。 | 输入后等待 160 ms 再请求，旧卡片仍可操作。若快速双击，可能使用上一组结果。删除或保存只重新拉列表，来源候选可能暂时过期。 | `AppModel.swift` resultsAreCurrent、`AppDelegate.swift` transfer、handleKey → `main.ts` queueSearch、load、copySelected、clipAction |
| H33 · P2 | 分类切换与跨日更新 | 选择分类、新建分类、删除当前分类都会清空类型、日期、来源，保留关键词。监听日期与时区变化。 | 手动切换一致，新建与删除走 `refresh`，可能保留上一分类的筛选。日期每 30 秒和显示面板时校正。 | `AppModel.swift` selectScope、createCategory、deleteCategory，`HistoryView.swift` → `main.ts` changeScope、categoryEditor、refresh、checkDay |
| H34 · P1 | 来源筛选与图标 | 按应用包标识忽略大小写分组和匹配，按本地显示名排序，按包标识找图标。 | 按来源字符串精确区分，名称相同的应用可能合并，更名后可能分裂。macOS 按运行中名称或常用目录查图标，Windows、Linux 只有通用图标。 | `HistoryStore.swift` sources、`HistoryFilters.swift` SourceFilterPopover → `store.rs` sources、page，`platform.rs` source_icon |
| H35 · P1 | 图片内容搜索 | 默认开启本机 Vision 文字和常见物体、场景索引，显示进度。 | 默认关闭。需配置 Tesseract 和所需语言，只有文字识别。 | `AppModel.swift` imageSearchEnabled、`ImageRecognition.swift` → `model.rs` Settings::default、`smart.rs` start |
| H36 · P1 | 模型扩词和关闭后显示 | 开启有效模型后，本机模型或获准发送查询的云模型对至少两字符的搜索等待 650 ms 自动扩词并缓存。关闭后不连接模型索引。 | 本机模型也要求允许搜索，用户点击按钮才扩词，最多五项。关闭模型后已有摘要、分类和关键词仍保留在本地检索列与返回数据中。 | `AIIndexModel.swift` prepareSearch、activeIndexID，`AppModel.swift` currentQuery → `main.ts` smart-search、`smart.rs` related、`store.rs` reindex、page |

## 五、拖放、快捷键、窗口和托盘

| 编号 | 情景 | PasteDepot | GGGclip 0.1.2 | 代码依据 |
| --- | --- | --- | --- | --- |
| H37 · P1 | 把文本拖到其他应用 | 拖放携带完整正文，有 HTML 时附 HTML，有效网址另附 URL。拖动预览才截断。 | `text/plain` 写入 `clip.preview`。前后空白被去掉，超过 500 个标量的尾部被截断，缺 HTML 和 URL 表示。普通复制仍取完整正文。 | `ClipDrag.swift` pasteboardItem → [main.ts](../src/main.ts) ondragstart、[model.rs](../src-tauri/src/model.rs) preview |
| H38 · P1 | 向 Finder 或资源管理器拖图片和文件 | 文件提供原始文件 URL。图片携带原始数据并按需生成临时文件，使用专门的拖动缩略图。 | 只携带应用内片段 ID，外部文件管理器无法据此创建文件。图片可以从预览另存为 PNG。 | `ClipDrag.swift` ImageFileProvider、`ClipCardDragSource.swift` → `main.ts` ondragstart、preview-export |
| H39 · P1 | Windows 拖至分类 | macOS 原版使用本应用的原生拖放来源和分类目标。 | 分类依赖 HTML5 拖放，主窗同时启用 Tauri 原生文件拖放。锁定的 tauri-utils 2.11.1 在 `WindowConfig.drag_drop_enabled` 上注明 Windows 下两者冲突。此项需 Windows 实机验证。 | `CategoryDropTarget.swift` → `main.ts` renderSidebar、onDragDropEvent，`tauri.conf.json`、`tauri-utils/src/config.rs` |
| H40 · 新增 | 从外部拖入主面板 | 文件批量拖入主要用于共享管理。 | 主面板可把最多 256 个路径手动加入默认历史，包括目录。即使暂停自动捕获，这条独立导入路径仍可用。 | `AppDelegate.swift` shareDroppedFiles → `main.ts` initialize、`commands.rs` dropped_files |
| H41 · P1 | 全局键鼠快捷键 | 默认 ⌘⇧V。键盘、侧键、中键和键鼠组合可同时生效。录制期间暂时注销键盘快捷键。 | macOS 默认相同，Windows 和 X11 默认 Ctrl+Shift+V。只有一组键盘快捷键，允许清空。Wayland 关闭全局注册和录制。录制期间旧快捷键仍注册。 | `GlobalShortcut.swift` PanelShortcuts、setRecording → `settings.ts` bindShortcut、`commands.rs` set_shortcut、run |
| H42 · P2 | 可录制的键 | 需包含 ⌘、⌃ 或 ⌥，可录 Tab、删除和可打印符号，按键释放后保存。 | 允许仅 Shift 搭配其他键。限定字母、数字、功能键、空格、方向和回车。Tab 让焦点离开，删除键清空，按下时提交。 | `GlobalShortcut.swift` ShortcutDefinition、`ShortcutRecorder.swift` consume → `settings.ts` bindShortcut |
| H43 · P1 | 刚打开历史，焦点在搜索框 | 不在输入法组字时，上下键移动选中，回车回贴，搜索词为空时空格预览。选中末行向下可加载下一页。 | 搜索框内只有向下键进入列表，回车和空格不会直接操作卡片。卡片焦点下新增左右移动与复制快捷键。末行选择被限制在已加载记录内，翻页依赖滚动或按钮。 | `AppDelegate.swift` handleKey、`AppModel.swift` moveSelection → `main.ts` keydown、history.onscroll |
| H44 · P2 | 删除、关闭及菜单快捷键 | 普通删除键、向前删除均可删除非编辑中的卡片，避免长按重复操作。预览非编辑状态下空格或 Esc 关闭。⌘逗号打开设置。 | 卡片只监听 Delete，Mac 常用的 Backspace 不触发。辅助窗用 Esc 关闭。没有对应的空格关闭预览和 ⌘逗号设置入口。 | `AppDelegate.swift` handleKey、showPreview、installMainMenu → `main.ts` keydown、`commands.rs` run |
| H45 · P1 | 启动及失去焦点 | 以菜单栏辅助应用启动，按需创建历史。未置顶面板切到其他应用时隐藏，置顶回贴后仍保留。 | 主窗口默认可见，无对应的应用失活自动隐藏逻辑。自动回贴时即使置顶也先隐藏，成功后不恢复。 | `main.swift`、`AppDelegate.swift` applyHistoryPanelPin、applyPaste → `tauri.conf.json`、`commands.rs` run、clip_copy |
| H46 · P1 | 快捷键隐藏与恢复 | 以应用为单位隐藏和恢复此前窗口组合。重新打开「最近使用」时回到顶部。 | 任一窗口有焦点时逐窗隐藏，否则只显示历史。之前的设置、预览、共享窗口需单独重开。显示事件检查日期并聚焦搜索框，未重置最近使用列表。 | `AppDelegate.swift` toggleWindows、`AppModel.swift` refreshOnPanelOpening → `commands.rs` show_panel、`main.ts` panel-shown |
| H47 · P2 | 多屏位置、窗口层级 | 光标靠近边界时切到另一侧。上次位置按屏幕交叠和可用区域恢复。辅助窗优先贴靠主窗，设置窗失活时降低层级。 | 同有顶部、光标和上次位置。光标模式直接限制在右下可见边界，上次位置交给窗口状态插件。辅助窗居中，所有打开窗口同步置顶。 | `PanelPosition.swift` frame、`AppDelegate.swift` presentAuxiliaryWindow → `commands.rs` show_panel、auxiliary、apply_settings |
| H48 · P1 | 菜单栏或托盘 | 可直接暂停或恢复捕获、开始或结束追加。共享入口随开关隐藏，有活动共享时可全部停止。 | 固定为打开历史、共享管理、设置、退出。捕获和追加在主面板操作，停止全部需进共享管理。关闭共享后托盘入口仍在。 | `AppDelegate.swift` installStatusItem、updateStatusMenu → `commands.rs` run、`main.ts` capture |

## 六、备份与迁移

两版均通过 SQLite 快照导出、同卷暂存后发布、事务合并导入。图片随库保存，文件片段只保留原路径。两版不把系统凭据库里的密钥放入备份。成功导入后，来自其他系统的绝对路径仍可能无法打开。

| 编号 | 情景 | PasteDepot | GGGclip 0.1.2 | 代码依据 |
| --- | --- | --- | --- | --- |
| H49 · P1 | 分类合并和改名后重复导入 | 按 UUID 区分分类，同名的不同分类可共存。本地重命名后导入原备份保留现名。 | 当前和旧格式都按分类名合并。同名分类可被合为一组，改名后再导入可产生一个旧名称的新分类。原版存在名为「历史」的自定义分类时，整次导入会回滚。 | `HistoryBackup.swift` merge → [store.rs](../src-tauri/src/store.rs) merge_category、merge_current、merge_legacy |
| H50 · P1 | 追加记录的备份往返 | 保存原记录的独立标识，正文相同的不同追加会话可分开保留。 | 追加使用随机标识，但两种导入路径都按正文重新计算。不同会话可能合并，导入自己的备份也可能额外生成一条普通记录。 | `HistoryStore.swift` appendHash、`HistoryBackup.swift` merge → `store.rs` append、insert_imported |
| H51 · P1 | PasteDepot 元数据迁移 | 保留分类图标、快照位置、置顶次序、来源包标识和显示名、链接对应的文件路径。 | 导入时分类图标固定为文件夹，保留是否置顶但丢失先后顺序。来源只取名称或包标识之一，缺少共享原路径。超过 32 字的旧分类可导入但原名不满足编辑保存限制。 | `HistoryBackup.swift` entryColumns、merge → `store.rs` merge_legacy、category |
| H52 · P1 | 大片段和图像还原 | 导入时直接复制符合关联条件的原始图像及格式。 | 逐条解码再编码为 PNG。任一图片超过读取限额、格式不支持、缺少关联图片，或单项正文、HTML、RTF 超过 8 MiB，均可导致整个事务回滚。 | `HistoryBackup.swift` merge → `store.rs` imported_draft、`clipboard.rs` decode_image |
| H53 · P2 | 恢复保留天数 | 单独检查本机是否已有保留天数设置，有则保留本地值。 | 只要本机已有任意偏好记录就跳过恢复。仅修改过快捷键或卡片选项也可能阻止导入备份的保留期。 | `HistoryBackup.swift` merge → `store.rs` import、save_settings |
| H54 · P2 | 格式与有效性校验 | 仅接受原版扩展名和备份专用标记，先检查必需表及 SQLite quick_check。导出禁止覆盖活动库与日志。 | 导出 `.gggclipbackup`，选择器还接受 `.gggclipboardbackup` 和 `.pastedepotbackup`，原版不能反向导入。后端按文件、应用 ID 和版本判定，当前活动库与备份使用相同标记，缺同等的完整性预检。 | `HistoryBackup.swift` validate、export → `store.rs` open、export、import，`main.ts` settings-import |
| H55 · P2 | 操作反馈 | 备份中禁用重复操作并显示进度和最终结果。 | 按钮仍可点击，数据库锁串行处理，结果通过短时消息显示。 | `AppModel.swift` runBackup、`SettingsView.swift` → `main.ts` settings-export、settings-import，`commands.rs` backup_import、backup_export |

## 七、验证边界和推荐回归用例

以下为本轮修复前的结果。将 GGGclip 0.1.2 的建表、捕获和编辑 SQL 提取到空白内存 SQLite，使用虚构内容检查下列三种情形。

| 用例 | 内存验证结果 |
| --- | --- |
| H03 删除唯一记录后插入另一条，按旧 ID 保存修改 | 新旧 ID 均为 1。旧 ID 的更新修改了新记录。 |
| H20 将 A 改成同分类中已有的 B | 触发 `UNIQUE constraint failed: clips.category, clips.hash`。 |
| H22 A 上次使用在时刻 4，C 在 5 复制，A 在 6 再次复制 | 新版排序表达式把 C 放在 A 之前。原版取较晚时间的表达式把 A 放在 C 之前。 |

后续可在独立测试库中优先复现 H01、H02、H04，分别验证回贴期间外部复制不会被误贴、另一个窗口保存后捕获仍保持暂停、关闭和退出均保留未保存修改的选择。再用实际包含重名分类、追加记录和超长截图的测试备份做往返核对。拖放测试应分别检查 macOS、Windows、Linux 的内部归类与外部接收内容，尤其要比较带首尾空白的 501 字符原文。

可对照原版的 [回归用例清单](../../PasteDepot-macOS/Tests/PasteDepotCoreTests/Checks.swift)、[历史测试](../../PasteDepot-macOS/Tests/PasteDepotCoreTests/HistoryStoreTests.swift)、[剪贴板测试](../../PasteDepot-macOS/Tests/PasteDepotCoreTests/PasteboardTests.swift) 和 [备份测试](../../PasteDepot-macOS/Tests/PasteDepotCoreTests/HistoryBackupTests.swift)。GGGclip 已有的 [存储测试](../src-tauri/src/store.rs) 覆盖基本搜索、快照、追加、分页和精简版旧库导入，尚不足以证明以上系统交互和迁移边界已对齐。

# 智能功能、隐私、设置与桌面集成差异

> 这是 0.1.x 的对照基线。请在 [0.2.0 实现与验收记录](implementation.md) 查看最新进度。

对照 PasteDepot macOS 1.0.23（`46d83e5`）与 GGGclip 0.1.2（`2ff05af`）。本页根据源码追踪数据流、开关、异常分支和平台条件。未启动应用、调用模型或修改系统权限。表中风险描述的是代码允许出现的行为，不能证明用户数据已经外发。Windows 和 Linux 列出的行为仍需在目标系统验证。

**最需要处理的是意外发送内容的风险。** 在对照版本中，下载链接可能随自动索引发出，用户撤回授权后旧配置可能仍在运行，自动回贴还可能粘贴等待期间刚复制的内容。

**本轮修复范围**（下方差异表仍记录 0.1.2 基线）

- `smart.rs model_index_text/analyze` 在截断文本和组装请求前识别 GGGclip 与旧版 GGGclipboard 的 HTTP 和 HTTPS 链接。命中 `/s/〈32 位十六进制标识〉` 或其 `/download` 路由时，整条记录在本机标为「文件共享」，跳过模型请求。旧记录、重建任务、追加文字和已有 OCR 结果同样适用，无需原分享记录仍在。
- 本次保护针对自动索引中的文字，不检测尚无 OCR 的图片像素或二维码，不拦截用户主动翻译或提交的搜索词，也不能撤回早先发出的请求。不同服务若恰好采用相同链接格式，也会跳过分析。离线测试覆盖普通链接、相似路径、混合文本与超长文字中的分享地址。
- 对应 I17，`smart.rs recognize_preview` 与 `smart/vision.rs` 为 macOS 手动预览接入本机 Vision。简体中文、繁体中文和英语按系统偏好排序，macOS 13 及以上同时启用自动语言检测。系统识别失败时才按设置里的语言调用 Tesseract，空白图正常返回空文本。Windows、Linux 手动识别及所有平台的后台 OCR 仍需 Tesseract，本次未加入物体分类。
- 在未安装 Tesseract 的 macOS 15.7.4（Apple 芯片）上，使用程序绘制的中英文数字图片验证了 Vision 及预览识别入口，并验证空白图和损坏数据的不同返回值。未读取用户图片。可在 `src-tauri` 下运行 `cargo test --locked smart::vision -- --include-ignored` 复验，生成文字图需要 Swift 工具链。尚未在旧版 macOS、Intel Mac 或安装 Tesseract 的环境验证回退效果。
- I03、I21、I22 的模型翻译改为编辑器内浮层。启动前验证启用状态和模型配置，收到响应后再验证配置与凭据。支持 32 种目标语言、切换时重译和按捕获开关复制译文入库。系统翻译和原版语言推断仍缺失。用户明确点击翻译时可能向配置的服务发送正文。
- I23 的设置写入改为字段合并并同步捕获与置顶。I29 在发送按键前增加剪贴板变更检查。参考[总表](feature-audit.md)中的范围和未验证项。

**优先级说明**

- **P0** 涉及意外发送、授权失效或丢失用户输入，建议优先修复。
- **P1** 影响主要功能或常见操作。
- **P2** 涉及兼容性、提示、效率或少见边界。
- **保留** 表示已具备的能力或合理的平台扩展。

依据栏中，Swift 文件位于原仓库的 `Sources/PasteDepot` 或 `Sources/PasteDepotCore`，Rust 文件位于本仓库的 `src-tauri/src`，TypeScript 文件位于 `src`。函数名用于定位行为。各表先列用户影响较大的差异。

## 隐私、授权与凭据

| 编号与优先级 | 场景 | PasteDepot 原版 | GGGclip 0.1.2 | 依据 |
|---|---|---|---|---|
| I01 · P0 | 共享链接被自动分析 | 对有 `lanSharePath` 的本应用分享链接，只向模型发送「文件分享链接」。 | 单文件自动复制或手动复制链接时，如捕获已开启，完整的 `http://主机:端口/s/标识` 会作为普通链接入库。开启并授权云端索引后，模型可能收到地址和下载凭据。能否访问仍取决于网络限制与有效期。 | `AIIndexModel.swift input`、`AppDelegate.swift copyFileShareLink` → `share.rs create`、`commands.rs share_create/share_action/write_text`、`smart.rs analyze` |
| I02 · P0 | 撤回云端授权或暂停索引 | 关闭云端分析立即清除授权、搜索词许可并停止索引。修改配置会取消任务。 | 模型页所有开关都只修改草稿，关闭后需另点「保存」。只关授权、保留索引开启时，校验拒绝保存，旧配置仍生效。关闭窗口也会放弃草稿。后台请求在构造缩略图后未再次核对配置，完成后才检查能否写入。 | `AIIndexModel.swift setCloudApproval/restart` → `main.ts showSettings` 的 change 与 submit、`commands.rs apply_settings`、`model.rs endpoint`、`smart.rs analyze` |
| I03 · P0 | 已打开的翻译窗口沿用过期状态 | 发起与接收译文时都核对模型是否启用、配置是否一致及是否获准。 | 预览窗口初始快照决定能否打开翻译，已打开的译文页可再次点击。后端 `model_translate` 取最新模型，但未检查 `enabled`。若仅停用索引而保留授权，仍可能发送原文。更换已授权服务后，也可能将旧窗口里的内容发送到新服务。云端请求仍受 `cloudConsent` 校验。 | `AIIndexModel.swift translate` → `main.ts initializeAuxiliary/translateText`、`commands.rs model_translate`、`smart.rs translate/chat` |
| I04 · P1 | 授权内容与搜索词许可 | 保存配置后，单独确认模型、地址、重建和翻译会发送的内容及服务商留存风险。DeepSeek 有隐私政策链接。更换模型、地址、图片选项或云端密钥会清除搜索许可。 | 单个授权开关，无上述确认弹窗及政策链接。编辑配置时清除授权勾选，但保留搜索开关。新服务获准后，用户可直接手动发送搜索词，无需重新勾选搜索许可。 | `AIModelSettingsView.swift privacySettings/cloudApprovalMessage`、`AIIndexModel.swift clearCloudApproval` → `settings.ts settingsForm`、`main.ts showSettings`、`commands.rs apply_settings` |
| I05 · P1 | 关闭 AI 后的本地搜索 | 只在 AI 启用且有权处理时连接分析结果。关闭后不显示分类，也不匹配智能元数据。 | 摘要、关键词和分类永久拼入当前本地检索字段，关闭后仍可能命中。卡片看显示开关，预览看有无摘要。关闭 AI 不会清除当前已获取的扩词。 | `AppModel.swift currentQuery`、`HistoryStore.swift readPage` → `store.rs reindex/rebuild/page`、`main.ts cardBody/showPreview/queueSearch` |
| I06 · P1 | 凭据库锁定或不可用 | 按需读钥匙串，后台读取禁止交互。用户可用「测试连接」授权，成功后可重试索引。 | 启动时即尝试读取当前地址。凭据库访问出错会暂停模型请求，包括本可免密调用的本机服务。仅点「重试索引」不重新读取密钥。测试成功也不更新运行中缓存，解锁后需保存或重启。 | `CredentialKeychain.swift withAccess`、`AIIndexModel.swift client/testConnection` → `credentials.rs Preferences::load/save/model`、`commands.rs model_retry/model_test`、`smart.rs start` |
| I07 · P2 | 服务地址边界 | 识别 `localhost.`、整个 IPv4 回环段及 IPv6 回环，移除尾斜杠和重复的 Chat Completions 后缀。限制 URL 长度、空白和反斜杠。 | 本机只匹配 `localhost`、`127.0.0.1`、`[::1]`。完整端点以斜杠结尾时会保留该斜杠，可能被当成另一个凭据位置。两者都拒绝带凭据、查询或片段的 URL，非本机要求 HTTPS，禁止跟随重定向。 | `AIClient.swift AIModelConfiguration.init/isLoopback` → `model.rs service_url/local_model`、`credentials.rs account`、`smart.rs client` |
| I08 · 保留 | 按服务保存密钥 | 按基础地址使用 macOS 钥匙串，留空沿用。 | 使用规范化请求地址对应的系统凭据，macOS 钥匙串、Windows 凭据管理器、Linux Secret Service。省略密钥沿用，明确清除可删除。快照只回传有无密钥和错误，设置与备份不保存模型密钥。两个产品的凭据命名空间不同，原版密钥不会自动迁移。 | `AIIndexModel.swift AIModelKeychain` → `credentials.rs`、`commands.rs snapshot`、`store.rs export`、`Cargo.toml` |

## 智能索引、搜索与模型服务

| 编号与优先级 | 场景 | PasteDepot 原版 | GGGclip 0.1.2 | 依据 |
|---|---|---|---|---|
| I09 · P1 | 重建或换模型 | 索引有效时才允许重建，先取消旧任务。更换模型保留已有索引，历史模型索引迁移到共享索引。 | 常规换模型也会复用已有摘要。同哈希结果同步更新。重建按钮在停用时仍可点，确认后立即清空已有结果并提示已开始，实际要等开启后才处理。旧任务没有重建代次校验。 | `AIModelSettingsView.swift`、`AIIndexModel.swift rebuild`、`HistoryStore.swift mergeLegacyAIIndexes` → `settings.ts`、`commands.rs model_retry`、`store.rs reset_ai/set_ai` |
| I10 · P1 | 批量处理和失败恢复 | 连续处理待索引项，捕获后调度。网络、限流及部分服务错误退避，识别秒数及 HTTP 日期的 Retry-After。认证错误暂停并提示修正。 | 每处理一条再等 3 秒，按捕获时间倒序取首条。认证失败、无效 JSON 和超时都会自动重试，退避 10 至 900 秒，仅识别整数秒，最长按一天处理。持续失败的首条可能阻塞更旧的记录。 | `AIIndexModel.swift index/noteCapture`、`AIClient.swift complete/responseData/retryAfter` → `smart.rs start/chat`、`store.rs ai_job` |
| I11 · P1 | 搜索扩词 | 先返回本地结果。至少 2 字后等待 650 毫秒自动扩词，本机可直接用，云端另需许可。最多 8 个去重词，含缓存、失败冷却和取消旧请求。 | 本机和云端均需「允许发送搜索词」，再点主界面的智能搜索按钮。上限 200 字、最多 5 个词，按行拆分。输入改变后丢弃过期结果，但未主动取消请求或复用缓存。 | `AIIndexModel.swift prepareSearch/cache`、`AIClient.swift expandQuery` → `main.ts smart-search/queueSearch`、`smart.rs related`、`commands.rs list` |
| I12 · P1 | 分类图标推荐 | 自动图标先按名称本地匹配，未命中时可让已授权模型在允许列表中推荐。 | 只有本地规则与手选图标，没有模型推荐请求，也不会为此自动发送分类名。 | `AppModel.swift scheduleCategoryIcons`、`AIClient.swift categoryIcon` → `main.ts categorySymbol/categoryEditor`、`commands.rs category_save` |
| I13 · P1 | 测试连接与真实索引 | 用合成会议样本测试分析 JSON，启用图片时附合成图。测试不要求先授权发送剪贴板。 | 使用独立草稿，云端必须先勾授权。只发送固定文字，收到非空正文即视为成功，未验证图片支持或索引 JSON。两者均不取真实片段做测试。 | `AIClient.swift testConnection` → `credentials.rs connection_test_key`、`commands.rs model_test`、`smart.rs test/chat` |
| I14 · P2 | DeepSeek 与自定义服务 | DeepSeek 要求密钥、关闭思考、指定 JSON 输出，检查完成原因，响应上限 64 KiB。 | 有同样的 DeepSeek 地址与 `deepseek-flash` 预设。统一发送通用请求，未前置检查密钥、结束原因或指定 JSON，响应上限 512 KiB。索引按首尾大括号选取 JSON。 | `AIClient.swift complete/responseData` → `main.ts showSettings`、`smart.rs chat/analyze` |
| I15 · P2 | 文本分析范围 | 附片段类型、首选语言，取前 12,000 个 UTF-8 字节。纯文本为空可用 HTML。文件只给文件名。 | 取前 8,000 个 Unicode 字符，未单列语言、类型，纯富文本可能发空正文。文件用文件名预览。两种计量对长中文与长英文截断位置不同。 | `AIIndexModel.swift input`、`AIClient.swift analyze` → `model.rs Draft::preview`、`smart.rs analyze` |

## 图片识别与翻译

| 编号与优先级 | 场景 | PasteDepot 原版 | GGGclip 0.1.2 | 依据 |
|---|---|---|---|---|
| I16 · P1 | 图片文字和物体检索 | 默认开。Vision 识别简繁中文及英文，按偏好排序并自动检测。分类最多保留 8 个标签，带中英文别名，如「猫」「海滩」。 | 默认关闭。需另装 Tesseract 和语言数据，默认 `eng`，可设 `eng+chi_sim`。不提供本机物体与场景分类。 | `AppModel.swift init`、`ImageRecognition.swift recognizeText/classify` → `model.rs Settings::default`、`smart.rs recognize` |
| I17 · P1 | 预览提取文字 | 可按需单独识别，进度、无文字与错误均有反馈，可在图片和文字间切换。 | 仅在 OCR 已开或有缓存时显示可编辑的文字框，读取已有结果。没有手动触发识别或预览内实时回填。打开过早可能一直是空框，需重新打开。 | `ClipDetails.swift startRecognition` → `main.ts showPreview/initializeAuxiliary`、`store.rs detail` |
| I18 · P1 | 关闭发图后的图片分析 | 先用本机文字和标签，无缓存会主动提取，必要时用图片描述。图片编码不可用时可回退文字。 | 仅已有非空 OCR 的图片会参与文字分析。因此关发图且未启用过 OCR 时，图片通常被跳过。关闭 OCR 后仍可能用已有 OCR 进行 AI 分析。开启发图时用 1024 像素 PNG 缩略图并附已有文字，未见编码失败后的文字回退。 | `AIIndexModel.swift input/analyze`、`AIClient.swift jpegDataURL` → `store.rs ai_job`、`smart.rs analyze` |
| I19 · P2 | OCR 切换与积压 | 暂停时隐藏图片索引匹配，恢复后继续。连续处理，设置有已完成和总数。 | 同样按开关控制 OCR 列检索。每轮取最新一张，识别进程最长等待 45 秒，轮次间隔 3 秒。换语言只影响未处理图片，已有结果包括空串均不重算。 | `AppModel.swift updateImageIndex` → `store.rs image_job/page`、`smart.rs index_image/recognize/start` |
| I20 · P1 | 无模型时翻译 | macOS 14.4 至 14.x 有系统面板，15 及以上可选源语言与目标语言。在模型可用时仍可改用系统翻译。 | 只有模型路径，未开启时点击会提示先开大模型。没有系统翻译入口。 | `ClipTranslation.swift ClipTranslationButton/ClipTranslationPanel` → `main.ts translateText` |
| I21 · P0 | 翻译后保留编辑内容 | 翻译在弹层内，保留原文和 OCR 编辑器。复制译文时若捕获开启，会主动记入历史。 | 打开翻译会替换整个预览内容，没有返回原编辑器的路径，未保存的文字和 OCR 修订可能丢失。复制译文只写剪贴板，不主动记入历史。 | `ClipTranslation.swift control`、`AppDelegate.swift copyPreviewText` → `main.ts modal/translateText/sendText`、`commands.rs copy_text` |
| I22 · P2 | 目标语言与长度 | 模型翻译有 32 种语言选项，结合识别和首选语言选择，切换目标自动重译。上限 12,000 个 UTF-8 字节。 | 8 种目标语言，初始简体中文，记住上次实际提交的目标，需再点「翻译」。上限 24,000 个 Unicode 字符。 | `ModelTranslationPanel.swift languages/targetLanguage`、`AIClient.swift translate` → `main.ts translateText`、`smart.rs translate` |

## 设置页与窗口交互

| 编号与优先级 | 场景 | PasteDepot 原版 | GGGclip 0.1.2 | 依据 |
|---|---|---|---|---|
| I23 · P1 | 设置跨窗口同步 | 主面板和设置绑定同一份可观察模型。 | 设置窗口初次取快照，只有主窗口订阅历史变更。若在主面板切换捕获、置顶，再到已开设置里修改其他选项，整份表单可能把先前开关写回旧值。 | `SettingsView.swift PasteDepotSettingsView`、`AppDelegate.swift makeSettingsWindow` → `main.ts initializeAuxiliary/showSettings/savePreferences` |
| I24 · P1 | 设置中的索引进度 | 图片和 AI 都有已完成量、总量、状态。重试、重建按当前任务状态控制。 | 静态文字和重试时间来自快照，无总量或进度条。设置窗口未订阅后台进度变化，重新打开才能取到新状态。 | `SettingsView.swift imageIndexStatus`、`AIModelSettingsView.swift indexStatus` → `settings.ts settingsForm`、`smart.rs Status`、`main.ts initializeAuxiliary` |
| I25 · P1 | 卡片显示元素 | 七个显示开关和实时预览，文件卡片可显示共享状态、次数等。 | 七项开关和两张示例卡均有。详情开关虽标注共享状态，实际数据库列表只生成文字字数和图片尺寸，文件卡片没有共享信息。 | `HistoryCardView.swift caption/Sharing` → `settings.ts settingsForm`、`main.ts cardBody`、`store.rs COLUMNS` |
| I26 · P2 | 共享设置 | 默认时长从 15 分钟至一天的预设中选。网络变化时刷新。检查端口可区分本应用占用和可用。 | 增加 5 分钟和自定义 1 至 1440 分钟。设置页只在创建时查询网络。查询返回本应用已绑定的端口时也显示「可用」。 | `FileShareSettingsView.swift testPort`、`AppDelegate.swift startMonitoringFileShareNetwork` → `settings.ts durationOptions`、`main.ts showSettings`、`share.rs check_port` |
| I27 · P2 | 排序与保留 | 最近使用仅作用于历史，取复制和回贴两者较晚者。保留天数只有默认历史中未置顶内容受影响。 | 保留范围一致。最近使用同样影响分类，使用 `coalesce(used,captured)`，已用片段重新复制后仍可能按较早的使用时间排序。普通复制也会更新使用时间。 | `HistoryStore.swift readPage/recordPaste`、`AppDelegate.swift transfer` → `store.rs page/capture/prune`、`commands.rs clip_copy` |
| I28 · P2 | 语言与控件 | 原生 SwiftUI 控件与自定义样式结合，按系统偏好切换中英文。 | 同样有四页设置、整行开关、卡片复选框、可键盘操作的自定义下拉框。另存上次设置页。主要界面和状态消息为固定中文。 | `AppModel.swift tr`、`PanelAppearance.swift` → `settings.ts bindSettingsTabs/toggle`、`choice.ts`、`ui.ts` |

## 桌面集成与平台边界

| 编号与优先级 | 场景 | PasteDepot 原版 | GGGclip 0.1.2 | 依据 |
|---|---|---|---|---|
| I29 · P0 | 写入剪贴板到粘贴之间又发生复制 | 跟踪剪贴板变更计数，在等待目标应用时持续校验。检查失败取消自动粘贴。 | 写入后隐藏窗口、等待约 180 毫秒，确认前台目标后按粘贴快捷键。没有再次核对剪贴板内容，期间的新内容可能被贴到原目标。 | `AppDelegate.swift applyPaste` → `commands.rs clip_copy`、`platform.rs paste` |
| I30 · P1 | 键鼠快捷键 | 键盘和鼠标可同时生效，支持侧键、中键及组合。键盘须含 ⌘、⌃ 或 ⌥。录制时暂停现有快捷键响应。 | 仅一组键盘快捷键，可清空。录制允许仅用 Shift 作修饰键，按键限字母、数字、功能键、空格、回车和方向键。没有鼠标录制或全局鼠标监听。 | `GlobalShortcut.swift`、`ShortcutRecorder.swift consume` → `settings.ts bindShortcut`、`commands.rs set_shortcut/run` |
| I31 · P1 | 隐藏和恢复窗口 | 快捷键可成组隐藏并恢复原先可见窗口。历史未置顶时应用失焦隐藏，置顶后回贴保留主面板。 | 任一窗口有焦点时全隐藏，再按只显示主面板。未实现失焦自动隐藏。自动回贴会先隐藏调用窗口，未按置顶状态区别处理。 | `AppDelegate.swift toggleWindows/applyHistoryPanelPin/applyPaste` → `commands.rs show_panel/clip_copy/run` |
| I32 · P1 | 追加复制 | 追加会话有 60 秒期限。匹配条件满足时把合并后的内容写回系统剪贴板，并限制编辑正在追加的片段。 | 更新数据库中合并的文字，不把合并结果写回系统剪贴板。未见 60 秒超时或编辑保护，需要手动结束或暂停捕获。 | `AppDelegate.swift toggleAppend/tick/capturePasteboard` → `commands.rs toggle_append`、`clipboard.rs capture`、`store.rs append/edit` |
| I33 · P1 | 卡片拖出 | 系统拖放提供完整文字、URL、HTML、原文件 URL 或图片文件。 | 内部可拖入分类。外部文本使用 `clip.preview`，常规文本最多 500 字符，长文与长链接可能截断。无原生图片或文件外拖。 | `ClipDrag.swift pasteboardItem` → `main.ts cardList.ondragstart`、`model.rs Draft::preview` |
| I34 · P1 | 来源应用识别 | 优先读取剪贴板来源标识，否则用前台应用。按 bundle ID 筛选和查图标。 | 使用读取时的前台应用名，可能混合同名程序。macOS 从运行中应用或三个标准目录按名称查图标。Windows 用进程文件名，X11 用窗口类，二者缺原生图标。Wayland 不取前台应用。 | `AppDelegate.swift pasteboardSource`、`HistoryFilters.swift SourceFilterPopover` → `platform.rs foreground/source_icon`、`store.rs sources` |
| I35 · P1 | 托盘与未显示的窗口 | 菜单栏驻留，托盘可暂停、追加、管理和停止共享，按状态隐藏无效项。 | 托盘固定为历史、共享管理、设置、退出。缺暂停、追加、停止所有共享，关闭文件共享后托盘仍显示入口。 | `main.swift`、`AppDelegate.swift installStatusItem/updateStatusMenu` → `commands.rs run` |
| I36 · P2 | 位置与多屏 | 光标旁空间不足时翻到左侧或上方，根据可见屏幕适配上次窗口并调整尺寸。辅助窗口尽量排在主面板旁。 | 光标坐标偏移后限制到工作区。上次位置交由窗口状态插件，未见原版的屏幕重叠选择和边缘翻转逻辑。辅助窗口没有同等的左右避让。 | `PanelPosition.swift frame`、`AppDelegate.swift presentAuxiliaryWindow` → `commands.rs show_panel/auxiliary/run` |
| I37 · P2 | 特殊剪贴板格式与隐私标记 | 跳过隐藏、临时和系统生成项，自己写入时附临时标记。可识别原生色样，RTF 和 RTFD 可转 HTML。 | 检查同类标记并增加 Windows 与 KDE 提示。自身写入靠 2 秒内哈希匹配抑制回采。保留可读取的 RTF，未见单独的原生色样、RTFD 转换分支。 | `PasteboardAccess.swift read/write` → `clipboard.rs read/capture/Writer::write` |
| I38 · 保留 | macOS 辅助功能与升级 | 先检测发送事件权限，缺失时允许复制并提供授权操作。构建脚本可指定旧包，双向核对签名要求。 | 用 `AXIsProcessTrusted` 检查，设置页获焦时刷新授权状态并可打开系统设置。本机脚本自动查找旧包，验证新包满足旧包签名要求。CI 可走无签名预览分支，不能据此确认升级后保留权限。 | `AppDelegate.swift requestPastePermission`、`build-app.sh` → `commands.rs accessibility_granted/open_accessibility`、`main.ts showSettings`、`scripts/tauri.mjs prepareSigning` |
| I39 · 保留 | Windows 和 Linux 的回贴边界 | 本次对照原版仅覆盖 macOS，使用目标进程和原生事件。 | macOS 主动激活目标。Windows 和 X11 依赖系统恢复原焦点，目标不一致则退回手动粘贴。Wayland 分支不注册全局快捷键，也不获取回贴目标，使用系统粘贴。 | `AppDelegate.swift applyPaste` → `platform.rs activate/foreground/paste/wayland`、`commands.rs set_shortcut/clip_copy` |

## 建议的首轮验收

用隔离的测试配置、模拟服务和无敏感信息的样本验证，避免把真实剪贴板发给第三方。

1. 生成并复制一条测试分享链接。分别检查自动索引和手动重建的请求正文，确认没有分享地址、令牌或原文件路径。
2. 预览和设置同时打开。先取消云端授权，再排入新测试片段并点击旧翻译窗口。确认旧窗口不能继续投递，配置切换后搜索词许可也已重置。
3. 在自动回贴等待期间把剪贴板从样本 A 改为样本 B。确认回贴取消并给出提示，目标输入框不会收到 B。
4. 打开长文本预览，编辑后翻译再返回。确认草稿仍在。用同一长文本拖出，核对末尾字符。再检查图片、文件和超长链接。
5. 让模拟服务分别返回认证错误、限流、无效 JSON 和成功响应。检查索引进度、其他条目能否继续、手动重试及重建后旧结果是否覆盖新结果。

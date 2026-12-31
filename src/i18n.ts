// English UI copy follows the original macOS application. Keys are fixed labels.
const english: Record<string, string> = {
  钉到桌面: "Pin to Desktop",
  桌面卡片: "Desktop Cards",
  桌面卡片粘贴方式: "Paste from Desktop Cards",
  粘贴后恢复剪贴板: "Restore clipboard after pasting",
  合并复制: "Copy together",
  取消多选: "Clear selection",
  单击取消多选: "Click to clear selection",
  回收所选卡片: "Dismiss selected cards",
  回收所选桌面卡片: "Dismiss selected desktop cards",
  将所选钉到桌面: "Pin selection to desktop",
  "删除所选片段…": "Delete selected clips…",
  "请允许 GGGclip 使用辅助功能后再拖到钉钉": "Allow GGGclip to use Accessibility before dragging cards to DingTalk.",
  请拖到钉钉的输入框内: "Drop the cards in the DingTalk message box.",
  "钉钉输入位置已变化，已停止填入": "The input location in DingTalk changed. Paste stopped.",
  "选择无效，请重新选择卡片": "Select the cards again.",
  "所选图片总大小不能超过 96 MiB": "Select up to 96 MiB of images.",
  粘贴所选卡片需要辅助功能权限: "Allow Accessibility access to paste selected cards.",
  "当前 Wayland 会话不支持自动粘贴，请使用合并复制": "Use Copy together on Wayland.",
  "上一次回贴还未完成": "The previous paste is still in progress.",
  "合并内容不能超过 8 MiB": "The merged text cannot exceed 8 MiB.",
  部分片段没有可合并的文字: "Some clips have no text to combine.",
  找不到片段: "Item not found.",
  回贴目标已改变: "The active window changed. Paste canceled.",
  回贴目标未获得焦点: "The destination window did not gain focus.",
  桌面卡片粘贴需要辅助功能权限: "Allow Accessibility access to paste from desktop cards.",
  "当前 Wayland 会话不支持自动粘贴，请右键复制": "Right-click to copy. This Wayland session cannot paste automatically.",
  请先在目标应用中选中输入位置: "Click in the destination text field first.",
  "请退出旧进程并重新启动 GGGclip": "Quit the old version and reopen GGGclip.",
  "无法完整保留原剪贴板，已取消粘贴": "Paste canceled because the clipboard could not be fully preserved.",
  "剪贴板已变更，已取消粘贴": "The clipboard changed. Paste canceled.",
  无法恢复原剪贴板: "Could not restore the previous clipboard.",
  无法准备粘贴内容: "Could not prepare the item for pasting.",
  无法写入系统剪贴板: "Could not write to the system clipboard.",
  "系统剪贴板正忙，请稍后重试": "The clipboard is busy. Try again shortly.",
  无法创建临时剪贴板窗口: "Could not create a temporary clipboard window.",
  无法确认系统剪贴板状态: "Could not verify the clipboard state.",
  无法注册剪贴板格式: "Could not register the clipboard format.",
  "无法完整保留当前剪贴板，已取消回贴": "Paste canceled because the clipboard could not be fully preserved.",
  单击粘贴: "Click to paste",
  双击粘贴: "Double-click to paste",
  "无法绘制拖动卡片": "Could not draw the drag preview.",
  "无法生成拖动卡片": "Could not create the drag preview.",
  已钉到桌面: "Pinned to Desktop",
  显示桌面片段: "Show Desktop Clip",
  回收这张卡片: "Dismiss This Card",
  请先完成当前编辑: "Finish the current edit first.",
  全部回收: "Dismiss all",
  全部回收桌面片段: "Dismiss all desktop clips",
  已回收全部桌面片段: "Dismissed all desktop clips",
  "部分桌面片段未能回收，请重试": "Some desktop clips could not be dismissed. Try again.",
  "片段已更新，请确认内容后再点击": "This clip changed. Review it and click again.",
  "AI 分类": "AI Category",
  "AI 描述": "AI Description",
  "API 基础地址": "API Base URL",
  "API 密钥": "API Key",
  "HTTP 会明文传输 API 密钥和请求内容，请仅在可信网络中使用。":
    "HTTP sends your API key and request content in plain text. Use it only on a trusted network.",
  "请填写有效的 HTTP 或 HTTPS 模型服务地址": "Enter a valid HTTP or HTTPS model service URL.",
  "请填写有效的 HTTP 或 HTTPS 模型服务地址，不能含凭据、查询参数或片段":
    "Enter a valid HTTP or HTTPS model service URL without credentials, query parameters or fragments.",
  读取已有密钥: "Read Saved Key",
  已保存: "Saved",
  未读取到: "Not loaded",
  保存后清除: "Remove on save",
  留空保留已存密钥: "Leave blank to keep your saved key",
  "解锁系统凭据库并允许访问后可重试，无需重新输入密钥。":
    "Unlock your credential store and allow access, then try again. You don’t need to retype your key.",
  "DeepSeek 开放平台隐私政策": "DeepSeek Open Platform Privacy Policy",
  "GGGclip 备份": "GGGclip Backup",
  "可导入 GGGclip 和旧版 PasteDepot 的 Mac、Windows 备份。历史记录、分类和图片会与本机数据合并。":
    "Import GGGclip or legacy PasteDepot backups from Mac and Windows. History, categories and images merge with local data.",
  "Markdown 源码": "Markdown Source",
  "Markdown 预览": "Markdown Preview",
  "↑ ↓ 选择 · 空格预览": "↑ ↓ Select · Space Preview",
  上一年: "Previous Year",
  上个月: "Previous Month",
  上次关闭位置: "Last Closed Position",
  下一年: "Next Year",
  下个月: "Next Month",
  下载记录: "Download Activity",
  "下载设备需与本机位于同一 IPv4 子网。": "The downloading device must be on the same IPv4 subnet.",
  不限制天数: "Unlimited",
  不限日期: "Any Date",
  中断: "Interrupted",
  书签: "Bookmark",
  二维码: "QR Code",
  "仅显示文件开头，预览为只读。": "Showing the beginning of the file in read-only mode.",
  今天: "Today",
  代码: "Code",
  会议: "Meetings",
  会议备注: "Meeting Note",
  传输中: "Transferring",
  传输中断: "Interrupted",
  "简体中文 + 英语": "Simplified Chinese + English",
  "繁体中文 + 英语": "Traditional Chinese + English",
  "简繁中文 + 英语": "Both Chinese scripts + English",
  简体中文: "Simplified Chinese",
  繁体中文: "Traditional Chinese",
  英语: "English",
  语言代码: "Language codes",
  "内置中英文离线识别，无需安装语言包。其他语言需另装 Tesseract 和对应语言数据。":
    "Chinese and English work offline with the bundled engine. For other languages, install Tesseract and the corresponding language data.",
  "使用本机 Tesseract 识别图片中的文字。请安装对应语言数据。":
    "Recognize text with local Tesseract. Install the matching language data.",
  "使用本机模型时，剪贴板内容和搜索词可以留在这台电脑上。":
    "A local model can keep clipboard content and search queries on this device.",
  使用模型扩展搜索: "Expand Search with AI",
  保存: "Save",
  保存为纯文本: "Save as Plain Text",
  保存到分类: "Save to Category",
  保存到原文件: "Save to Original File",
  保存后删除已存密钥: "Save to remove the stored key",
  保存时清除该服务的密钥: "Clear this service’s key on save",
  保存端口设置: "Save Port Settings",
  停止: "Stop",
  停止传输: "Stop Transfers",
  停止全部: "Stop All",
  停止共享并移除记录: "Stop Sharing and Remove Entry",
  停止分享: "Stop Sharing",
  停止生成: "Stop Creating",
  允许云端分析: "Allow Cloud Analysis",
  "允许云端分析？": "Allow Cloud Analysis?",
  允许外网访问: "Allow External Access",
  "先填写并保存模型设置。": "Enter and save your model configuration first.",
  全局快捷键未注册: "Global Shortcut Unavailable",
  全部: "All",
  全部智能分类: "All AI Categories",
  全部来源: "All Sources",
  搜索来源: "Search sources",
  完成: "Done",
  没有匹配的来源: "No matching sources",
  共享中: "Sharing",
  共享功能: "Sharing Features",
  共享已暂停: "Sharing Paused",
  共享管理: "Manage Shares",
  共享网络: "Sharing Network",
  关闭: "Close",
  "关闭云端分析将立即暂停索引，并撤回发送搜索词的许可。":
    "Turning this off immediately pauses indexing and revokes permission to share search queries.",
  "关闭发图后，模型仍可收到本机识别的文字和标签。":
    "The model may still receive recognized text and image labels when image sharing is off.",
  关闭翻译: "Close Translation",
  关闭面板: "Close Panel",
  "兼容 OpenAI API 的服务（支持本机）": "OpenAI-Compatible Service (Local or Cloud)",
  内容类型: "Content Type",
  分享单个文件后自动复制链接: "Copy the Link After Sharing One File",
  分享已结束: "Share ended",
  分享时长: "Share Duration",
  分段发送: "Partial Transfer",
  分类: "Categories",
  分钟: "min",
  切换月份或选日: "Switch between months and days",
  刚刚: "Just now",
  删除: "Delete",
  删除分类: "Delete Category",
  "删除分类…": "Delete Category…",
  "删除分类？": "Delete Category?",
  删除片段: "Delete Item",
  "删除片段？": "Delete Item?",
  剪贴板备份: "Clipboard Backup",
  剪贴板片段: "Clipboard Items",
  加载更多: "Load More",
  卡片: "Cards",
  历史: "History",
  历史保留天数: "History Retention",
  历史排序: "History Sort Order",
  原文: "From",
  参考资料: "Reference",
  发送中: "Sending",
  发送图片给模型: "Send Images to Model",
  发送完成: "Sent",
  "发送搜索词给云端模型（可选）": "Share Search Queries with Cloud Model (Optional)",
  取消: "Cancel",
  取消置顶: "Unpin",
  "可选，保存到系统凭据库": "Optional, stored in the system credential store",
  名称: "Name",
  "启用后还会发送图片缩略图。": "The model will also receive image thumbnails.",
  启用大模型索引: "Enable AI Indexing",
  启用文件共享: "Enable File Sharing",
  "周五下午两点评审首页。": "Review the home page on Friday at 2 p.m.",
  回贴时自动粘贴: "Paste Automatically",
  固定位置: "Fixed Position",
  图标: "Icon",
  图片: "Image",
  图片已导出: "Image exported",
  图片文件: "Image File",
  图片索引: "Image Indexing",
  图片索引进行中: "Indexing images…",
  图片预览: "Image Preview",
  "在 Finder 中显示": "Show in Finder",
  "在 Finder 显示原文件": "Show Original File in Finder",
  "在本机识别图片文字和常见物体。关闭后暂停识别并隐藏图片内容匹配，重新开启后继续。":
    "Recognizes text and common objects locally. Turn off to pause indexing and hide image content matches. Turn on to resume.",
  在浏览器中打开: "Open in Browser",
  备份: "Backup",
  备份已导出: "Backup exported",
  复制: "Copy",
  复制分享链接: "Copy Share Link",
  复制失败: "Copy Failed",
  复制文件: "Copy File",
  复制文字: "Copy Text",
  复制时间: "Copy Time",
  复制译文: "Copy Translation",
  复制链接: "Copy Link",
  大模型: "AI Model",
  "大模型正在翻译…": "Translating with Model…",
  大模型索引: "AI Indexing",
  大模型翻译: "Model Translation",
  失败: "Failed",
  "字数、尺寸和共享状态": "Counts, Dimensions, and Sharing",
  存为纯文本: "Save as Plain Text",
  定位原文件: "Show Original File",
  定位文件: "Show File",
  实时预览: "Live Preview",
  富文本: "Rich Text",
  富文本片段: "Rich Text Item",
  "导入备份…": "Import Backup…",
  导出图片: "Export Image",
  "导出备份…": "Export Backup…",
  "尚未保存，当前仍在使用已保存的配置。": "Unsaved changes. The saved configuration is still in use.",
  局域网文件共享: "LAN File Sharing",
  工作: "Briefcase",
  已保存修改: "Changes saved",
  已保存到分类: "Saved to category",
  已保存到原文件: "Saved to the original file",
  已保存端口设置: "Port settings saved",
  "已保存，留空沿用此服务的密钥": "Saved. Leave blank to reuse the key.",
  已到期: "Expired",
  已加入相关搜索词: "Related search terms added",
  已发送: "Sent",
  已发送分段: "Partial data sent",
  已回贴: "Pasted",
  已复制: "Copied",
  已复制文字: "Text copied",
  已复制译文: "Translation copied",
  "已复制，自动回贴需要辅助功能权限": "Copied. Automatic paste requires Accessibility access.",
  "已复制，请切回原应用粘贴": "Copied. Switch back to the original app to paste.",
  已应用的端口: "Applied Port",
  "已开始的下载仍在传输。": "Downloads already in progress will continue.",
  已开始重建: "Rebuilding the index",
  已授权: "Access Granted",
  已暂停: "Paused",
  已清除密钥: "Key removed",
  已生成共享链接: "Share link created",
  已生成分享链接: "Share link created",
  已结束: "Ended",
  已置顶: "Pinned",
  已请求重试: "Retry requested",
  应用日期范围: "Apply Date Range",
  开启辅助功能: "Enable Accessibility",
  开始日期: "Start Date",
  当前分类没有匹配的片段: "No Matching Items in This Collection",
  "当前分类没有已知的来源 App": "No known source apps in this collection",
  当前剪贴板内容: "Current copied item",
  当前剪贴板轮廓: "Outline the Current Copy",
  当前局域网: "Current Local Network",
  "当前授权仅适用于已保存的模型，保存新配置后需重新授权。":
    "Approval only applies to the saved model. A new configuration needs separate approval.",
  "当前没有可用于共享的 IPv4 地址": "No IPv4 Address Available for Sharing",
  "当前没有可用的 IPv4 局域网": "No IPv4 network available",
  当前没有文件共享: "No File Shares",
  "录制中…": "Recording…",
  录制快捷键: "Record Shortcut",
  录制键盘快捷键: "Record Keyboard Shortcut",
  "侧键 1": "Side 1",
  "侧键 2": "Side 2",
  中键: "Middle",
  左键: "Left",
  右键: "Right",
  "点击鼠标…": "Click a mouse button…",
  鼠标快捷键未注册: "Mouse shortcut unavailable",
  "按住 ⌘、⌃ 或 ⌥ 再按一个键，Esc 取消": "Hold ⌘, ⌃ or ⌥ and press another key. Esc cancels.",
  "按住 Ctrl、Alt 或系统键再按一个键，Esc 取消": "Hold Ctrl, Alt or the system key and press another key. Esc cancels.",
  "按下侧键，或按住修饰键再点击中键。Esc 取消":
    "Press a side button, or hold a modifier and middle-click. Esc cancels.",
  "请在辅助功能中允许 GGGclip 使用鼠标快捷键": "Allow GGGclip in Accessibility for mouse shortcuts.",
  "中键已用于钉住和回收卡片。使用侧键或组合键唤出窗口需开启辅助功能权限。":
    "Middle-click pins or dismisses cards. Allow Accessibility access to open the panel with a side button or mouse shortcut.",
  "中键已用于钉住和回收卡片。可用侧键或组合键唤出窗口。":
    "Middle-click pins or dismisses cards. Use a side button or mouse shortcut to open the panel.",
  中键已用于钉住和回收卡片: "Middle-click is reserved for pinning and dismissing cards.",
  此组合已用于多选卡片: "This shortcut is reserved for selecting multiple cards.",
  此组合已用于打开右键菜单: "This shortcut opens the context menu.",
  此组合会同时触发键盘和鼠标快捷键: "This combination would trigger both your keyboard and mouse shortcuts.",
  此组合已用于复制: "This shortcut is reserved for Copy.",
  此组合已用于粘贴: "This shortcut is reserved for Paste.",
  此组合已用于剪切: "This shortcut is reserved for Cut.",
  此组合已用于全选: "This shortcut is reserved for Select All.",
  此组合已用于撤销或重做: "This shortcut is reserved for Undo or Redo.",
  此组合已用于打开链接: "This shortcut opens a link.",
  此组合已用于打开设置: "This shortcut opens Settings.",
  此组合已用于搜索: "This shortcut is reserved for Search.",
  此组合已用于保存: "This shortcut is reserved for Save.",
  此组合已用于关闭窗口: "This shortcut closes the window.",
  此组合已用于退出应用: "This shortcut quits the app.",
  "此组合是系统常用快捷键，请换一个组合": "This is a common system shortcut. Choose a different combination.",
  请在设置中录制快捷键: "Record shortcuts in Settings.",
  未知快捷键类型: "Unknown shortcut type.",
  "键盘快捷键无法注册，可能已被占用，请换一个组合":
    "This keyboard shortcut may already be in use. Try another combination.",
  录制鼠标快捷键: "Record Mouse Shortcut",
  "待翻译文本超过 12000 个 UTF-8 字节，请缩短后再试":
    "Source text exceeds 12,000 UTF-8 bytes. Try a shorter selection.",
  快捷键与回贴: "Shortcut and Paste",
  快速查看: "Quick Look",
  恢复捕获: "Resume Capture",
  "手机与电脑需连接同一局域网。": "Connect your phone and computer to the same local network.",
  打开原文件: "Open Original File",
  "应用已更新，请从菜单栏退出后重新打开 GGGclip":
    "The app has been updated. Quit from the menu bar and reopen GGGclip.",
  "已复制，请退出旧进程并重新启动 GGGclip": "Copied. Quit the old version and reopen GGGclip.",
  打开辅助功能权限设置: "Open Accessibility Settings",
  打开链接: "Open Link",
  扫码下载: "Scan to Download",
  拖入文件以生成局域网分享链接: "Drop files to create LAN share links",
  "按下组合键…": "Press a shortcut…",
  按内容类型筛选: "Filter by Content Type",
  按日期筛选: "Filter by Date",
  按智能分类筛选: "Filter by AI Category",
  "按智能分类筛选，": "Filter by AI Category, ",
  "按来源 App 筛选": "Filter by Source App",
  启动与历史: "Startup and History",
  开机自动启动: "Launch at login",
  "登录系统后在后台运行，不自动打开主界面。": "Run in the background when you sign in, keeping the main window closed.",
  "请先将 GGGclip 拖到「应用程序」并从那里打开，再设置开机启动":
    "Move GGGclip to Applications and open it there before setting up launch at login.",
  无法读取开机启动状态: "Could not check whether GGGclip starts at login.",
  "无法更改开机启动设置，请检查系统登录项权限": "Could not change this setting. Check your system’s login item permissions.",
  此操作仅适用于设置窗口: "This action is only available in Settings.",
  捕获剪贴板: "Save Copied Items",
  捕获已暂停: "Capture Paused",
  捕获选项: "Capture Options",
  提取文字: "Extract Text",
  搜索图片内容: "Search Image Contents",
  搜索智能分类: "Search AI Categories",
  搜索片段名称或内容: "Search Items",
  收藏: "Star",
  放弃修改: "Discard Changes",
  "放弃修改？": "Discard Changes?",
  数据与隐私: "Data & Privacy",
  文件: "File",
  文件下载二维码: "File Download QR Code",
  文件共享: "File Sharing",
  文件共享管理: "File Share Management",
  文件夹: "Folder",
  文本: "Text",
  文档: "Document",
  新建分类: "New Category",
  "无法生成二维码，可复制分享链接。": "Couldn’t generate a QR code. Copy the share link instead.",
  日期: "Date",
  日期范围: "Date Range",
  星标: "Star",
  昨天: "Yesterday",
  显示下载二维码: "Show Download QR Code",
  显示元素: "Visible Elements",
  显示原文件: "Show Original",
  智能索引进行中: "Indexing items…",
  "暂不支持在窗口中预览此文件。": "This file cannot be previewed in this window.",
  暂停捕获: "Pause Capture",
  暂无下载记录: "No Downloads Yet",
  暂无待处理图片: "All images indexed",
  暂无待处理片段: "All items indexed",
  暂无智能分类: "No AI Categories",
  暂无相关搜索词: "No related terms",
  暂无记录: "No Items",
  更多: "More",
  更多分类: "More Categories",
  "最近 30 天": "Last 30 Days",
  "最近 7 天": "Last 7 Days",
  最近使用: "Recent Use",
  最近复制: "Recent Copy",
  "有效时间（分钟）": "Duration (minutes)",
  服务商: "Provider",
  未保存: "Unsaved",
  未共享: "Not shared",
  未知来源: "Unknown Source",
  未设置: "Not Set",
  未识别到文字: "No text found",
  "本机 TCP 端口": "Local TCP Port",
  "来源 App": "Source App",
  "来源 App（图标和名称）": "Source App Icon and Name",
  查看图片: "Show Image",
  查看富文本源码: "View Rich Text Source",
  查看文字: "Show Text",
  检测端口: "Check Port",
  模型名称: "Model Name",
  模型服务: "Model Service",
  模型设置已保存: "Model settings saved",
  "正在保存，请稍候": "Saving changes…",
  正在提取文字: "Recognizing text…",
  正在测试连接: "Testing connection",
  "正在测试连接…": "Testing connection…",
  "正在生成…": "Creating…",
  "正在生成链接…": "Creating Link…",
  "正在翻译…": "Translating…",
  "正在读取…": "Loading…",
  "正在读取历史…": "Loading history…",
  正在读取文件: "Loading file…",
  正在读取片段: "Loading item…",
  正在追加复制: "Appending Copies",
  "正在追加复制，结束后再编辑": "Stop appending copies to edit",
  "此文件无法在内置播放器中播放。": "This file can’t play in the built-in player.",
  "测试只发送生成的会议样本和示例图片，不会发送剪贴板内容。":
    "The test sends generated meeting notes and a sample image. It never sends clipboard data.",
  "测试只发送生成的会议样本，不会发送剪贴板内容。":
    "The test sends generated meeting notes only. It never sends clipboard data.",
  测试连接: "Test Connection",
  "淡色底表示选中。": "The tinted background marks selection.",
  清理已结束: "Clear Ended",
  清除: "Clear",
  清除快捷键: "Clear Shortcut",
  清除搜索: "Clear Search",
  "清除现有智能索引并重新分析所有片段？已有片段会重新发送到当前模型。":
    "Clear the existing smart index and analyze all items again? Existing items will be sent to the current model again.",
  清除鼠标快捷键: "Clear Mouse Shortcut",
  片段内容: "Item Content",
  片段操作: "Item Actions",
  片段预览: "Item Preview",
  生成共享链接: "Create Share Link",
  生成分享链接: "Create Share Link",
  生成局域网分享链接: "Create LAN Share Link",
  生成新链接: "Create New Link",
  生成链接失败: "Couldn’t Create Link",
  用手机扫码下载: "Scan to Download",
  留空使用此地址已保存的密钥: "Leave blank to reuse this address’s stored key",
  "确定删除选中的片段？": "Delete the selected item?",
  确认: "Confirm",
  移除: "Remove",
  移除共享记录: "Remove Share Entry",
  空文件: "Empty File",
  窗口始终置顶: "Keep Window on Top",
  窗口弹出位置: "Panel Opening Position",
  "端口留空时由系统分配。": "Leave the port blank to let macOS assign one.",
  等待索引: "Waiting to Index",
  等待识别: "Waiting",
  粘贴: "Paste",
  系统翻译: "System Translation",
  索引进度: "Index Progress",
  "细虚线表示当前剪贴板内容。": "The dashed outline marks the item you can paste now.",
  终止: "Stop",
  结束日期: "End Date",
  "结束日期须等于或晚于开始日期。": "End date must be on or after the start date.",
  结束追加复制: "Stop Append Copy",
  继续: "Continue",
  继续共享: "Resume Sharing",
  继续编辑: "Keep Editing",
  继续预览: "Keep Previewing",
  编辑: "Edit",
  编辑分类: "Edit Category",
  "编辑分类…": "Edit Category…",
  编辑纯文本: "Edit Plain Text",
  "编辑纯文本…": "Edit Plain Text…",
  置顶: "Pin",
  置顶图标: "Pin Icon",
  置顶面板: "Pin Panel",
  翻译: "Translate",
  "能访问转发端口并持有有效链接的人可以下载。外网使用转发地址和端口，保留链接路径。":
    "Anyone with a valid link who can reach the forwarded port can download. Use the forwarded address and port and keep the link path.",
  自动: "Automatic",
  自动回贴需要授权: "Automatic paste requires permission.",
  自动模式将由系统分配端口: "The system assigns a port automatically.",
  "自动模式由系统分配可用端口。": "In automatic mode, the system selects an available port.",
  "自定义…": "Custom…",
  自定义分享分钟数: "Custom duration in minutes",
  "自定义时长（分钟）": "Custom Duration (minutes)",
  自定义范围: "Custom Range",
  视频: "Video",
  "设定保留天数时会清理到期的未置顶历史。选择「不限制天数」可保留全部历史。":
    "With a day limit, expired unpinned history is removed automatically. Choose Unlimited to keep all history.",
  设置: "Settings",
  设置分类: "Settings Categories",
  设置和密钥已保存: "Settings and key saved",
  识别结果: "Recognized Text",
  识别语言: "Recognition Language",
  译为: "To",
  "请先保存模型设置。": "Save the model configuration first.",
  "请在「数据与隐私」中允许云端分析。": "Enable cloud analysis under Data & Privacy.",
  调整源码与预览宽度: "Resize Source and Preview",
  返回共享管理: "Back to Manage Shares",
  返回日期范围: "Back to Date Range",
  "还有未保存的修改。放弃后，这些修改将丢失。": "Discard your unsaved changes? This cannot be undone.",
  "还没有人发起下载。": "No download attempts yet.",
  连接测试成功: "Connection successful",
  追加复制: "Append Copy",
  选择局域网共享文件: "Choose Files to Share",
  选择日期: "Choose Date",
  选择翻译方式: "Translation Method",
  "部分文件共享失败，请查看记录": "Some shares failed. Check the share list.",
  重命名: "Rename",
  "重命名…": "Rename…",
  重命名片段: "Rename Item",
  重建: "Rebuild",
  "重建智能索引…": "Rebuild Smart Index…",
  "重建智能索引？": "Rebuild Smart Index?",
  重新共享: "Share Again",
  重试: "Retry",
  重试索引: "Retry Indexing",
  重试连接: "Retry Connection",
  链接: "Link",
  "链接到期后，新的下载请求将被拒绝。": "New downloads are blocked once the link expires.",
  链接已复制: "Link copied",
  键盘快捷键: "Keyboard Shortcut",
  需要组合键: "Use a modifier key",
  音频: "Audio",
  预览: "Preview",
  颜色: "Color",
  高级网络设置: "Advanced Network Settings",
  默认分享时长: "Default Share Duration",
  默认图标: "Default Icon",
  鼠标光标位置: "Mouse Pointer",
  鼠标快捷键: "Mouse Shortcut",
};

// WebKitGTK can expose the POSIX "C" locale, which Intl rejects. Discard
// only invalid tags so a later, valid user preference still takes effect.
export const preferredLanguages = [...new Set([...navigator.languages, navigator.language])].flatMap((tag) => {
  try {
    return Intl.getCanonicalLocales(tag);
  } catch {
    return [];
  }
});
export const systemLocale = preferredLanguages[0] ?? "en-US";
export const chinese = /^zh(?:-|$)/i.test(systemLocale);
export const uiLocale = chinese ? "zh-CN" : "en-US";

function plural(n: string, noun: string) {
  return n + " " + noun + (n === "1" ? "" : "s");
}

export function tr(value: string): string {
  if (chinese || !/[\u3400-\u9fff]/.test(value)) return value;
  const text = value.trim();
  if (Object.hasOwn(english, text)) return value.replace(text, english[text]);
  const date = /^(开始日期|结束日期|按日期筛选)，(.+)$/.exec(text);
  if (date) {
    const full = /^(\d{1,4})年(\d{1,2})月(\d{1,2})日/.exec(date[2]);
    const value = full ? full[2] + "/" + full[3] + "/" + full[1] : tr(date[2]);
    return tr(date[1]) + ", " + value;
  }
  const month = /^(?:(\d{1,4})年)?(\d{1,2})月$/.exec(text);
  if (month) {
    const name = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][
      Number(month[2]) - 1
    ];
    if (name) return month[1] ? name + " " + month[1] : name;
  }
  const count = text.match(/^(\d+)\s*(分钟|小时|天|条片段|秒前|分钟前|小时前|天前|字符)$/);
  if (count) {
    const words: Record<string, string> = {
      字符: "character",
      分钟: "minute",
      小时: "hour",
      天: "day",
      条片段: "item",
      秒: "second",
    };
    return plural(count[1], words[count[2].replace("前", "")]) + (count[2].endsWith("前") ? " ago" : "");
  }
  return value
    .replace(/^(\d{1,4})年$/, "$1")
    .replace(/^已显示 (\d+) 条$/, (_, n) => "Showing " + plural(n, "item"))
    .replace(/^正在追加复制 · (\d+) 秒$/, "Appending Copies · $1 s")
    .replace(
      /^已索引 (\d+) \/ (\d+) (张|条)$/,
      (_, n, total, kind) => n + " of " + total + (kind === "张" ? " images" : " items") + " indexed"
    )
    .replace(/^按来源 App 筛选，/, "Filter by Source App, ")
    .replace(/^当前局域网　/, "Local Network  ")
    .replace(/^已导入 (\d+) 条片段、(\d+) 个分类$/, "Imported $1 items and $2 categories")
    .replace(/^端口可用：/, "Available port ")
    .replace(/^端口正在使用：/, "Port in use ");
}

// Only fixed controls are localized. A copied word such as “保存” can also
// occur in a category name, source app, Markdown file or generated translation.
const textControls = [
  "button:not(.nav-action):not(.filter-option)",
  "button[data-scope='0'] > span",
  ".settings-section h3",
  ".settings-section label",
  ".toggle-row span:last-child",
  ".settings-section > p",
  ".settings-section p.muted",
  ".settings-section output",
  ".settings-section .shortcut-row > span",
  ".settings-section .model-field",
  ".setting-row",
  ".field",
  ".form label",
  ".network-details summary",
  ".port-options p",
  "#count",
  "#key-hints",
  ".notice",
  ".toast",
  "#model-notice",
  ".index-progress span",
  "#date-control > span",
  "#source-control:not(.active) > span",
  "#source-control[data-source='__unknown'] > span",
  ".filter-title",
  ".date-range strong",
  ".date-range [role=alert]",
  ".date-field span",
  ".calendar-top",
  ".calendar-nav [aria-live]",
  ".calendar-grid.days > span",
  ".filter-options:not(.source-options) > .filter-option > span:first-of-type",
  "[data-ai='0'] > span",
  "#applied-port",
  "#current-copy-hint",
  "[role=menuitem] > span",
  ".category-more > span",
  ".empty h2",
  ".dialog-head h2",
  ".dialog-body > p",
  ".preview-actions > .muted",
  ".preview-actions",
  ".preview-summary strong",
  ".rich-source summary",
  "#file-display > p.muted",
  ".sharing-empty strong",
  ".sharing-duration label",
  ".preview-share-create label",
  ".preview-share-draining span",
  ".preview-transfers header",
  ".panel-popover-body > strong",
  ".preview-share-note",
  ".settings-form option",
  "#category-icon option",
  "#file-share-duration option",
  "#manage-duration option",
  "[id$='-engine'] option",
  ".choice-trigger:not(#target-category-trigger):not(#target-language-trigger) > span",
  ".choice-list:not(#target-category-list):not(#category-more-list):not(#target-language-list) .choice-option > span",
].join(",");
const attributes = ["aria-label", "placeholder", "title"] as const;
const attributeControls =
  "button,input,select,textarea,nav,.spinner,#history,#types,#context,.translation,#markdown-render";
const excluded =
  ".nested-menu,[data-ai]:not([data-ai='0']),.card-body,.card-title,.source-app,.source-options,.ai-category,pre,code,.markdown-content,#translation,.model-name,.sharing-details strong,.file-info strong,[contenteditable],[data-user-content]";

function translateControl(element: Element) {
  if (element.closest(excluded)) return;
  if (element.matches(textControls)) {
    for (const node of element.childNodes) {
      if (node.nodeType !== Node.TEXT_NODE || !node.nodeValue) continue;
      const weekday = element.matches(".calendar-grid.days > span") ? "日一二三四五六".indexOf(node.nodeValue) : -1;
      const value = weekday < 0 ? tr(node.nodeValue) : ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"][weekday];
      if (value !== node.nodeValue) node.nodeValue = value;
    }
  }
  if (
    !element.matches(attributeControls) ||
    element.matches(".nav-action,#target-category-trigger,[data-source-image]")
  )
    return;
  for (const name of attributes) {
    const raw = element.getAttribute(name);
    if (!raw) continue;
    if (name === "title" && element.matches("#source-control.active,#smart-search.active")) continue;
    const value = tr(raw);
    if (value !== raw) element.setAttribute(name, value);
  }
}

const controls = textControls + "," + attributeControls;
function localizeTree(root: Element) {
  if (root.matches("svg,.card-body,.source-app,.markdown-content,pre,code")) return;
  translateControl(root);
  for (const element of root.querySelectorAll(controls)) translateControl(element);
}

let installed = false;
export function installLocalization() {
  if (installed) return;
  installed = true;
  document.documentElement.lang = uiLocale;
  if (chinese) return;
  localizeTree(document.body);
  const mutations = new MutationObserver((records) => {
    const changes = new Set<Element>();
    for (const record of records) {
      if (record.type === "attributes") changes.add(record.target as Element);
      if (record.type === "characterData" && record.target.parentElement) changes.add(record.target.parentElement);
      for (const child of record.addedNodes) {
        if (child instanceof HTMLElement) localizeTree(child);
        else if (child.nodeType === Node.TEXT_NODE && child.parentElement) changes.add(child.parentElement);
      }
    }
    changes.forEach(translateControl);
  });
  mutations.observe(document.body, {
    subtree: true,
    childList: true,
    characterData: true,
    attributeFilter: [...attributes],
  });
}

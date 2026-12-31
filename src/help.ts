import { openManual } from "./manual";
import { chinese, tr, uiLocale } from "./i18n";
import { byId, esc, icon } from "./ui";
import { mountDemo } from "./guide-player";
import appIcon from "./app-icon.png";
import "./help.css";

const t = (zh: string, en: string) => (chinese ? zh : en);
const mac = /Mac/.test(navigator.userAgent);
const linux = /Linux/.test(navigator.userAgent);
const mod = mac ? "⌘" : "Ctrl";
const key = (name: string) => `<kbd>${name}</kbd>`;
const chord = (...keys: string[]) => `<span class="help-keys">${keys.map(key).join(" ")}</span>`;
const shortcut = chord(mod, mac ? "⇧" : "Shift", "V");
const space = key(t("空格", "Space"));
const sample = t("周五两点讨论发布计划。", "Friday, 2 PM — release planning");
const notes = t("备忘录", "Notes");
const work = t("工作", "Work");
const minutes = t("会议纪要", "Meeting notes");

// Static illustrations use the same labels, icons and palette as the live UI.
// They contain no copied items or functional controls.
function line(text: string, glyph = "", value = "", selected = false) {
  return `<span class="hg-line${selected ? " hg-on" : ""}">
    ${glyph && icon(glyph)}<span>${text}</span>${value}</span>`;
}

function clip(text: string, index = 0, desktop = false) {
  return `<span class="hg-clip${index ? " hg-on" : ""}">
    <span>${index ? `<b>${index}</b>` : icon("document")}${tr("文本")}
      <span class="hg-age">${desktop ? icon("desktop") : ""}${t("刚刚", "Now")}</span>
    </span>
    <strong>${text}</strong><span>${icon("app")}${notes}</span>
  </span>`;
}

const chip = (text: string) => `<span class="hg-chip">${text}</span>`;
const control = (label: string) => line(tr(label), "", '<i class="hg-switch"></i>');
const row = (...cells: string[]) => `<span class="hg-row">${cells.join("")}</span>`;
const panel = (...lines: string[]) => `<span class="hg-panel">${lines.join("")}</span>`;
const arrow = `<span class="hg-arrow">${icon("arrowDown")}</span>`;

type Topic = {
  id: string;
  glyph: string;
  label: string;
  title: string;
  picture: string;
  steps: string[];
  note?: string;
};

function topics(): Topic[] {
  return [
    {
      id: "history",
      glyph: "history",
      label: t("初次使用", "Getting started"),
      title: t("从历史中找回刚才复制的内容", "Find something you copied"),
      picture: panel(
        row(`<img src="${appIcon}" alt=""> <strong>GGGclip</strong>`, line(tr("搜索片段名称或内容"), "search"), icon("settings")),
        row(chip(icon("history") + tr("历史")), icon("folder") + work, `<i class="hg-push"></i>`, icon("plus")),
        row(clip(sample), clip(minutes))
      ),
      steps: [
        t("试着复制一段文字。开启「捕获剪贴板」后，GGGclip 会在本机把文字、图片和文件等内容记成卡片。",
          "Copy a line of text. With Save Copied Items on, GGGclip keeps local cards for text, images, files and other clips."),
        t(`按 ${shortcut} 打开历史，也可以点${mac ? "菜单栏" : "托盘"}图标，选择「打开历史」。`,
          `Press ${shortcut} to open History, or use the GGGclip icon in the ${mac ? "menu bar" : "system tray"}.`),
        t(`单击卡片，或用 ${chord("↑", "↓")} 切换选中项。按 ${space} 预览完整内容，文件卡片也可以查看摘要或缩略图。`,
          `Click a card or use ${chord("↑", "↓")} to select one. Press ${space} for a larger preview. Supported files also show a summary or thumbnail.`)
      ],
      note: linux
        ? t("Wayland 下可以从应用入口打开历史，或在桌面环境中设置启动 GGGclip 的快捷键。",
            "On Wayland, launch GGGclip from your app menu or assign a desktop shortcut to it.")
        : t("淡色底表示选中，细虚线标出当前剪贴板内容。点击各节示意图可观看操作演示。",
            "A tinted card is selected. A dashed edge marks the current clipboard item. Click an illustration to watch the demo.")
    },
    {
      id: "search",
      glyph: "search",
      label: t("搜索与筛选", "Search and filters"),
      title: t("按内容、日期或来源缩小范围", "Narrow results by text, date or app"),
      picture: row(
        panel(line(t("发布计划", "Release plan"), "search"), line(tr("日期"), "calendar", icon("chevron")),
          line(tr("来源 App"), "app", icon("chevron"), true)),
        panel(line(tr("搜索来源"), "search"), line(notes, "app", icon("check"), true),
          line(t("邮件", "Mail"), "envelope", icon("check"), true), line(tr("未知来源"), "help"))
      ),
      steps: [
        t(`在顶部搜索框输入名称或内容。用 ${chord(mod, "F")} 可以直接跳到搜索框。`,
          `Type a title or part of a clip in the search box. Press ${chord(mod, "F")} to focus it.`),
        t("点「日期」选择时间范围，或点「文本」「图片」「文件」等类型继续筛选。",
          "Choose a date range or filter by type, such as Text, Image or File."),
        t("点「来源 App」，按应用名称或标识查找并勾选多个来源。来自其中任意一个应用的卡片都会显示。点「完成」收起，点「全部来源」取消来源筛选。",
          "Open Source App, search by name or ID, then check one or more apps. Clips from any checked source will appear. Select Done to close or All Sources to clear the filter.")
      ]
    },
    {
      id: "paste",
      glyph: "clipboard",
      label: t("回贴与权限", "Paste and access"),
      title: t("把片段填回原来的输入框", "Paste into the original text field"),
      picture: row(clip(sample), arrow,
        panel(line(t("消息草稿", "Draft message"), "envelope"), `<span class="hg-field">${sample}<i></i></span>`)),
      steps: [
        t("先把光标放在要输入的位置，再用快捷键打开历史。",
          "Click where you want the text to go, then open History with your shortcut."),
        t(`双击一张卡片，或选中后按 ${key("Enter")}。在「设置 → GGGclip → 快捷键与回贴」中可以开关「回贴时自动粘贴」。`,
          `Double-click a card or select it and press ${key("Enter")}. To change this action, go to Settings → GGGclip → Shortcut and Paste → Paste Automatically.`),
        t(`只想更新剪贴板时，右键选「复制」。回到目标应用按 ${chord(mod, "V")} 粘贴。`,
          `To put a clip on the clipboard, right-click and choose Copy. Switch to the target app and press ${chord(mod, "V")}.`)
      ],
      note: mac
        ? t("如果只复制了内容，请在「快捷键与回贴」中打开辅助功能权限设置，允许 GGGclip 操作键盘。之后重新选中目标输入框再试。",
            "If the clip is copied but not pasted, open Accessibility Settings under Shortcut and Paste, allow GGGclip, then focus the target field and try again.")
        : linux
          ? t("Wayland 下请右键复制，再使用系统粘贴快捷键。", "On Wayland, right-click to copy and use your system paste shortcut.")
          : t("找不到原输入框时，先点回目标应用，再打开历史。", "If focus has moved, click the destination again before opening History.")
    },
    {
      id: "categories",
      glyph: "folder",
      label: t("分类与拖放", "Categories"),
      title: t("把常用片段拖到分类里", "Save a clip to a category"),
      picture: panel(
        row(icon("history") + tr("历史"), `<span class="hg-target">${icon("folder")}${work}</span>`, icon("ellipsis"), icon("plus")),
        row(`<span class="hg-ghost">${clip(minutes)}</span>`,
          `<span class="hg-lift">${clip(minutes)}${icon("arrowUpRight")}</span>`)
      ),
      steps: [
        t("点分类栏右侧的「＋」，输入分类名，选好图标后保存。", "Select + at the end of the category bar. Enter a name, pick an icon and save."),
        t("按住卡片拖向目标分类。靠近标签时卡片会缩小，标签出现蓝色边框后松手。要找隐藏的分类，可以在「更多」上停一下。",
          "Drag a card toward a category. The card shrinks near the tab. Release when the tab has a blue outline. Hover over More to reveal hidden categories."),
        t("看到勾和分类名就表示保存成功。分类里会多一份副本，原卡片保留。重复的内容会跳过。",
          "A check mark and category name confirm the save. The original stays in place and duplicates are skipped.")
      ]
    },
    {
      id: "selection",
      glyph: "checklist",
      label: t("跨分类多选", "Multiple cards"),
      title: t("按选择顺序组合多张卡片", "Combine cards in selection order"),
      picture: row(
        `<span class="hg-stack">${clip(minutes, 1)}${clip(sample, 2)}</span>`,
        panel(line(t("已选 2 条", "2 selected"), "check"), line(tr("粘贴"), "clipboard"),
          line(tr("合并复制"), "copy"), line(tr("保存到分类"), "folder"))
      ),
      steps: [
        t(`按住 ${key(mod)} 依次单击卡片，蓝色序号表示顺序。切换历史、分类和类型后可以继续选。按住同一键再点可取消该项。`,
          `Hold ${key(mod)} and click cards in order. Blue numbers show the sequence. Keep selecting across categories and filters. Use the same gesture to remove one item.`),
        t("松开修饰键，拖动任一已选卡片到输入框或分类。也可以右键选择「粘贴」「合并复制」或批量钉到桌面。",
          "Release the key and drag a selected card into an editor or category. You can also right-click to paste, copy together or pin the group to your desktop."),
        t(`在主面板按 ${key("Esc")} 或点已选数量旁的「×」退出多选。删除前请核对总数，当前看不到的已选项也包括在内。`,
          `Press ${key("Esc")} in History or click × beside the count to clear the selection. Check the total before deleting. Hidden selections count too.`)
      ],
      note: t("混合拖出文字和图片时，能否显示图片取决于接收应用。纯文本输入框会收到图片的临时文件路径。",
        "When you drag text and images together, the receiving app determines how they appear. Plain-text editors receive temporary image paths.")
    },
    {
      id: "desktop",
      glyph: "desktop",
      label: t("桌面卡片", "Desktop cards"),
      title: t("用鼠标中键钉住和回收卡片", "Pin and dismiss with the middle button"),
      picture: row(
        `<span class="hg-mouse"><i></i>${t("按下滚轮", "Middle-click")}</span>`,
        arrow, clip(sample, 0, true)
      ),
      steps: [
        t("中键单击历史卡片，或右键选「钉到桌面」。卡片会浮在其他窗口上方，按住左键可以移动。",
          "Middle-click a card in History or right-click and select Pin to Desktop. The card floats above other windows. Drag to move it."),
        t("先点目标输入框，再单击桌面卡片粘贴。「设置 → 卡片 → 桌面卡片」可改为双击。默认会在粘贴后恢复原剪贴板。",
          "Focus your destination, then click the desktop card to paste. Switch to double-click under Settings → Cards → Desktop Cards. The original clipboard is restored by default."),
        t("中键再点桌面卡片或对应的历史卡片即可回收。点历史面板底部的「全部回收」可关闭所有浮窗，历史记录仍会保留。",
          "Middle-click the desktop card or its matching history card to dismiss it. Dismiss all at the bottom of History closes all floating cards and keeps your history.")
      ],
      note: t(`按住 ${key(mod)} 单击多张桌面卡片后，可以整组拖出或右键粘贴。只要还显示序号，普通单击任意桌面卡片只会取消多选。`,
        `Hold ${key(mod)} and click several desktop cards to drag them together or right-click to paste. While numbers are visible, a plain click on any desktop card only clears the selection.`)
    },
    {
      id: "sharing",
      glyph: "share",
      label: t("文件分享", "File sharing"),
      title: t("在局域网内限时分享文件", "Share a file on your local network"),
      picture: panel(
        line(`${minutes}.pdf`, "file"),
        line(t("局域网文件共享", "Local file sharing"), "link"),
        row(tr("分享时长"), chip(t("15 分钟", "15 min") + icon("chevron")), chip(tr("生成分享链接")))
      ),
      steps: [
        t("在「设置 → 文件共享」启用共享。复制一个文件，选中它的卡片，按空格打开预览。",
          "Enable sharing under Settings → File Sharing. Copy a file, select its card and press Space to preview it."),
        t("选好分享时长，点「生成分享链接」。将链接或二维码交给同一局域网中的接收人，下载时保持电脑和 GGGclip 运行。",
          "Pick a duration and choose Create Share Link. Give the link or QR code to someone on your local network. Keep your computer and GGGclip running during the transfer."),
        t("在预览里停止分享，或从托盘的「共享管理」查看下载记录。停止会中断下载。链接自然到期时，已开始的下载可继续。",
          "Stop sharing from the preview or check downloads in the tray’s sharing manager. Stopping interrupts downloads. Natural expiry lets current downloads finish.")
      ],
      note: t("只把链接发给可信任的人。无需跨网络共享时，保持「允许外网访问」关闭。分享的是磁盘上的文件，编辑后请先保存。",
        "Share links only with people you trust. Leave Allow External Access off for local transfers. Save your changes before sharing the file on disk.")
    },
    {
      id: "backup",
      glyph: "archive",
      label: t("备份与迁移", "Backups"),
      title: t("导出历史或导入旧版备份", "Back up or import your history"),
      picture: panel(
        line(tr("备份"), "archive"),
        row(chip(tr("导出备份…")), chip(tr("导入备份…")))
      ),
      steps: [
        t("打开「设置 → GGGclip → 备份」。点「导出备份…」，选择安全的位置保存文件。备份可能含有私密文字和图片。",
          "Go to Settings → GGGclip → Backup. Choose Export Backup… and save the file in a safe place. Backups may contain private text and images."),
        t("在新设备点「导入备份…」，选择 GGGclip 备份，或旧版 PasteDepot 的 .pastedepotbackup 和 .pastedepotwinbackup 文件。",
          "On the new device choose Import Backup… and select a GGGclip backup or a PasteDepot .pastedepotbackup or .pastedepotwinbackup file."),
        t("历史、分类和图片会与本机内容合并。相同记录保留本机的名称和置顶状态。文件卡片保留原路径，请另行迁移原文件。",
          "History, categories and images merge with local data. Existing names and pin states are kept. File cards still point to their original paths, so transfer the files separately.")
      ]
    },
    {
      id: "smart",
      glyph: "scan",
      label: t("图片识别与模型", "OCR and AI"),
      title: t("搜索图片中的文字，按需配置模型", "Search image text and set up optional AI"),
      picture: row(
        panel(line(tr("图片"), "image"), `<strong class="hg-poster">${minutes}</strong>`),
        arrow, panel(line(t("识别文字", "Recognized text"), "scan"), line(minutes, "search", "", true))
      ),
      steps: [
        t("在「设置 → GGGclip → 图片索引」开启「搜索图片内容」。本机完成识别后，在历史中搜索图片里的词。",
          "Under Settings → GGGclip → Image Indexing, turn on Search Image Contents. After local recognition finishes, search History for words from an image."),
        t(mac ? "macOS 使用系统识别功能。图片预览中也可以提取和复制文字。" : linux
          ? "Linux 需要安装 Tesseract 和对应语言数据。" : "Windows 内置中英文识别，可在「识别语言」中调整。",
          mac ? "macOS uses system recognition. You can also extract and copy text from an image preview." : linux
          ? "On Linux, install Tesseract and the language data for your images." : "Windows includes Chinese and English recognition. Adjust the recognition language as needed."),
        t("需要智能索引或模型翻译时，在「设置 → 大模型」填写服务地址、模型名称及所需密钥，测试连接后保存。密钥保存在系统凭据库中。",
          "For AI indexing or model translation, open Settings → AI Model. Enter the service address, model name and any required API key. Test and save. Keys stay in the system credential store.")
      ],
      note: t("启用云端分析前请核对服务方。图片和搜索词分别授权，关闭发送图片后仍可能发送本机识别的文字。HTTP 会明文传输密钥和请求内容。",
        "Check the provider before enabling cloud analysis. Images and search terms have separate controls. Recognized text can still be shared with image sending off. HTTP sends keys and requests in plain text.")
    },
    {
      id: "startup",
      glyph: "command",
      label: t("启动与快捷键", "Login and shortcuts"),
      title: t("登录后在后台运行，用快捷键唤出", "Start in the background and open with a shortcut"),
      picture: panel(
        control("开机自动启动"), line(tr("键盘快捷键"), "", shortcut),
        line(tr("鼠标快捷键"), "", chip(tr("录制快捷键")))
      ),
      steps: [
        t("在「设置 → GGGclip → 启动与历史」中切换「开机自动启动」。默认开启，登录后只在后台运行。手动关闭后，后续启动会保留你的选择。",
          "Go to Settings → GGGclip → Startup and History. Launch at login is on by default and keeps the main window closed at sign-in. If you turn it off, it stays off."),
        t("在「快捷键与回贴」中分别录制一个键盘快捷键和一个鼠标快捷键。鼠标可以选侧键，也可以按住修饰键再点中键。",
          "In Shortcut and Paste, record one keyboard shortcut and one mouse shortcut. Use a side button or hold a modifier and middle-click."),
        t("单独按中键用于钉住和回收。多选、应用操作或系统常用的组合键发生冲突时，请换一个组合。按 Esc 可取消录制。",
          "Middle-click alone pins or dismisses cards. Avoid shortcuts that conflict with selection, app commands or common system shortcuts. Press Esc to cancel recording.")
      ]
    }
  ];
}

export function initializeHelp() {
  const items = topics();
  const title = t("使用说明", "User guide");
  const watch = t("播放演示", "Play demo");
  document.documentElement.lang = uiLocale;
  document.title = `GGGclip ${title}`;
  byId("app").innerHTML = `
    <div id="help-guide">
      <aside>
        <h1><img src="${appIcon}" alt="">GGGclip <span>${title}</span></h1>
        <button type="button" id="help-manual">${icon("search")}${t("功能与选项", "Features & options")}</button>
        <nav id="help-nav" aria-label="${t("目录", "Contents")}">
          ${items.map(({ id, glyph, label }) =>
            `<button type="button" data-topic="${id}" aria-controls="help-${id}">${icon(glyph)}${label}</button>`
          ).join("")}
        </nav>
      </aside>
      <main id="help-content" tabindex="0" aria-label="${title}">
        ${items.map(({ id, title, steps, picture, note }) => `
          <section id="help-${id}" aria-labelledby="help-title-${id}">
            <h2 id="help-title-${id}">${title}</h2>
            <button type="button" class="help-figure" aria-haspopup="dialog"
                    aria-label="${esc(watch + " · " + title)}">
              <span class="hg-scene hg-${id}" aria-hidden="true">${picture}</span>
              <span class="hg-play">${icon("play")}${watch}</span>
            </button>
            <ol>${steps.map(step => `<li>${step}</li>`).join("")}</ol>
            ${note ? `<p>${note}</p>` : ""}
          </section>`).join("")}
      </main>
      <dialog id="help-zoom" aria-labelledby="help-zoom-title">
        <header><h2 id="help-zoom-title"></h2>
          <button id="help-zoom-close" type="button" aria-label="${tr("关闭")}">${icon("x")}</button></header>
        <div id="help-zoom-picture"></div>
      </dialog>
    </div>`;

  byId("help-manual").onclick = () => openManual();
  const main = byId("help-content");
  const nav = byId("help-nav");
  const dialog = byId<HTMLDialogElement>("help-zoom");
  const player = byId("help-zoom-picture");
  let disposeDemo: (() => void) | undefined;
  function clearDemo() {
    disposeDemo?.();
    disposeDemo = undefined;
    player.replaceChildren();
  }
  const sections = [...main.querySelectorAll("section")];
  const links = [...nav.querySelectorAll("button")];
  let active = -1;
  function selectTopic() {
    const y = main.scrollTop + main.clientHeight * 0.2;
    let next = 0;
    for (let i = 1; i < sections.length && sections[i].offsetTop <= y; i++) next = i;
    if (main.scrollTop + main.clientHeight >= main.scrollHeight - 1) next = sections.length - 1;
    if (next === active) return;
    links[active]?.removeAttribute("aria-current");
    active = next;
    links[active].setAttribute("aria-current", "location");
    links[active].scrollIntoView({ block: "nearest", inline: "nearest" });
  }
  links.forEach((link, i) => {
    const section = sections[i];
    link.onclick = () => {
      main.scrollTop = section.offsetTop;
      selectTopic();
    };
    const figure = section.querySelector<HTMLButtonElement>(".help-figure")!;
    figure.onclick = () => {
      clearDemo();
      byId("help-zoom-title").textContent = items[i].title;
      dialog.showModal();
      disposeDemo = mountDemo(player, [items[i].id]);
    };
  });
  dialog.onclose = () => {
    if (!dialog.open) clearDemo();
  };
  byId("help-zoom-close").onclick = () => dialog.close();
  dialog.onclick = (event) => {
    if (event.target === dialog) dialog.close();
  };
  main.addEventListener("scroll", selectTopic, { passive: true });
  window.addEventListener("resize", selectTopic);
  selectTopic();
}

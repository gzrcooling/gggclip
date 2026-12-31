// A scene is a stack of small, offline SVG illustrations. Time is measured in
// caption units so a caption and its gesture always travel together on seek.
import appIcon from "./app-icon.png";
import { chinese } from "./i18n";
import { esc, icon } from "./ui";

const t = (zh: string, en: string) => chinese ? zh : en;
const mac = /Mac/.test(navigator.userAgent);
const mod = mac ? "⌘" : "Ctrl";
const openDefault = mac ? "⌘⇧V" : "Ctrl+Shift+V";
const notes = t("备忘录", "Notes");
const work = t("工作", "Work");
const line = t("周五下午两点开会", "Friday at 2 PM");
const room = t("三楼会议室", "Room 302");
const minutes = t("会议纪要", "Meeting notes");
const query = t("会议", "Meet");
const ink = "var(--ink)", blue = "var(--accent)", muted = "var(--muted)";
const paper = "var(--paper)", field = "var(--field)", wash = "var(--active)", edge = "var(--line)";
const green = "var(--demo-green)";

export const demoTopics: Record<string, [string, string]> = {
  capture: ["append", t("追加复制", "Append")],
  edit: ["text", t("右键菜单", "Edit")],
  cards: ["grid", t("显示元素", "Appearance")],
  preview: ["eye", t("文件预览", "Preview")],
  translation: ["envelope", t("翻译", "Translate")],
  model: ["sparkles", t("大模型", "AI model")],
  history: ["history", t("复制与找回", "History")],
  search: ["search", t("搜索与预览", "Search")],
  categories: ["folder", t("拖入分类", "Categories")],
  paste: ["clipboard", t("快速回贴", "Pasting")],
  startup: ["command", t("录制快捷键", "Shortcuts")],
  desktop: ["desktop", t("钉到桌面", "Desktop cards")],
  selection: ["checklist", t("多选拖放", "Multi-select")],
  smart: ["scan", t("搜图片文字", "Image text")],
  sharing: ["share", t("文件分享", "Sharing")],
  backup: ["archive", t("备份迁移", "Backups")],
};

export interface DemoOptions {
  shortcut?: string;
  wayland?: boolean;
  manual?: boolean;
  autoPaste?: boolean;
  doubleClick?: boolean;
  restore?: boolean;
}

type Frame = [time: number, x: number, y: number, scale?: number, opacity?: number];
type Layer = { art: string; frames: Frame[] };

function box(x: number, y: number, w: number, h: number, r = 6, fill = paper, stroke = "none") {
  return `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${r}" fill="${fill}" stroke="${stroke}"/>`;
}
function text(x: number, y: number, value: string, size = 12, color = ink, weight = 500, align = "start") {
  return `<text x="${x}" y="${y}" font-size="${size}" fill="${color}" font-weight="${weight}" text-anchor="${align}">${esc(value)}</text>`;
}
function glyph(x: number, y: number, name: string, color = blue, size = 14) {
  return icon(name).replace('width="24"', `x="${x}" width="${size}"`)
    .replace('height="24"', `y="${y}" height="${size}" style="color:${color}"`);
}
const logo = (x: number, y: number) => `<image href="${appIcon}" x="${x}" y="${y}" width="19" height="19"/>`;
const panel = (width: number, height: number) =>
  `<g class="demo-paper">${box(0, 0, width, height, 11, paper, edge)}</g>`;
const center = (w: number, label: string, fill = wash, color = blue) =>
  box(0, 0, w, 24, 6, fill) + text(w / 2, 16.5, label, 12, color, 600, "middle");
const group = (x: number, y: number, contents: string) => `<g transform="translate(${x} ${y})">${contents}</g>`;
const success = (label: string, w: number) =>
  panel(w, 31) + glyph(10, 7, "check", green, 17) + text(33, 20, label, 12, ink, 600);

function chip(label: string, w: number, name = "folder", frame = false) {
  return box(0, 0, w, 25, 6, wash, frame ? blue : "none") + glyph(8, 5, name)
    + text(28, 17, label, 12, blue, 600);
}

function card(value: string, width: number, selected = 0, kind = "document", source = notes) {
  const label = kind === "file" ? t("文件", "File") : kind === "image" ? t("图片", "Image") : t("文本", "Text");
  return box(0, 0, width, 74, 9, selected ? wash : paper, selected ? blue : edge)
    + (selected > 0
      ? box(9, 7, 17, 17, 8.5, blue) + text(17.5, 19.5, String(selected), 11, "var(--button-ink)", 700, "middle")
      : glyph(10, 9, kind, kind === "image" ? green : blue))
    + text(30, 20, label, 11, muted) + text(width - 10, 20, t("刚刚", "Now"), 11, muted, 450, "end")
    + text(11, 42, value, 13, ink, 550) + glyph(10, 53, "app", muted, 12) + text(27, 64, source, 10.5, muted);
}

function history(w: number, heading = t("历史", "History")) {
  return panel(w, 136) + logo(10, 8) + text(35, 22, "GGGclip", 13, ink, 650)
    + box(95, 6, w - 134, 24, 6, field) + glyph(103, 11, "search", muted)
    + text(122, 22, t("搜索片段", "Search"), 11, muted) + glyph(w - 26, 11, "settings", muted)
    + group(9, 34, chip(heading, 85, "history")) + glyph(w - 25, 39, "plus", muted, 16);
}

function editor(w: number, h: number, writing = false) {
  return panel(w, h) + glyph(13, 12, writing ? "envelope" : "document", writing ? blue : "#c68b23", 16)
    + text(36, 25, writing ? t("消息草稿", "Draft message") : notes, 13, ink, 650)
    + box(13, 35, w - 26, 1, 0, edge)
    + (writing ? box(12, 47, w - 24, h - 60, 6, paper, "var(--control-border)")
      : box(14, 80, w - 34, 5, 2, field) + box(14, 94, w - 86, 5, 2, field));
}
const caret = (h = 16) => box(0, 0, 1.6, h, 0.8, blue);
const switchOn = (on = true) => box(0, 0, 30, 18, 9, on ? blue : "var(--line-strong)")
  + box(on ? 14 : 2, 2, 14, 14, 7, "var(--button-ink)");
const pointer = '<path d="M0 0 1 20 6.6 15.5 10.5 24 15 21.8 10.8 13.7 18 13Z" fill="#182642" stroke="white" stroke-width="1.8" stroke-linejoin="round" class="demo-cursor"/>';

function timeline() {
  const layers: Layer[] = [];
  function add(art: string, ...frames: Frame[]) {
    layers.push({ art, frames });
  }
  function show(art: string, x: number, y: number, start = 0, end?: number, slide = 0) {
    const frames: Frame[] = start
      ? [[start, x, y + slide, 1, 0], [start + .09, x, y]]
      : [[0, x, y]];
    if (end) frames.push([end, x, y], [end + .08, x, y - slide, 1, 0]);
    add(art, ...frames);
  }
  function press(x: number, y: number, at: number, twice = false) {
    for (const time of twice ? [at, at + .09] : [at]) {
      add(`<circle r="18" fill="${blue}" fill-opacity=".17" stroke="${blue}" stroke-width="1.5"/>`,
        [time, x, y, .18, 0], [time + .04, x, y, .72], [time + .18, x, y, 1.28, 0]);
    }
  }
  function keys(value: string, x: number, y: number, start: number, end: number) {
    const w = Math.max(48, [...value].reduce((n, c) => n + (c.charCodeAt(0) > 255 ? 15 : 8), 21));
    show(box(0, 3, w, 27, 7, "#102044", "#344a73") + box(0, 0, w, 26, 7, "#263b63", "#546d97")
      + text(w / 2, 18, value, 13, "#fff", 600, "middle"), x - w / 2, y, start, end, 4);
  }
  function type(value: string, x: number, y: number, start: number, end?: number) {
    const letters = Array.from(value);
    letters.forEach((_, i) => {
      const at = start + i * .105;
      const until = i === letters.length - 1 ? end : at + .105;
      const frames: Frame[] = [[at, x, y, 1, 0], [at + .002, x, y]];
      if (until) frames.push([until, x, y], [until + .002, x, y, 1, 0]);
      add(text(0, 0, letters.slice(0, i + 1).join("")), ...frames);
    });
  }
  return { layers, add, show, press, keys, type, cursor: (...path: Frame[]) => add(pointer, ...path) };
}

type Timeline = ReturnType<typeof timeline>;
type Lesson = (scene: Timeline, options: DemoOptions) => string[];
function opener({ shortcut = openDefault, wayland }: DemoOptions) {
  return !wayland && shortcut && shortcut.length <= 18 ? shortcut : "";
}

const lessons: Record<string, Lesson> = {
  history({ show, add, press, keys, cursor }, options) {
    const shortcut = opener(options);
    const sample = card(line, 218);
    show(editor(200, 115), 24, 20);
    show(history(238), 257, 15);
    show(card(room, 218), 267, 78, 0, 1.28);
    show(text(0, 0, line, 14), 39, 79);
    add(box(0, 0, chinese ? 116 : 98, 22, 3, "#6098fb55"), [.2, 37, 62, 0], [.48, 37, 62]);
    press(38, 70, .17);
    keys(mod + (mac ? " C" : "+C"), 122, 116, .54, 1.28);
    add(sample, [1.14, 48, 58, .72, 0], [1.27, 68, 53, .86], [1.59, 267, 78]);
    show(success(t("已保存到历史", "Saved to history"), 146), 54, 111, 1.62, 2.02, 6);
    keys(shortcut || t("打开历史", "Open History"), 124, 108, 2.08, 2.82);
    show(card(line, 218, -1), 267, 78, 2.54);
    press(379, 119, 2.5);
    cursor([0, 89, 102], [.18, 38, 70], [.48, 146, 70], [.85, 158, 95], [2.07, 158, 95], [2.5, 379, 119], [2.81, 445, 132]);
    return [
      t(`选中一段文字，按 ${mod} + C 复制。图片、链接和文件也能记录。`,
        `Select text and press ${mod} + C. You can also copy images, links and files.`),
      t("开启捕获后，每次复制都会生成本机卡片。下次复制时，旧内容仍在历史里。",
        "With capture on, each copy becomes a local card. Copying again keeps earlier clips in History."),
      shortcut ? t(`按 ${shortcut} 打开历史。点一张卡片，或按 ↑ ↓ 切换选中项。`,
        `Press ${shortcut} to open History. Click a card or use ↑ and ↓ to select one.`)
        : t("从应用入口打开历史。点一张卡片，或按 ↑ ↓ 切换选中项。",
          "Open GGGclip from your apps. Click a card or use ↑ and ↓ to select one."),
    ];
  },

  search({ show, press, type, keys, cursor }) {
    const entry = card(minutes, 205);
    show(panel(234, 141) + logo(11, 10) + box(40, 7, 184, 26, 6, field) + glyph(48, 13, "search", muted)
      + group(13, 38, chip(t("来源 App", "Source App"), 110, "app"))
      + group(133, 38, chip(t("日期", "Date"), 87, "calendar")) + group(14, 66, entry), 21, 12);
    show(box(0, 0, 184, 26, 6, "none", blue), 61, 19, .22, .85);
    type(query, 89, 36, .29);
    show(panel(208, 114) + text(14, 25, t("来源 App", "Source App"), 13, ink, 600)
      + box(10, 34, 188, 25, 6, field) + glyph(17, 39, "search", muted)
      + text(38, 51, t("搜索来源", "Search apps"), 11, muted)
      + text(18, 78, notes) + text(18, 101, t("邮件", "Mail")), 283, 26, 1.18, 2.12, 7);
    show(glyph(0, 0, "check"), 459, 91, 1.44, 2.1);
    show(glyph(0, 0, "check"), 459, 114, 1.71, 2.1);
    show(chip(t("已选 2 项", "2 selected"), 110, "app", true), 34, 50, 1.72);
    show(card(minutes, 205, -1), 35, 78, 2.36);
    keys(t("空格", "Space"), 370, 66, 2.42, 2.72);
    show(panel(212, 128) + glyph(13, 12, "eye") + text(34, 24, t("片段预览", "Preview"), 12, muted)
      + text(14, 54, minutes, 16, ink, 650) + text(14, 80, line) + text(14, 103, room), 282, 19, 2.74, 3.46, 10);
    keys("Esc", 388, 68, 3.48, 3.91);
    press(100, 33, .2); press(90, 63, 1.14); press(393, 99, 1.43); press(388, 119, 1.7); press(159, 116, 2.31);
    cursor([0, 166, 100], [.2, 100, 33], [.52, 135, 39], [.94, 135, 39], [1.14, 90, 63], [1.43, 393, 99],
      [1.7, 388, 119], [2.03, 388, 119], [2.31, 159, 116], [2.72, 203, 129]);
    return [
      t(`按 ${mod} + F 聚焦搜索框，输入片段名或内容。记得时间也可以按日期筛选。`,
        `Use ${mod} + F to search by title or content. Choose a date range to narrow the results.`),
      t("点「来源 App」搜索并勾选多个应用。选「全部来源」可清空来源限制。",
        "Open Source App to search and select several apps. All Sources clears this filter."),
      t("单击结果，按空格查看全文、原图或文件详情。", "Select a result and press Space for the full text, image or file details."),
      t("按 Esc 关闭预览，回到历史继续挑选。预览不会把内容填到其他应用。",
        "Press Esc to return to History. Previewing a clip leaves your other apps untouched."),
    ];
  },

  categories({ show, add, press, cursor, type }) {
    const item = card(minutes, 188);
    show(history(416), 52, 14);
    show(item, 62, 77, 0, 1.32);
    show(card(room, 196), 262, 77);
    show(panel(192, 93) + text(12, 21, t("新建分类", "New category"), 12, ink, 650)
      + box(12, 30, 168, 24, 5, field) + group(111, 61, center(69, t("保存", "Save"))), 233, 50, .23, .91, 5);
    type(work, 256, 96, .34, .91);
    show(chip(work, 84), 153, 48, .95);
    show(`<g opacity=".26">${item}</g>`, 62, 77, 1.33, 2.35);
    add(`<g class="demo-paper">${card(minutes, 188, -1)}</g>`,
      [1.31, 62, 77, 1, 0], [1.4, 62, 72], [1.64, 90, 66, .95], [1.95, 163, 77, .52],
      [2.24, 163, 77, .52], [2.4, 189, 61, .1, 0]);
    show(chip(work, 84, "folder", true), 153, 48, 1.84, 2.37);
    show(item, 62, 77, 2.35);
    show(success(t("已保存到「工作」", "Saved to Work"), 154), 284, 38, 2.42, undefined, 5);
    press(451, 60, .18); press(381, 123, .86); press(103, 60, 1.14); press(144, 112, 1.3); press(195, 60, 2.27);
    cursor([0, 385, 82], [.18, 451, 60], [.45, 326, 101], [.86, 381, 123], [1.14, 103, 60], [1.3, 144, 112], [1.64, 172, 101],
      [1.95, 195, 60], [2.26, 195, 60], [2.58, 241, 84]);
    return [
      t("点分类栏右侧的 ＋，输入「工作」并保存，给常用片段留个位置。",
        "Click + in the category bar. Name the category Work and save it for clips you use often."),
      t("回到「历史」，按住卡片向上拖。靠近分类时卡片会缩小。悬停在「更多」可展开隐藏分类。",
        "Return to History and drag a card up. It shrinks near the tabs. Hover over More to see hidden categories."),
      t("目标分类出现蓝框时松手。看到勾就保存好了，历史中的原卡片仍在。",
        "Release on the blue outline. A check confirms the copy. The original stays in History."),
    ];
  },

  paste({ show, press, keys, cursor }, options) {
    const shortcut = opener(options);
    const manual = options.manual || !options.autoPaste;
    const clipboard = t("复制", "Copy");
    show(editor(226, 113, true), 20, 27);
    show(caret(), 44, 92, .29, manual ? 3.44 : 2.63);
    show(history(232) + group(10, 63, card(line, 212, -1)), 269, 15, 1.31, 2.68, 9);
    keys(shortcut || t("打开历史", "Open History"), 383, 64, .99, 1.31);
    press(84, 98, .26);
    press(387, 113, 2.13, !options.manual);
    if (options.manual) {
      show(panel(98, 36) + group(6, 6, chip(clipboard, 86, "copy")), 367, 64, 2.15, 2.63, 3);
      press(416, 82, 2.52);
    }
    if (manual) {
      show(success(t("已复制", "Copied"), 96), 333, 72, 2.72, 3.32, 4);
      keys(mod + (mac ? " V" : "+V"), 379, 73, 3.35, 3.92);
    }
    show(text(0, 0, line, 14) + group(chinese ? 115 : 97, -14, caret()), 44, 105, manual ? 3.46 : 2.64, undefined, 4);
    if (!manual) show(success(t("已回贴", "Pasted"), 106), 330, 71, 2.8, undefined, 6);
    cursor([0, 183, 66], [.26, 84, 98], [.59, 102, 115], [1.45, 102, 115], [2.08, 387, 113],
      [2.52, options.manual ? 416 : 387, options.manual ? 82 : 113], [3.15, 201, 115]);
    return [
      t("先点击想填入内容的位置，例如聊天窗口的输入框，让光标停在那里。",
        "Click in the destination first, for example in a message box. Leave the caret there."),
      shortcut ? t(`按 ${shortcut} 唤出历史，找到要填入的卡片。也可以在下面换成自己的快捷键。`,
        `Press ${shortcut} to open History and find your card. You can change this shortcut below.`)
        : t("从应用入口打开 GGGclip，在历史里找到要使用的卡片。",
          "Open GGGclip from your apps and find the card in History."),
      options.manual
        ? t("当前无法自动粘贴。右键点击卡片，选择「复制」。",
          "Automatic paste is unavailable. Right-click the card and choose Copy.")
        : manual ? t("自动粘贴已关闭。双击卡片或选中后按回车，只会把内容复制到剪贴板。",
          "Auto paste is off. Double-click the card or press Enter to copy it to the clipboard.")
        : t("双击卡片，或选中后按回车，内容就会填回刚才的输入框。",
          "Double-click the card or select it and press Enter to paste into that field."),
      manual ? t(`切回输入框，按 ${mod} + V 完成粘贴。不会自动发送消息。`,
        `Return to your draft and press ${mod} + V. The message stays unsent.`)
        : t("内容只填入草稿。想手动粘贴时，右键选「复制」，或关闭下方的自动粘贴。",
          "Your message stays a draft. For manual paste, right-click to copy or turn off automatic paste."),
    ];
  },

  startup({ show, keys, press, cursor }, { wayland }) {
    show(panel(398, 134) + logo(14, 10) + text(40, 24, "GGGclip", 14, ink, 650)
      + text(16, 55, t("开机自动启动", "Launch at login")) + group(350, 42, switchOn())
      + box(16, 68, 366, 1, 0, edge), 61, 16);
    if (wayland) {
      show(text(18, 19, "Wayland", 12, muted) + group(235, 3, chip(t("打开历史", "History"), 106, "history")), 67, 97);
      show(history(233) + group(10, 63, card(line, 213)), 268, 15, 1.33, undefined, 8);
      press(348, 111, 1.25);
      cursor([0, 410, 69], [1.22, 348, 111], [1.65, 394, 122]);
      return [
        t("开机自动启动默认开启，登录后在后台运行，主面板保持隐藏。",
          "Launch at login runs GGGclip in the background without opening History."),
        t("Wayland 下从应用入口打开历史。也可以在系统快捷键中设置启动 GGGclip。",
          "Open GGGclip from your app launcher on Wayland, or assign a desktop shortcut to launch it."),
      ];
    }
    const record = t("录制快捷键", "Record");
    show(text(0, 0, t("键盘快捷键", "Keyboard")) + text(0, 31, t("鼠标快捷键", "Mouse")), 77, 104);
    show(center(106, record), 336, 87, 0, 1.18);
    show(center(106, t("按下组合键…", "Press keys…"), blue, "var(--button-ink)"), 336, 87, 1.19, 1.72);
    show(center(106, record), 336, 87, 1.73);
    show(center(106, t("侧键 1", "Side button 1")), 336, 117, 0, 2.38);
    show(chip(t("侧键 1", "Side button 1"), 122, "check", true), 320, 116, 2.39);
    keys(openDefault, 245, 83, 1.35, 1.72);
    show(text(0, 0, openDefault, 13, blue, 600), 207, 104, 1.73);
    press(407, 99, 1.18); press(370, 130, 2.35);
    cursor([0, 371, 54], [.31, 431, 67], [1.16, 407, 99], [1.5, 438, 106], [2.35, 370, 130], [2.8, 401, 118]);
    return [
      t("开机自动启动默认开启，登录后只在后台运行。用快捷键随时唤出历史。",
        "Launch at login runs in the background. Use your shortcut to bring up History."),
      t(`点「录制快捷键」后按组合键，例如 ${openDefault}。录制成功立即保存，按 Esc 取消。`,
        `Click Record and press a combination such as ${openDefault}. It saves immediately. Esc cancels.`),
      t("还可以设置一个鼠标侧键唤出历史。中键留给桌面卡片，遇到冲突请换一个组合。",
        "You can also pick a side button. Middle-click is reserved for desktop cards. Conflicts are blocked."),
    ];
  },

  desktop({ show, add, keys, cursor, press }, { doubleClick, manual, restore }) {
    const click = doubleClick ? t("双击", "double-click") : t("单击", "click");
    const pin = card(line, 182);
    const middle = t("按下滚轮", "Middle-click");
    show(history(214) + group(16, 63, pin), 25, 15, 0, 1.12, 7);
    show(editor(224, 116, true), 23, 25, 1.16, undefined, 9);
    keys(middle, 374, 63, .06, .52);
    add(`<g class="demo-paper">${pin}${glyph(144, 51, "desktop")}</g>`, [.42, 41, 78, 1, 0],
      [.54, 65, 61], [.88, 266, 23], [1.28, 266, 23], [1.69, 311, 70], [3.36, 311, 70], [3.56, 377, 91, .33, 0]);
    show(caret(), 46, 92, 1.99, 2.62);
    if (manual) {
      show(chip(t("复制", "Copy"), 89, "copy", true), 352, 70, 2.26, 2.51);
      keys(mod + (mac ? " V" : "+V"), 142, 15, 2.51, 2.91);
    } else {
      keys(t(doubleClick ? "双击" : "单击", doubleClick ? "Double-click" : "Click"), 397, 27, 2.07, 2.65);
    }
    show(text(0, 0, line, 14), 46, 105, 2.62, undefined, 3);
    keys(middle, 401, 25, 3.04, 3.49);
    show(success(t("已回收", "Dismissed"), 118), 326, 70, 3.56, undefined, 4);
    press(139, 115, .37); press(342, 59, 1.24); press(85, 98, 1.95);
    press(398, 109, 2.31, !manual && doubleClick); press(398, 109, 3.32);
    cursor([0, 195, 84], [.37, 139, 115], [.64, 171, 125], [1.23, 342, 59], [1.28, 342, 59],
      [1.69, 387, 106], [1.96, 85, 98], [2.05, 85, 98], [2.31, 398, 109], [2.5, 396, manual ? 83 : 109],
      [2.8, 430, 123], [3.31, 398, 109], [3.61, 451, 116]);
    return [
      t("在历史卡片上按下鼠标滚轮，卡片就会悬浮在桌面。也可以右键选「钉到桌面」。",
        "Press the mouse wheel on a card to float it above other apps, or right-click and choose Pin to Desktop."),
      t("按住左键移动桌面卡片。可以同时钉多张，把常用回复排在输入框旁边。",
        "Hold the left button and drag to move it. Pin several cards and keep your replies beside the editor."),
      manual ? t(`右键点桌面卡片选「复制」，回到输入框按 ${mod} + V。`,
        `Right-click the desktop card, choose Copy and press ${mod} + V in your editor.`)
        : t(`先点输入框，再${click}桌面卡片。${restore ? "粘贴后自动恢复原剪贴板。" : "当前设置会保留这次粘贴的内容。"}`,
          `Focus the editor, then ${click} the card. ${restore ? "Your clipboard is restored afterward." : "The clip stays on your clipboard."}`),
      t("再按中键回收。点主面板底部的「全部回收」能关闭所有浮窗，历史记录仍会保留。",
        "Middle-click again to dismiss. Dismiss All in History closes all floating cards and keeps your clips."),
    ];
  },

  selection({ show, add, keys, press, cursor }, { wayland }) {
    const first = card(line, 141, 1), second = card(room, 141, 2);
    show(panel(316, 136) + logo(10, 9) + text(36, 24, "GGGclip", 13, ink, 650)
      + group(113, 7, chip(t("历史", "History"), 80, "history")) + glyph(205, 13, "folder", muted) + text(225, 24, work)
      + group(11, 41, card(line, 141)) + group(164, 41, card(room, 141)), 10, 15);
    show(editor(160, 128, true), 346, 19);
    show(first, 21, 56, .24); show(second, 174, 56, .69);
    keys(mod, 162, 10, .01, 1.09);
    press(91, 98, .2); press(231, 99, .65);
    if (wayland) {
      show(panel(148, 36) + group(6, 6, chip(t("合并复制", "Copy together"), 136, "copy")), 153, 57, 1.29, 2.14);
      keys("Ctrl+V", 421, 10, 2.21, 2.63);
    } else {
      const stack = group(9, -8, second) + first + box(111, -14, 36, 26, 13, "#1759d5", "white")
        + text(129, 4, "2", 16, "#fff", 700, "middle");
      add(`<g class="demo-paper">${stack}</g>`, [1.22, 174, 56, 1, 0], [1.39, 204, 56],
        [2.13, 353, 63, .9], [2.31, 381, 83, .54, 0]);
    }
    show(text(0, 0, line, 13) + text(0, 24, room, 13), 368, 91, 2.34, undefined, 6);
    press(411, 95, 2.14);
    cursor([0, 157, 73], [.2, 91, 98], [.65, 231, 99], [1.23, 231, 99], [1.39, 261, wayland ? 76 : 99],
      [2.13, 411, 95], [2.49, 465, 118]);
    return [
      t(`按住 ${mod} 依次点两张卡片。数字代表填入顺序，切换分类后还能继续选。`,
        `Hold ${mod} and click two cards in order. Numbers show the sequence. Keep selecting across categories.`),
      wayland ? t("松开 Ctrl，右键点击已选卡片，选「合并复制」。",
        "Release Ctrl, right-click a selected card and choose Copy together.")
        : t(`松开 ${mod}，按住任意已选卡片拖向输入框。叠放卡片上的数字是总数。`,
          `Release ${mod} and drag a selected card into your editor. The badge shows how many cards are moving.`),
      wayland ? t("回到输入框按 Ctrl + V，两段文字会依次换行填入。", "Press Ctrl + V in your editor to insert the text on separate lines.")
        : t("在输入框松手，两段文字按顺序换行填入。也能混选图片和文件，显示方式由接收应用决定。",
          "Drop to insert text on separate lines. Mix in images or files when the destination supports them."),
    ];
  },

  smart({ show, add, type, cursor, press }) {
    const sample = box(0, 0, 184, 95, 6, "var(--demo-poster)")
      + '<path d="M0 90Q42 40 108 72T184 39V95H0Z" fill="#6494e9" opacity=".28"/>'
      + '<circle cx="154" cy="21" r="10" fill="#ffd277"/>'
      + text(13, 40, minutes, 17, blue, 680) + text(13, 61, "FRI   /   14:00", 11, muted, 600);
    show(panel(208, 137) + glyph(12, 9, "image", green) + text(32, 21, t("截图", "Screenshot"), 12, muted)
      + group(12, 30, sample), 26, 14);
    show(panel(216, 137) + glyph(13, 10, "scan") + text(33, 22, t("搜索图片内容", "Search image text"))
      + group(174, 7, switchOn(false)) + box(12, 37, 192, 26, 6, field) + glyph(21, 43, "search", muted),
      278, 14);
    show(switchOn(), 452, 21, .33);
    press(463, 30, .29);
    add(box(0, 0, 176, 4, 2, "#2798e9"), [.48, 42, 47, 1, 0], [.6, 42, 51], [1.28, 42, 128], [1.36, 42, 131, 1, 0]);
    show(box(0, 0, chinese ? 77 : 127, 26, 4, "#ffbf302f", "#e8a424"), 47, 65, .94);
    show(success(t("识别完成", "Indexed"), 113), 326, 97, 1.36, 2.09, 5);
    type(query, 320, 68, 2.16);
    show(box(0, 0, 191, 52, 6, wash, blue) + group(6, 5, `<g transform="scale(.43)">${sample}</g>`)
      + glyph(95, 10, "image", green) + text(95, 39, minutes, 11), 290, 88, 2.58, undefined, 6);
    press(332, 65, 2.1);
    cursor([0, 355, 89], [.28, 463, 30], [.55, 473, 52], [1.8, 473, 52], [2.1, 332, 65], [2.42, 414, 78], [2.87, 447, 123]);
    return [
      /Linux/.test(navigator.userAgent)
        ? t("先安装 Tesseract 和中英文语言包，在「图片索引」填 chi_sim+eng，开启「搜索图片内容」。",
          "Install Tesseract and English data, set the language to eng in Image Indexing and turn on Search Image Contents.")
        : t("打开「搜索图片内容」，让本机识别截图中的文字。无需配置大模型或上传图片。",
          "Turn on Search Image Contents to read text on this device. No AI key or upload is needed."),
      t("识别需要一点时间。可在「设置 → GGGclip → 图片索引」查看已处理的张数。",
        "Indexing takes time. Check the number processed under Settings → GGGclip → Image Indexing."),
      t("在历史里输入截图中的「会议」，就能找到这张图。再按空格查看大图。",
        "Search History for “Meet” from the screenshot, then select the result and press Space."),
    ];
  },

  sharing({ show, cursor, press, keys }) {
    const name = minutes + ".pdf";
    show(history(217) + group(10, 63, card(name, 197, -1, "file", t("文件夹", "Files"))), 18, 15);
    show(panel(235, 136) + glyph(14, 13, "file") + text(36, 25, name, 13, ink, 620)
      + box(12, 38, 211, 1, 0, edge) + glyph(14, 50, "link") + text(36, 62, t("局域网文件共享", "Local file sharing"), 13, ink, 600),
      265, 15, .67, undefined, 6);
    keys(t("空格", "Space"), 367, 61, .34, .71);
    show(center(91, t("15 分钟 ⌄", "15 min ⌄")), 278, 106, .79, 2.32);
    show(center(107, t("生成分享链接", "Create Link"), blue, "var(--button-ink)"), 380, 106, .79, 2.32);
    show(box(0, 0, 91, 24, 6, "none", blue), 278, 106, 1.3, 1.69);
    show(center(107, t("复制链接", "Copy Link")), 278, 106, 2.36, 3.5);
    show(center(94, t("停止分享", "Stop"), field, "var(--danger)"), 393, 106, 2.36, 3.5);
    show(success(t("已复制链接", "Link copied"), 134), 54, 65, 2.78, 3.35, 5);
    show(success(t("已停止分享", "Sharing off"), 134), 301, 103, 3.55, undefined, 5);
    press(115, 114, .28); press(320, 118, 1.25); press(426, 118, 2.25); press(337, 118, 2.71); press(438, 118, 3.49);
    cursor([0, 194, 59], [.28, 115, 114], [.8, 161, 128], [1.25, 320, 118], [1.74, 348, 119],
      [2.25, 426, 118], [2.71, 337, 118], [3.48, 438, 118], [3.82, 456, 130]);
    return [
      t("先在设置中启用「文件共享」。复制一个文件，选中它的卡片，按空格预览。",
        "Enable File Sharing in Settings. Copy a file, select its card and press Space."),
      t("选择链接有效期。分享期间让电脑和 GGGclip 保持运行，原文件也要留在原处。",
        "Choose an expiry time. Keep the file in place and leave the computer and GGGclip running."),
      t("点「生成分享链接」，再复制链接或出示二维码。只分享给同一局域网内可信任的人。",
        "Create the link and copy it or show its QR code. Share only with trusted people on your network."),
      t("点「停止分享」会中断下载。链接自然到期时，已开始的下载仍可继续。",
        "Stop interrupts downloads. If the link expires naturally, transfers already in progress can finish."),
    ];
  },

  capture({ show, press, keys, cursor }) {
    const head = panel(236, 136) + logo(12, 10) + text(38, 24, "GGGclip", 13, ink, 600)
      + glyph(145, 11, "clipboard") + glyph(177, 11, "pin", muted) + glyph(207, 11, "settings", muted);
    show(head, 262, 15);
    show(editor(204, 124) + text(17, 64, line, 14) + box(12, 75, 174, 39, 0) + text(17, 97, room, 14), 22, 21);
    show(panel(166, 78) + glyph(13, 14, "pause") + text(37, 26, t("暂停捕获", "Pause capture"))
      + group(6, 44, chip(t("追加复制", "Append copies"), 154, "append")), 315, 54, .18, 1.24, 6);
    show(text(0, 0, t("正在追加复制 · 60 秒", "Appending · 60 s"), 11, blue), 278, 66, 1.33, 2.65);
    show(box(0, 0, 117, 21, 4, "#6098fb50"), 37, 68, 1.38, 2.06);
    show(box(0, 0, chinese ? 76 : 88, 21, 4, "#6098fb50"), 37, 102, 2.1, 2.81);
    show(box(0, 0, 210, 62, 7, wash, blue) + text(13, 24, line, 13), 275, 77, 1.7, undefined, 5);
    show(text(0, 0, room, 13), 288, 124, 2.42, undefined, 5);
    keys(mac ? "⌘ C" : "Ctrl+C", 180, 100, 1.53, 1.91);
    keys(mac ? "⌘ C" : "Ctrl+C", 180, 100, 2.23, 2.56);
    show(chip(t("结束追加复制", "End append"), 155, "append"), 325, 49, 2.82, 3.5);
    show(success(t("已合并 2 段", "Two parts joined"), 147), 54, 66, 3.6, undefined, 4);
    press(414, 34, .14); press(407, 110, 1.2); press(403, 61, 3.4);
    cursor([0, 344, 65], [.14, 414, 34], [.6, 416, 76], [1.19, 407, 110], [1.52, 123, 82], [2.2, 86, 117],
      [2.6, 177, 119], [3.05, 414, 34], [3.4, 403, 61], [3.78, 458, 78]);
    return [
      t("顶部剪贴板菜单可暂停捕获。复制隐私信息前先暂停，之后从同处恢复。",
        "Use the clipboard menu to pause capture before handling sensitive data. Resume from the same menu."),
      t("要一次粘贴多段文字，先开启捕获，选「追加复制」，再复制第一段。",
        "To collect several lines with capture on, choose Append and copy the first passage."),
      t("60 秒内继续复制。文字会逐段换行合并到同一张卡片，图片和文件仍单独保存。",
        "Keep copying for 60 seconds. Text joins the same card on new lines. Images and files stay separate."),
      t("点「结束追加复制」或等倒计时结束。选中这张卡片即可一次回贴全部文字。",
        "Stop appending or wait for the timer to end. Paste the combined card to insert every line."),
    ];
  },

  edit({ show, press, type, cursor }) {
    const title = t("例会时间", "Weekly sync");
    show(history(235) + group(10, 63, card(line, 215)), 28, 15);
    show(panel(189, 119) + glyph(16, 13, "eye") + text(41, 25, t("预览", "Preview"))
      + glyph(16, 39, "pin") + text(41, 51, t("置顶", "Pin"))
      + group(8, 62, chip(t("重命名…", "Rename…"), 171, "text"))
      + glyph(16, 94, "code") + text(41, 106, t("编辑纯文本…", "Edit Plain Text…")), 294, 24, .28, 1.24, 7);
    show(panel(202, 111) + text(13, 25, t("片段名称", "Clip name"), 13, ink, 600)
      + box(12, 37, 178, 25, 6, field, blue) + group(108, 75, center(82, t("保存", "Save"))), 287, 28, 1.31, 2.36, 8);
    type(title, 310, 82, 1.39, 2.37);
    show(box(0, 0, 215, 74, 8, wash, blue) + glyph(11, 9, "document") + text(33, 21, title, 13, ink, 650)
      + text(11, 47, line, 13), 38, 78, 2.4);
    show(success(t("名称已更新", "Name saved"), 140), 317, 70, 2.56, undefined, 6);
    press(171, 118, .24); press(382, 99, 1.2); press(436, 115, 2.32);
    cursor([0, 81, 52], [.24, 171, 118], [.76, 370, 71], [1.2, 382, 99], [1.54, 431, 88], [2.32, 436, 115], [2.76, 165, 103]);
    return [
      t("右键卡片可置顶、重命名或编辑。置顶让它排在列表前面，不会创建桌面浮窗。",
        "Right-click for Pin, Rename and Edit. Pin keeps the clip near the top without creating a floating card."),
      t("选「重命名」，输入好记的名字。下次可直接搜这个名字。清空名称并保存可恢复默认显示。",
        "Rename a clip to find it by name. Clear the name and save to return to the default label."),
      t("保存名称会保留正文。要改内容请用「编辑纯文本」，保存富文本时会丢失原格式。",
        "The name changes, the content stays. Edit Plain Text changes the content and removes rich formatting."),
    ];
  },

  cards({ show, press, cursor }) {
    const rows = [t("内容类型", "Content type"), t("来源 App", "Source app"), t("当前剪贴板轮廓", "Clipboard outline")];
    show(panel(213, 136) + glyph(13, 12, "checklist") + text(36, 24, t("显示元素", "Visible elements"), 13, ink, 650)
      + rows.map((label, i) => box(15, 43 + i * 29, 15, 15, 4, field, edge) + text(39, 55 + i * 29, label)).join(""), 24, 15);
    show(panel(225, 136) + glyph(13, 12, "grid") + text(35, 24, t("实时预览", "Live preview"), 13, ink, 650)
      + box(12, 38, 201, 85, 9, paper, edge) + text(24, 86, line, 14), 270, 15);
    show(glyph(0, 0, "check"), 39, 58, .27);
    show(glyph(0, 0, "document") + text(19, 12, t("文本", "Text"), 11, muted), 294, 64, .33);
    show(glyph(0, 0, "check"), 39, 87, 1.31);
    show(glyph(0, 0, "app", muted) + text(19, 12, notes, 11, muted), 294, 115, 1.37);
    show(glyph(0, 0, "check"), 39, 116, 2.34);
    show(`<rect width="201" height="85" rx="9" fill="none" stroke="${blue}" stroke-width="1.5" stroke-dasharray="4 3"/>`, 282, 53, 2.4);
    press(47, 66, .25); press(47, 94, 1.26); press(47, 124, 2.31);
    cursor([0, 144, 54], [.25, 47, 66], [.7, 124, 77], [1.26, 47, 94], [1.72, 173, 110], [2.31, 47, 124], [2.8, 260, 111]);
    return [
      t("在「设置 → 卡片」勾选要显示的元素。内容类型能区分文本、链接、图片等片段。",
        "Select visible elements in Settings → Cards. Content type helps distinguish text, links and images."),
      t("开启「来源 App」显示应用图标和名称。隐藏它不影响按来源筛选。",
        "Show Source App to see the icon and name. Hiding it leaves app filters available."),
      t("虚线标出当前剪贴板，淡色底标出选中项。各项含义可点「功能与选项」查看。",
        "The dashed outline marks the clipboard. A tint marks selection. Find the other controls under Features and options."),
    ];
  },

  preview({ show, press, cursor, keys }) {
    const title = t("项目计划", "Project plan");
    show(history(230) + group(10, 63, card("Plan.md", 210, -1, "file", t("文件夹", "Files"))), 144, 15, 0, .65, 4);
    keys(t("空格", "Space"), 415, 65, .25, .68);
    show(panel(458, 144) + glyph(15, 12, "file") + text(37, 24, "Plan.md", 14, ink, 620)
      + group(313, 7, center(132, t("保存到原文件", "Save to file")))
      + box(13, 41, 205, 89, 6, field) + text(26, 63, "# " + title, 12, blue)
      + box(229, 42, 2, 88, 1, edge) + text(246, 67, title, 17, ink, 650), 31, 11, .68, undefined, 7);
    show(text(0, 0, "- " + room) + caretAt(), 57, 99, 1.38);
    function caretAt() { return group(chinese ? 73 : 72, -12, caret(14)); }
    show(text(0, 0, "•  " + room, 13), 277, 105, 1.56, undefined, 6);
    show(success(t("已保存到原文件", "Saved to file"), 144), 176, 65, 2.59, undefined, 6);
    press(244, 116, .18); press(112, 100, 1.21); press(404, 31, 2.53);
    cursor([0, 199, 89], [.18, 244, 116], [.76, 325, 100], [1.21, 112, 100], [1.94, 260, 109], [2.53, 404, 31], [2.83, 455, 64]);
    return [
      t("选中文件卡片后按空格。可阅读文本、查看图片或播放支持的音视频，具体格式取决于系统。",
        "Press Space on a file. View text, images or supported audio and video. Formats vary by system."),
      t("打开可编辑的 Markdown 文件，在左栏修改源码，右栏会实时更新。拖动中线可调整宽度。",
        "Edit Markdown on the left to see live output on the right. Drag the divider to resize the panes."),
      t("「保存到原文件」会改动磁盘上的文件。若原文件已被其他程序修改，请先核对版本。",
        "Save to File changes the original on disk. Check for outside edits before replacing anything."),
    ];
  },

  translation({ show, press, cursor }) {
    show(panel(468, 137) + glyph(13, 12, "document") + text(35, 24, t("片段预览", "Preview"), 13, ink, 650)
      + box(13, 38, 210, 87, 7, field) + text(25, 64, line, 14)
      + group(127, 90, center(84, t("翻译", "Translate"))), 26, 15);
    show(text(0, 0, t("译为", "To")) + group(37, -16, center(114, t("英语 ⌄", "Chinese ⌄")))
      + box(0, 21, 204, 1, 0, edge), 273, 49, .47, undefined, 4);
    show(text(0, 0, t("Meeting on Friday at 2 PM", "周五下午两点"), 13)
      + group(68, 11, center(120, t("复制译文", "Copy translation"))), 273, 95, 1.54, undefined, 6);
    show(glyph(0, 0, "check", green, 17), 316, 109, 2.49);
    press(192, 117, .4); press(368, 45, 1.26); press(393, 119, 2.44);
    cursor([0, 141, 86], [.39, 192, 117], [.81, 259, 91], [1.26, 368, 45], [1.87, 404, 77], [2.44, 393, 119], [2.84, 455, 129]);
    return [
      t("在文字预览中点「翻译」。图片先点「提取文字」。可用的翻译方式取决于系统和模型配置。",
        "Choose Translate in a text preview. For images, extract text first. Available methods vary by system and model."),
      t("选择目标语言。使用大模型时，会提交当前编辑框全文，包括尚未保存的修改。",
        "Choose a target language. Model translation submits the entire editor content, including unsaved changes."),
      t("点「复制译文」更新剪贴板。关闭翻译后，原文和编辑草稿仍在。",
        "Copy Translation puts the result on your clipboard. Close translation to return to your draft."),
    ];
  },

  model({ show, press, cursor }) {
    const form = panel(264, 142) + glyph(13, 10, "server") + text(37, 23, t("模型服务", "Model service"), 13, ink, 620)
      + box(12, 34, 240, 23, 5, field) + text(20, 50, "https://api.example.com/v1", 12, muted)
      + box(12, 63, 117, 23, 5, field) + text(19, 79, "example-model", 11)
      + box(136, 63, 116, 23, 5, field) + text(147, 79, "••••••••", 12, muted)
      + group(12, 104, center(117, t("测试连接", "Test connection"))) + group(139, 104, center(113, t("保存", "Save"), blue, "var(--button-ink)"));
    show(form, 14, 12);
    show(panel(210, 142) + glyph(11, 11, "privacy") + text(32, 23, t("数据与隐私", "Data and privacy"), 13, ink, 620)
      + text(13, 53, t("允许云端分析", "Cloud analysis")) + group(166, 39, switchOn(false))
      + text(13, 86, t("发送图片给模型", "Send images")) + group(166, 72, switchOn(false))
      + text(13, 119, t("发送搜索词", "Send searches")) + group(166, 105, switchOn(false)), 295, 12);
    show(box(0, 0, 240, 23, 5, "none", blue), 26, 46, .27, .94);
    show(success(t("连接成功", "Connected"), 129), 75, 64, 1.34, 1.62, 4);
    show(box(0, 0, 196, 29, 7, "none", blue), 302, 46, 2.09, 2.8);
    show(box(0, 0, 196, 63, 7, "none", blue), 302, 78, 2.97);
    press(92, 128, 1.24); press(211, 128, 1.79);
    cursor([0, 66, 95], [.27, 157, 58], [.8, 196, 87], [1.23, 92, 128], [1.79, 211, 128], [2.42, 439, 61], [3.15, 436, 93], [3.6, 442, 128]);
    return [
      t("大模型是可选功能。在「设置 → 大模型」选服务商，填写实际地址、模型名称和所需密钥。",
        "AI is optional. Under AI Model, select a provider and enter its real address, model and required key."),
      t("先测试连接，确认成功后点「保存」。测试使用示例数据。需要智能分类时再开启大模型索引。",
        "Test with sample data and save after success. Enable model indexing if you want AI categories."),
      t("云端分析需要另行允许。授权前先确认服务方和传输内容。HTTP 会明文传输密钥和请求。",
        "Cloud analysis requires consent. Check the provider and data first. HTTP exposes keys and requests."),
      t("图片和搜索词分别控制。即使关闭发送图片，识别出的文字也可能作为文本发送。",
        "Images and search terms have separate controls. Extracted text may be sent even when images are off."),
    ];
  },

  backup({ show, add, press, cursor }) {
    const settings = (label: string, action: string) =>
      panel(196, 125) + glyph(15, 14, "settings") + text(35, 26, label, 13, ink, 620)
      + box(12, 40, 172, 1, 0, edge) + glyph(15, 52, "archive") + text(37, 64, t("备份", "Backup"))
      + group(14, 83, center(168, action));
    show(settings(t("原设备", "Old computer"), t("导出备份…", "Export Backup…")), 22, 21);
    show(settings(t("新设备", "New computer"), t("导入备份…", "Import Backup…")), 302, 21);
    const file = panel(49, 54) + glyph(11, 13, "archive", blue, 27);
    add(file, [.31, 89, 81, .52, 0], [.7, 236, 54], [1.53, 236, 54], [1.86, 394, 87, .5, 0]);
    show(success(t("已合并历史和分类", "History merged"), 175), 313, 98, 1.91, undefined, 5);
    press(123, 116, .26); press(407, 116, 1.4);
    cursor([0, 64, 79], [.26, 123, 116], [.73, 184, 127], [1.4, 407, 116], [1.95, 461, 134]);
    return [
      t("在「设置 → GGGclip → 备份」点「导出备份」。备份含历史和图片，请保存在可信位置。",
        "Go to Settings → GGGclip → Backup and export. Store your history and images somewhere private."),
      t("在新设备点「导入备份」，选择 GGGclip 或旧版 PasteDepot 的备份文件。",
        "On the new computer, import a GGGclip or legacy PasteDepot backup file."),
      t("历史和分类会合并，重复记录保留本机版本。文件卡片只存路径，原文件需另行迁移。",
        "Local clips win on duplicates. File cards keep paths only, so move the original files separately."),
    ];
  },
};

export function buildDemo(topic: string, options: DemoOptions) {
  const track = timeline();
  const captions = lessons[topic](track, options);
  return { captions, layers: track.layers };
}

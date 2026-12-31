import { invoke } from "@tauri-apps/api/core";
import { explainFields, openManual } from "./manual";
import { mountDemo } from "./guide-player";
import appIcon from "./app-icon.png";
import { enhanceChoices } from "./choice";
import { chinese, tr } from "./i18n";
import { bindSettingsHelp, toggle } from "./settings";
import type { Settings, Snapshot } from "./types";
import { button, byId, esc, icon } from "./ui";
import "./guide.css";

const t = (zh: string, en: string) => (chinese ? zh : en);
const chapters = [
  [t("历史", "History"), ["history", "search", "categories", "capture"]],
  [t("回贴与预览", "Actions"), ["paste", "startup", "preview", "translation"]],
  [t("卡片", "Cards"), ["desktop", "selection", "edit", "cards"]],
  [t("更多", "More"), ["smart", "sharing", "backup", "model"]],
] as const;
const field = (name: string) => byId<HTMLInputElement>("guide-" + name);
const control = (name: string) => byId<HTMLInputElement>("pref-" + name);
const mac = /Mac/.test(navigator.userAgent);

function pages({ settings, wayland }: Snapshot, initial: boolean) {
  const copy = (name: string, label: string) =>
    `<label class="setting-row">${esc(label)}<select id="guide-${name}">${control(name).innerHTML}</select></label>`;
  const tip = (glyph: string, title: string, text: string) =>
    `<div class="guide-tip">${icon(glyph)}<div><strong>${esc(title)}</strong><p>${esc(text)}</p></div></div>`;
  const demo = (title: string) => `<div class="guide-demo"></div><h2 tabindex="-1">${title}</h2>`;
  const after = initial ? t("完成或跳过后才开始记录。", "Capture starts after you finish or skip. ") : "";
  return `
    <section>
      ${demo(t("保存剪贴板历史", "Keep a clipboard history"))}
      <div class="settings-section">
        ${toggle("guide-capture", tr("捕获剪贴板"), settings.capture)}
        <p class="muted">${after}${t("记录保存在本机。复制敏感信息前，可从面板顶部的剪贴板菜单暂停捕获。",
          "Clips stay on this device. Pause capture in the clipboard menu before copying sensitive data.")}</p>
        ${copy("retention", tr("历史保留天数"))}
        <p class="muted">${t("到期后只清理未置顶的历史记录。选择「不限制天数」可全部保留。",
          "Only expired, unpinned history is removed. Choose No Limit to keep everything.")}</p>
      </div>
      ${wayland ? tip("app", "Wayland", t("后台捕获能力取决于当前桌面环境。", "Background capture depends on your desktop environment.")) : ""}
    </section>
    <section>
      ${demo(t("快捷键与回贴", "Shortcuts and pasting"))}
      <div class="settings-section">
        <div id="guide-shortcuts"></div>
        ${wayland ? "" : `<p class="muted">${t("录制或清除快捷键会立即保存。按 Esc 取消录制。", "Recording or clearing a shortcut saves it immediately. Esc cancels recording.")}</p>`}
      </div>
      <div class="settings-section">
        ${toggle("guide-paste", tr("回贴时自动粘贴"), settings.autoPaste)}
        <p class="muted">${wayland
          ? t("当前 Wayland 会话不支持自动粘贴，请右键复制后按 Ctrl + V。", "On Wayland, right-click to copy, then paste using Ctrl + V.")
          : mac
          ? t("自动回贴和鼠标快捷键需要辅助功能权限。可以稍后授权，先用 ⌘ + V 手动粘贴。", "Auto paste and mouse shortcuts require Accessibility access. You can grant it later and use ⌘ + V for now.")
          : t("关闭后，双击或回车只会更新剪贴板。切回输入框后按 Ctrl + V 粘贴。", "When off, double-click or Enter copies the clip. Use Ctrl + V in the destination.")}</p>
        <div id="guide-access"></div>
      </div>
    </section>
    <section>
      ${demo(t("后台运行与桌面卡片", "Background and desktop cards"))}
      <div class="settings-section">
        ${copy("desktop-click", t("桌面卡片粘贴方式", "Paste from desktop cards"))}
        ${toggle("guide-desktop-restore", tr("粘贴后恢复剪贴板"), settings.desktopRestoreClipboard)}
        ${toggle("guide-autostart", tr("开机自动启动"), false)}
        <p class="muted" id="guide-start-note"></p>
      </div>
    </section>
    <section>
      ${demo(t("图片搜索与更多功能", "Image search and more"))}
      <div class="settings-section">
        ${toggle("guide-ocr", tr("搜索图片内容"), settings.ocr)}
        <p class="muted">${mac ? t("使用 macOS 在本机识别图片中的文字和常见物体。关闭后暂停识别并隐藏匹配结果。",
          "macOS finds text and common objects locally. Turning this off pauses indexing and hides those matches.")
          : /Windows/.test(navigator.userAgent)
          ? t("已内置离线中英文识别。可在「图片索引」中更改识别语言。", "Offline Chinese and English recognition is included. Adjust the language under Image Indexing.")
          : t("Linux 需要本机安装 Tesseract 和相应的语言数据。", "On Linux, install Tesseract and the language data for your images.")}</p>
      </div>
      ${tip("sparkles", t("按需使用大模型", "Optional AI features"), t("智能分类和翻译可在「大模型」中配置。云端分析需另行授权，基础功能无需密钥。",
        "Set up AI categories or translation under AI Model. Cloud analysis needs consent. Basic features need no key."))}
      ${tip("help", t("随时重看演示", "Watch again"), t("设置右上角的问号里可以重看引导、打开图文说明，或搜索功能与选项。",
        "Use the question mark in the upper-right corner of Settings to replay this guide, view illustrations or search the manual."))}
    </section>`;
}

export function bindGuide(
  initial: boolean,
  getSnapshot: () => Snapshot,
  save: (patch: Partial<Settings>) => Promise<void>,
  toast: (message: string, error?: boolean) => void
) {
  const open = byId("open-guide");
  function demoDefaults() {
    const { wayland, accessibility, restartRequired, settings } = getSnapshot();
    return {
      wayland,
      manual: wayland || (mac && !accessibility) || restartRequired,
      shortcut: byId("shortcut-warning").classList.contains("hidden") && control("shortcut").value
        ? byId("shortcut-label").textContent ?? "" : "",
      autoPaste: settings.autoPaste,
      doubleClick: settings.desktopDoubleClick,
      restore: settings.desktopRestoreClipboard,
    };
  }
  const form = byId("settings-form");
  explainFields(form);
  const help = bindSettingsHelp(form);
  byId("open-manual").onclick = () => {
    const top = form.querySelector(".settings-scroll")!.getBoundingClientRect().top;
    const sections = form.querySelectorAll(".settings-pane:not(.hidden) .settings-section");
    const visible = Array.from(sections).find(s => s.getBoundingClientRect().bottom > top + 20);
    openManual(visible?.querySelector("[id]")?.id, demoDefaults);
  };
  open.onclick = () => start(false);
  if (initial) start(true);

  function start(first: boolean) {
    if (byId("guide")) return;
    const snapshot = getSnapshot();
    const original = { ...snapshot.settings };
    const guide = document.createElement("section");
    guide.id = "guide";
    guide.setAttribute("aria-label", t("使用引导", "Setup guide"));
    guide.innerHTML = `
      <header>
        <img src="${appIcon}" alt="" width="25" height="25">
        <strong>GGGclip</strong><span>${t("使用引导", "Setup guide")}</span>
        ${button("guide-manual", t("功能与选项", "Features & options"), "help", "minimal")}
        ${button("guide-skip", t("跳过", "Skip"), undefined, "minimal")}
      </header>
      <ol>${chapters.map(([label], i) => `<li><button type="button"><span>${i + 1}</span>${label}</button></li>`).join("")}</ol>
      <div id="guide-step">${pages(snapshot, first)}</div>
      <p id="guide-error" role="alert"></p>
      <footer>
        <span>${t("跳过不保存草稿，快捷键已单独保存。", "Skip discards drafts except saved shortcuts.")}</span>
        <button type="button" id="guide-scroll" hidden>${icon("arrowDown")}<b></b></button>
        ${button("guide-back", t("上一步", "Back"))}
        ${button("guide-next", t("下一步", "Next"), undefined, "accent")}
      </footer>`;
    form.after(guide);
    form.inert = true;
    form.classList.add("guide-covered");
    const body = byId("guide-step");
    const back = byId<HTMLButtonElement>("guide-back");
    const next = byId<HTMLButtonElement>("guide-next");
    const skip = byId<HTMLButtonElement>("guide-skip");
    const scroll = byId<HTMLButtonElement>("guide-scroll");
    const error = byId("guide-error");
    const life = new AbortController();
    const { signal } = life;
    field("retention").value = String(original.retentionDays);
    field("desktop-click").value = original.desktopDoubleClick ? "double" : "single";
    field("paste").disabled = snapshot.wayland;
    enhanceChoices(guide);
    explainFields(guide);
    byId("guide-manual").onclick = () =>
      openManual(body.querySelector<HTMLElement>(".demo-player")?.dataset.topicId, demoOptions);

    // Move the live recorder into the guide, keeping its OS registration,
    // validation, focus handling and shortcut conflict messages intact.
    const moved = new Map<Element, Comment>();
    const borrow = (node: Element, target: string) => {
      const slot = document.createComment("guide");
      moved.set(node, slot);
      node.replaceWith(slot);
      byId(target).append(node);
    };
    for (const row of form.querySelectorAll(".shortcut-row, .mouse-presets, #shortcut-note")) borrow(row, "guide-shortcuts");
    const access = byId("open-accessibility")?.parentElement;
    if (access) borrow(access, "guide-access");

    const startup = control("autostart");
    const draft = field("autostart");
    let before = startup.checked;
    function syncStartup() {
      if (draft.checked === before || draft.disabled) draft.checked = startup.checked;
      before = startup.checked;
      draft.disabled = startup.disabled;
      const note = byId("guide-start-note");
      note.textContent = startup.disabled
        ? byId("autostart-status").textContent
        : t("默认开启。登录后只在后台运行，用快捷键或应用入口打开历史。", "On by default. Run in the background at login without opening the main window. Turn it off here if you prefer.");
    }
    draft.checked = before;
    syncStartup();
    startup.addEventListener("autostart-status", syncStartup, { signal });

    let step = 0;
    let busy = false;
    let stopDemo: (() => void) | undefined;
    // At small window sizes the entire settings block can fit below the fold.
    // Keep a route to it visible even on platforms with overlay scrollbars.
    function checkOverflow() {
      const travel = body.scrollHeight - body.clientHeight;
      scroll.hidden = travel <= 16;
      const up = body.scrollTop > travel / 2;
      const label = up ? t("返回演示", "Demo") :
        step === 1 && mac ? t("回贴与权限", "Paste & access") : t("下方设置", "Settings");
      if (scroll.lastChild!.textContent !== label) scroll.lastChild!.textContent = label;
      scroll.classList.toggle("up", up);
    }
    scroll.onclick = () => {
      body.scrollTop = scroll.classList.contains("up") ? 0 : body.scrollHeight;
    };
    body.addEventListener("scroll", checkOverflow, { passive: true, signal });
    const size = new ResizeObserver(checkOverflow);
    size.observe(body);
    for (const page of body.children) size.observe(page);
    const tabs = guide.querySelectorAll<HTMLButtonElement>("ol li button");
    tabs.forEach((tab, i) => { tab.onclick = () => show(i); });
    function refreshDemo() {
      if (step < 3) body.children[step].querySelector(".guide-demo")?.dispatchEvent(new Event("demo-refresh"));
    }
    for (const name of ["desktop-click", "desktop-restore", "paste"]) {
      field(name).addEventListener("change", refreshDemo, { signal });
    }
    const recorder = new MutationObserver(refreshDemo);
    recorder.observe(byId("shortcut-label"), { childList: true });
    if (mac) recorder.observe(byId("access-status"), { childList: true });
    function demoOptions() {
      return {
        ...demoDefaults(),
        autoPaste: field("paste").checked,
        doubleClick: field("desktop-click").value === "double",
        restore: field("desktop-restore").checked,
      };
    }
    function show(index: number) {
      if (busy || index < 0 || index >= chapters.length) return;
      stopDemo?.();
      step = index;
      body.dataset.step = String(step + 1);
      [...body.children].forEach((panel, i) => panel.classList.toggle("hidden", i !== step));
      stopDemo = mountDemo(body.children[step].querySelector<HTMLElement>(".guide-demo")!, chapters[step][1], demoOptions);
      tabs.forEach((item, i) => {
        if (i === step) item.setAttribute("aria-current", "step");
        else item.removeAttribute("aria-current");
        item.closest("li")!.classList.toggle("done", i < step);
      });
      back.disabled = step === 0;
      next.textContent = step < chapters.length - 1 ? t("下一步", "Next") : t("完成", "Finish");
      body.scrollTop = 0;
      checkOverflow();
      body.children[step].querySelector("h2")?.focus({ preventScroll: true });
    }

    async function apply() {
      const fields = {
        capture: "capture", retentionDays: "retention", autoPaste: "paste", desktopDoubleClick: "desktop-click",
        desktopRestoreClipboard: "desktop-restore", ocr: "ocr",
      } as const;
      const values = {
        capture: field("capture").checked,
        retentionDays: Number(field("retention").value),
        autoPaste: field("paste").checked,
        desktopDoubleClick: field("desktop-click").value === "double",
        desktopRestoreClipboard: field("desktop-restore").checked,
        ocr: field("ocr").checked,
      };
      const keys = (Object.keys(fields) as (keyof typeof fields)[]).filter((key) => values[key] !== original[key]);
      const enabled = draft.checked;
      const changeLogin = !draft.disabled && enabled !== before;
      const previous = changeLogin ? await invoke<boolean>("autostart_enabled") : enabled;
      const setLogin = async (enabled: boolean) => {
        const actual = await invoke<boolean>("set_autostart", { enabled });
        if (actual !== enabled) throw new Error(tr("无法更改开机启动设置，请检查系统登录项权限"));
      };
      try {
        if (previous !== enabled) await setLogin(enabled);
        try {
          if (keys.length) await save(Object.fromEntries(keys.map((key) => [key, values[key]])));
        } catch (err) {
          // The OS login item and the preferences database are separate writes.
          // Undo only our own change and keep the draft available for retry.
          if (previous !== enabled) {
            try {
              await setLogin(previous);
            } catch {
              const actual = await invoke<boolean>("autostart_enabled").catch(() => undefined);
              if (actual !== previous) {
                const status = actual === undefined
                  ? t("无法确认开机启动状态，请检查系统登录项。", "Check the login item in system settings.")
                  : actual
                    ? t("开机启动仍然开启。", "Launch at login is still on.")
                    : t("开机启动仍然关闭。", "Launch at login is still off.");
                throw new Error(t("其他设置未保存。", "Other settings were not saved. ") + status);
              }
            }
          }
          throw err;
        }
      } finally {
        if (changeLogin) startup.dispatchEvent(new Event("autostart-refresh"));
      }
      for (const key of keys) {
        const name = fields[key];
        const target = control(name);
        if (target.type === "checkbox") target.checked = field(name).checked;
        else {
          target.value = field(name).value;
          target.dispatchEvent(new Event("change"));
        }
      }
      Object.assign(original, values);
    }

    function dispose() {
      if (signal.aborted) return;
      life.abort();
      recorder.disconnect();
      size.disconnect();
      stopDemo?.();
      for (const [row, slot] of moved) slot.replaceWith(row);
      guide.remove();
      form.inert = false;
      form.classList.remove("guide-covered");
      help.focus({ preventScroll: true });
    }

    async function finish(commit: boolean) {
      if (busy) return;
      busy = true;
      back.disabled = next.disabled = skip.disabled = true;
      body.inert = true;
      error.textContent = "";
      try {
        if (commit) await apply();
        if (first) await invoke("finish_guide");
        dispose();
      } catch (err) {
        busy = false;
        body.inert = false;
        back.disabled = step === 0;
        next.disabled = skip.disabled = false;
        error.textContent = tr(err instanceof Error ? err.message : String(err));
        if (!error.textContent) toast(t("请稍后重试", "Please try again."), true);
      }
    }

    back.onclick = () => show(step - 1);
    next.onclick = () => step < chapters.length - 1 ? show(step + 1) : void finish(true);
    skip.onclick = () => void finish(false);
    form.closest("dialog")?.addEventListener("close", dispose, { signal });
    document.addEventListener("keydown", (event) => {
      if (event.isComposing || event.defaultPrevented || event.key !== "Escape" || byId("feature-manual")) return;
      if (guide.querySelector('[aria-expanded="true"], .shortcut-row button[aria-pressed="true"]')) return;
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) void finish(false);
    }, { capture: true, signal });
    show(0);
  }
}

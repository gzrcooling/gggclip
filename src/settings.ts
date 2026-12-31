import { invoke } from "@tauri-apps/api/core";
import { chinese, tr } from "./i18n";
import { button, byId, date, esc, icon, iconButton, option } from "./ui";
import type { Snapshot } from "./types";
import "./settings.css";
import "./intelligence.css";
export { bindIntelligence } from "./intelligence";

export function toggle(id: string, label: string, checked: boolean, square = false) {
  return `<label class="toggle-row ${square ? "check-row" : "switch-row"}">
    <input type="checkbox" ${square ? "" : 'role="switch"'} id="${id}" ${checked ? "checked" : ""}>
    <span aria-hidden="true" class="toggle-mark">${square ? icon("check") : ""}</span>
    <span>${esc(label)}</span></label>`;
}

export function durationOptions(minutes: number, custom = true) {
  const presets = [...new Set([15, 30, 60, 120, 240, 480, 1440, minutes])].sort((a, b) => a - b);
  return (
    presets.map((value) => option(value, value % 60 ? `${value} 分钟` : `${value / 60} 小时`, minutes)).join("") +
    (custom ? option("custom", "自定义…") : "")
  );
}

function ocrLanguageField(language: string, mac: boolean) {
  const field = `<input id="pref-ocr-language" maxlength="80" pattern="[a-zA-Z0-9_+\\-]+" required value="${esc(language)}" placeholder="eng+chi_sim" spellcheck="false">`;
  if (!/Windows/.test(navigator.userAgent))
    return `<label class="setting-row ${mac ? "hidden" : ""}">识别语言${field}</label>
      <p class="muted">${mac ? "在本机识别图片文字和常见物体。关闭后暂停识别并隐藏图片内容匹配，重新开启后继续。" : "使用本机 Tesseract 识别图片中的文字。请安装对应语言数据。"}</p>`;

  const languages = {
    "chi_sim+eng": "简体中文 + 英语",
    "chi_tra+eng": "繁体中文 + 英语",
    "chi_sim+chi_tra+eng": "简繁中文 + 英语",
    chi_sim: "简体中文",
    chi_tra: "繁体中文",
    eng: "英语",
  };
  const custom = !Object.hasOwn(languages, language);
  return `<label class="setting-row">识别语言<select id="ocr-preset">
    ${Object.entries(languages).map(([code, name]) => option(code, name, language)).join("")}
    ${option("custom", "自定义…", custom ? "custom" : language)}
  </select></label>
  <label id="ocr-custom" class="setting-row ${custom ? "" : "hidden"}">语言代码${field}</label>
  <p class="muted">内置中英文离线识别，无需安装语言包。其他语言需另装 Tesseract 和对应语言数据。</p>`;
}

export function settingsForm({ settings, smart, hasApiKey, credentialError }: Snapshot, mac: boolean) {
  const tabs = [
    ["general", "GGGclip", "clipboard"],
    ["cards", "卡片", "grid"],
    ["sharing", "文件共享", "network"],
    ["model", "大模型", "sparkles"],
  ];
  const desktopClick = settings.desktopDoubleClick ? "double" : "single";
  const provider = settings.model.url.replace(/\/+$/, "") === "https://api.deepseek.com" ? "deepseek" : "compatible";
  return `
    <form id="settings-form" class="settings-form" novalidate>
      <div class="settings-head">
        <nav class="settings-tabs" aria-label="设置分类" role="tablist">${tabs
        .map(
          ([id, name, glyph]) =>
            `<button type="button" id="tab-${id}" data-tab="${id}" role="tab" aria-controls="pane-${id}">${icon(glyph)}${name}</button>`
        )
        .join("")}</nav>
        <div class="settings-help">
          ${iconButton("settings-help", chinese ? "帮助" : "Help", "help")}
          <div id="help-actions" role="group" aria-labelledby="settings-help" hidden>
            ${button("open-guide", chinese ? "重看使用引导" : "Replay setup guide", "play")}
            ${button("open-help", chinese ? "使用说明" : "User guide", "help")}
            ${button("open-manual", chinese ? "功能与选项" : "Features and options", "search")}
            <hr>
            ${button("open-github", chinese ? "GitHub 仓库" : "GitHub repository", "arrowUpRight")}
          </div>
        </div>
      </div>
      <div class="settings-scroll">
      <div class="settings-pane" data-settings-pane="general">
        <section class="settings-section">
          <h3>${icon("clipboard")} 启动与历史</h3>
          ${toggle("pref-autostart", "开机自动启动", false)}
          <p class="muted" id="autostart-status" role="status">登录系统后在后台运行，不自动打开主界面。</p>
          ${toggle("pref-capture", "捕获剪贴板", settings.capture)}
          <label class="setting-row">历史排序<select id="pref-order">${option("copy", "最近复制", settings.recentUse ? "use" : "copy")}${option("use", "最近使用", settings.recentUse ? "use" : "copy")}</select></label>
          <label class="setting-row">历史保留天数<select id="pref-retention">
            ${[...new Set([7, 14, 30, 90, 0, settings.retentionDays])].map((days) => option(days, days ? `${days} 天` : "不限制天数", settings.retentionDays)).join("")}</select></label>
          <p class="muted">设定保留天数时会清理到期的未置顶历史。选择「不限制天数」可保留全部历史。</p>
        </section>
        <section class="settings-section">
          <h3>${icon("scan")} 图片索引</h3>
          ${toggle("pref-ocr", "搜索图片内容", settings.ocr)}
          ${ocrLanguageField(settings.ocrLanguage, mac)}
          <div id="ocr-progress-row" class="index-progress hidden"><span id="ocr-count"></span><progress id="ocr-index-progress" aria-labelledby="ocr-count"></progress></div>
          <p id="ocr-index-status" class="muted" role="status"></p>
        </section>
        <section class="settings-section">
          <h3>${icon("command")} 快捷键与回贴</h3>
          ${(["shortcut", "mouse"] as const)
            .map((name) => {
              const mouse = name === "mouse";
              const record = mouse ? "录制鼠标快捷键" : "录制键盘快捷键";
              return `<div class="shortcut-row"><span>${mouse ? "鼠标快捷键" : "键盘快捷键"}</span>
              <input id="pref-${name}" type="hidden" value="${esc(mouse ? settings.mouseShortcut : settings.shortcut)}">
              <div class="shortcut-actions">
                <span class="shortcut-warning hidden" role="img" id="${name}-warning">!</span>
                <output id="${name}-label"></output>
                <button type="button" class="button" aria-label="${record}" id="record-${name}" aria-describedby="shortcut-note">录制快捷键</button>
                ${iconButton("pref-clear-" + name, mouse ? "清除鼠标快捷键" : "清除快捷键", "closeCircle")}
              </div></div>`;
            })
            .join("")}
          <div class="mouse-presets" role="group" aria-label="鼠标快捷键">
            ${button("mouse-middle", "中键")}${button("mouse-side-1", "侧键 1")}${button("mouse-side-2", "侧键 2")}
          </div>
          <p id="shortcut-note" class="muted" role="status"></p>
          <label class="setting-row">窗口弹出位置<select id="pref-placement">${Object.entries({
            top: "固定位置",
            cursor: "鼠标光标位置",
            last: "上次关闭位置",
          })
            .map(([value, label]) => option(value, label, settings.placement))
            .join("")}</select></label>
          ${toggle("pref-paste", "回贴时自动粘贴", settings.autoPaste)}
          ${toggle("pref-top", "窗口始终置顶", settings.alwaysOnTop)}
          ${mac ? `<div class="button-row">${button("open-accessibility", "打开辅助功能权限设置")}<p class="muted" id="access-status"></p></div>` : ""}
        </section>
        <section class="settings-section">
          <h3>${icon("archive")} 备份</h3>
          <div class="button-row">${button("settings-export", "导出备份…")}${button("settings-import", "导入备份…")}</div>
          <p class="muted">可导入 GGGclip 和旧版 PasteDepot 的 Mac、Windows 备份。历史记录、分类和图片会与本机数据合并。</p>
        </section>
      </div>
      <div class="settings-pane card-settings" data-settings-pane="cards">
        <div class="card-controls">
          <section class="settings-section display-options">
            <h3>${icon("checklist")} 显示元素</h3>
            <div class="check-list">
              ${toggle("pref-kind", "内容类型", settings.cardKind, true)}
              ${toggle("pref-source", "来源 App（图标和名称）", settings.cardSource, true)}
              ${toggle("pref-time", "复制时间", settings.cardTime, true)}
              ${toggle("pref-pin", "置顶图标", settings.cardPin, true)}
              ${toggle("pref-current", "当前剪贴板轮廓", settings.cardCurrent, true)}
              ${toggle("pref-details", "字数、尺寸和共享状态", settings.cardDetails, true)}
              ${toggle("pref-ai-card", "AI 分类", settings.cardAi, true)}
            </div>
          </section>
          <section class="settings-section">
            <h3>${icon("desktop")} 桌面卡片</h3>
            <select id="pref-desktop-click" aria-label="桌面卡片粘贴方式">
              ${option("single", "单击粘贴", desktopClick)}${option("double", "双击粘贴", desktopClick)}
            </select>
            ${toggle("pref-desktop-restore", "粘贴后恢复剪贴板", settings.desktopRestoreClipboard)}
          </section>
        </div>
        <section class="settings-section live-cards">
          <h3>${icon("grid")} 实时预览</h3><div id="sample-cards"></div>
          <p class="muted">淡色底表示选中。<span id="current-copy-hint" class="${settings.cardCurrent ? "" : "hidden"}"><br>细虚线表示当前剪贴板内容。</span></p>
        </section>
      </div>
      <div class="settings-pane" data-settings-pane="sharing">
        <section class="settings-section">
          <h3>${icon("link")} 共享功能</h3>
          ${toggle("pref-sharing", "启用文件共享", settings.sharing)}
          ${toggle("pref-qr", "显示下载二维码", settings.shareQr)}
          <label class="setting-row">默认分享时长<select id="pref-duration">${durationOptions(settings.shareMinutes, false)}</select></label>
          <label class="setting-row hidden" id="custom-duration">自定义时长（分钟）<input id="pref-minutes" type="number" min="1" max="1440" required value="${settings.shareMinutes}"></label>
          ${toggle("pref-share-copy", "分享单个文件后自动复制链接", settings.shareCopy)}
        </section>
        <section class="settings-section">
          <h3>${icon("network")} 共享网络</h3>
          <p id="pref-network"></p>
          ${toggle("pref-external", "允许外网访问", settings.shareExternal)}
          <p class="muted" id="external-hint"></p>
          <details class="network-details">
            <summary>${icon("chevron")}高级网络设置</summary>
            <div class="port-options">
              <p>已应用的端口　<span id="applied-port">${settings.sharePort || "自动"}</span></p>
              <div class="port-field"><input id="pref-port" type="number" min="1" max="65535" value="${settings.sharePort || ""}" placeholder="自动" aria-label="本机 TCP 端口">
              ${button("check-port", "检测端口")}</div>
              ${button("save-port", "保存端口设置", undefined, "accent")}
            </div>
          </details>
          <p class="muted">端口留空时由系统分配。</p>
        </section>
      </div>
      <div class="settings-pane" data-settings-pane="model">
        <section class="settings-section">
          <h3>${icon("sparkles")} 大模型索引</h3>
          ${toggle("pref-model", "启用大模型索引", settings.model.enabled)}
          <p class="muted" id="model-enable-hint"></p>
        </section>
        <section class="settings-section">
          <h3>${icon("server")} 模型服务</h3>
          <label class="setting-row">服务商<select id="pref-provider">${option("deepseek", "DeepSeek", provider)}${option("compatible", "兼容 OpenAI API 的服务（支持本机）", provider)}</select></label>
          <label class="model-field">API 基础地址<input id="pref-model-url" type="url" required aria-describedby="model-http-warning" placeholder="API 基础地址" spellcheck="false" value="${esc(settings.model.url)}" ${provider === "deepseek" ? "disabled" : ""}></label>
          <p class="hidden" id="model-http-warning" role="status">HTTP 会明文传输 API 密钥和请求内容，请仅在可信网络中使用。</p>
          <label class="model-field">模型名称<input id="pref-model-name" required maxlength="256" spellcheck="false" placeholder="模型名称" value="${esc(settings.model.model)}"></label>
          <div class="model-field">
            <div class="credential-label"><label for="pref-model-key">API 密钥</label><span id="credential-state" role="status"></span></div>
            <input id="pref-model-key" type="password" maxlength="4096" autocomplete="off" spellcheck="false" aria-describedby="credential-error">
          </div>
          <div class="credential-recovery ${credentialError ? "" : "hidden"}" id="credential-recovery">
            <p id="credential-error" role="status"></p>
            ${button("credential-recover", "读取已有密钥")}
          </div>
          <div id="clear-key-row" class="${hasApiKey ? "" : "hidden"}">${toggle("pref-model-clear", "保存时清除该服务的密钥", false)}</div>
          ${toggle("pref-model-images", "发送图片给模型", settings.model.sendImages)}
          <p class="muted" id="model-image-hint"></p>
          <p class="muted" id="model-test-hint"></p>
          <div class="button-row model-actions"><span class="spinner hidden" id="testing-model" role="status" aria-label="正在测试连接"></span><span id="model-notice" class="spacer" role="status"></span>${button("model-test", "测试连接")}<button class="button accent" id="model-save" type="submit">保存</button></div>
        </section>
        <section class="settings-section">
          <h3>${icon("privacy")} 数据与隐私</h3>
          <p id="local-model-note">使用本机模型时，剪贴板内容和搜索词可以留在这台电脑上。</p>
          <div id="cloud-model-settings">
            ${toggle("pref-consent", "允许云端分析", settings.model.cloudConsent)}
            ${toggle("pref-model-search", "发送搜索词给云端模型（可选）", settings.model.allowSearch)}
            <p class="muted" id="model-privacy-hint"></p>
            <button type="button" class="hidden" id="model-privacy">DeepSeek 开放平台隐私政策</button>
          </div>
        </section>
        <section class="settings-section">
          <h3>${icon("progress")} 索引进度</h3>
          <div id="model-progress-row" class="index-progress hidden"><span id="model-count"></span><progress id="model-index-progress" aria-labelledby="model-count"></progress></div>
          <div class="button-row"><p class="muted spacer" id="index-status" role="status">${
            settings.model.enabled
              ? esc(smart.model || "等待索引") + (smart.retryAt ? ` · ${date(smart.retryAt)} 重试` : "")
              : "已暂停"
          }</p>
            ${button("model-retry", "重试索引")}${button("model-rebuild", "重建智能索引…")}</div>
        </section>
      </div>
      </div>
    </form>`;
}

// The login item belongs to the current OS account and is not a saved preference.
export function bindAutostart() {
  const input = byId<HTMLInputElement>("pref-autostart");
  const status = byId("autostart-status");
  const hint = tr(status.textContent!);
  input.setAttribute("aria-describedby", status.id);
  let registered: boolean | undefined;
  let writing = false;
  let revision = 0;
  async function sync(enabled?: boolean) {
    if (writing || !input.isConnected) return;
    const request = ++revision;
    writing = enabled !== undefined;
    input.disabled = writing || registered === undefined;
    let actual: boolean | undefined;
    let error = "";
    try {
      actual = enabled === undefined
        ? await invoke<boolean>("autostart_enabled")
        : await invoke<boolean>("set_autostart", { enabled });
    } catch (err) {
      error = tr(err instanceof Error ? err.message : String(err));
    }
    // A focus refresh may have started before the user changed the switch.
    if (request !== revision || !input.isConnected) return;
    if (typeof actual === "boolean") registered = actual;
    if (!error && (typeof actual !== "boolean" || (writing && actual !== enabled))) {
      error = tr(writing ? "无法更改开机启动设置，请检查系统登录项权限" : "无法读取开机启动状态");
    }
    writing = false;
    input.checked = registered ?? false;
    input.disabled = registered === undefined;
    status.textContent = error || hint;
    status.classList.toggle("error", !!error);
    input.dispatchEvent(new Event("autostart-status"));
  }
  input.onchange = () => void sync(input.checked);
  const refresh = () => void sync();
  input.addEventListener("autostart-refresh", refresh);
  window.addEventListener("focus", refresh);
  input.closest("dialog")?.addEventListener("close", () => window.removeEventListener("focus", refresh), { once: true });
  refresh();
}

export function bindSettingsHelp(form: HTMLElement) {
  const help = byId<HTMLButtonElement>("settings-help");
  const panel = byId("help-actions");
  help.setAttribute("aria-controls", panel.id);
  const setMenu = (shown: boolean) => {
    panel.hidden = !shown;
    help.setAttribute("aria-expanded", String(shown));
  };
  setMenu(false);
  help.onclick = () => {
    help.focus({ preventScroll: true });
    setMenu(panel.hidden);
  };
  panel.addEventListener("click", event => {
    if (!(event.target as Element).closest("button")) return;
    setMenu(false);
    help.focus({ preventScroll: true });
  }, true);
  for (const event of ["pointerdown", "focusin"]) {
    form.addEventListener(event, e => {
      if (!panel.hidden && !help.parentElement!.contains(e.target as Node)) setMenu(false);
    });
  }
  form.addEventListener("keydown", e => {
    if (panel.hidden || e.isComposing || e.defaultPrevented) return;
    if (e.key === "Escape") {
      e.preventDefault();
      setMenu(false);
      help.focus();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const items = Array.from(panel.querySelectorAll("button"));
      const at = items.findIndex(b => b === document.activeElement);
      const next = e.key === "ArrowDown" ? at + 1 : at <= 0 ? items.length - 1 : at - 1;
      items[next % items.length].focus();
    }
  });
  const close = () => setMenu(false);
  window.addEventListener("blur", close);
  form.closest("dialog")?.addEventListener("close", () => window.removeEventListener("blur", close), { once: true });
  form.querySelector(".settings-scroll")!.addEventListener("scroll", close, { passive: true });
  return help;
}

export function bindSettingsTabs() {
  const current = byId<HTMLInputElement>("pref-current");
  current.addEventListener("change", () => byId("current-copy-hint").classList.toggle("hidden", !current.checked));
  const tabs = [...document.querySelectorAll<HTMLButtonElement>("[data-tab]")];
  const panes = [...document.querySelectorAll<HTMLElement>("[data-settings-pane]")];
  const scroll = document.querySelector<HTMLElement>(".settings-scroll")!;
  const positions = new Map<string, number>();
  let active = "";
  for (const pane of panes) {
    const name = pane.dataset.settingsPane!;
    pane.id = "pane-" + name;
    pane.setAttribute("role", "tabpanel");
    pane.setAttribute("aria-labelledby", "tab-" + name);
  }
  function showTab(tab: HTMLButtonElement) {
    const name = tab.dataset.tab!;
    if (name === active) return;
    positions.set(active, scroll.scrollTop);
    active = name;
    localStorage.setItem("settings-tab", name);
    panes.forEach((pane) => pane.classList.toggle("hidden", pane.dataset.settingsPane !== name));
    tabs.forEach((node) => {
      node.setAttribute("aria-selected", String(node === tab));
      node.tabIndex = node === tab ? 0 : -1;
    });
    scroll.scrollTop = positions.get(name) ?? 0;
  }
  showTab(tabs.find((tab) => tab.dataset.tab === localStorage.getItem("settings-tab")) ?? tabs[0]);
  tabs.forEach((tab, index) => {
    tab.onclick = () => showTab(tab);
    tab.onkeydown = (event) => {
      const next = { ArrowLeft: index - 1, ArrowRight: index + 1, Home: 0, End: tabs.length - 1 }[event.key];
      if (next === undefined) return;
      event.preventDefault();
      const target = tabs[(next + tabs.length) % tabs.length];
      target.focus();
      showTab(target);
    };
  });
}

export { bindShortcut } from "./shortcuts";

import { chinese, preferredLanguages, systemLocale, tr } from "./i18n";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { confirm } from "@tauri-apps/plugin-dialog";
import { byId, date } from "./ui";
import type { Settings, ModelSettings, Snapshot } from "./types";
import { invoke } from "@tauri-apps/api/core";

export type LanguageInfo = { system: boolean; source: string };
export const translationInfo = (text: string) =>
  invoke<LanguageInfo>("translation_info", { text: text.slice(0, 8192) });

const targets = {
  "zh-Hans": "简体中文",
  "zh-Hant": "繁體中文",
  en: "English",
  ja: "日本語",
  ko: "한국어",
  fr: "Français",
  de: "Deutsch",
  es: "Español",
  ar: "العربية",
  cs: "Čeština",
  da: "Dansk",
  el: "Ελληνικά",
  fi: "Suomi",
  he: "עברית",
  hi: "हिन्दी",
  hu: "Magyar",
  id: "Bahasa Indonesia",
  it: "Italiano",
  ms: "Bahasa Melayu",
  nb: "Norsk bokmål",
  nl: "Nederlands",
  pl: "Polski",
  "pt-BR": "Português (Brasil)",
  "pt-PT": "Português (Portugal)",
  ro: "Română",
  ru: "Русский",
  sk: "Slovenčina",
  sv: "Svenska",
  th: "ไทย",
  tr: "Türkçe",
  uk: "Українська",
  vi: "Tiếng Việt",
};

const display =
  typeof Intl.DisplayNames === "function"
    ? new Intl.DisplayNames(preferredLanguages.length ? preferredLanguages : [systemLocale], { type: "language" })
    : null;
export const languages = Object.entries(targets)
  .map(([code, value]) => ({ code, value, label: display?.of(code) || value }))
  .sort((a, b) => a.label.localeCompare(b.label));

function sourceFallback(text: string) {
  if (/[\p{Script=Hiragana}\p{Script=Katakana}]/u.test(text)) return "ja";
  if (/\p{Script=Hangul}/u.test(text)) return "ko";
  if (/\p{Script=Han}/u.test(text)) return "zh";
  if (/\p{Script=Arabic}/u.test(text)) return "ar";
  if (/\p{Script=Cyrillic}/u.test(text)) return "ru";
  if (/\p{Script=Greek}/u.test(text)) return "el";
  return /^[\x00-\x7f]*$/.test(text) ? "en" : "";
}

export function defaultTranslation(text: string, source: string) {
  const previous = localStorage.getItem("translation-language");
  if (previous && languages.some((entry) => entry.value === previous)) return previous;
  const original = (source || sourceFallback(text.slice(0, 4096))).split("-")[0];
  for (const preference of [...preferredLanguages, "en", "zh-Hans"]) {
    const locale = new Intl.Locale(preference);
    if (locale.language === original) continue;
    const wanted = locale.maximize();
    const options = languages.filter(({ code }) => code.split("-")[0] === locale.language);
    const target =
      options.find(({ code }) => {
        const language = new Intl.Locale(code).maximize();
        return language.script === wanted.script && language.region === wanted.region;
      }) ??
      options.find(({ code }) => new Intl.Locale(code).maximize().script === wanted.script) ??
      options[0];
    if (target) return target.value;
  }
  return "English";
}

export function localService(address: string) {
  try {
    const host = new URL(address).hostname;
    return host === "localhost" || host === "localhost." || host === "[::1]" || /^127(?:\.\d{1,3}){3}$/.test(host);
  } catch {
    return false;
  }
}

let removeProgress: UnlistenFn | undefined;

export function bindIntelligence(
  getSnapshot: () => Snapshot,
  savePreferences: (settings: Partial<Settings>, apiKey?: string) => Promise<void>,
  toast: (message: string, error?: boolean) => void,
  enqueue: (save: () => Promise<void>) => void
) {
  const input = (id: string) => byId<HTMLInputElement>("pref-" + id);
  const form = byId<HTMLFormElement>("settings-form");
  const pane = byId("pane-model");
  const provider = byId<HTMLSelectElement>("pref-provider");
  const url = input("model-url");
  const name = input("model-name");
  const key = input("model-key");
  const clear = input("model-clear");
  const enabled = input("model");
  const consent = input("consent");
  const search = input("model-search");
  const images = input("model-images");
  const ocr = input("ocr");
  const save = byId<HTMLButtonElement>("model-save");
  const test = byId<HTMLButtonElement>("model-test");
  const recover = byId<HTMLButtonElement>("credential-recover");
  const keyState = byId("credential-state");
  const retry = byId<HTMLButtonElement>("model-retry");
  const rebuild = byId<HTMLButtonElement>("model-rebuild");
  const privacy = byId("model-privacy");
  const snapshotModel = () => getSnapshot().settings.model;
  const secret = () => (clear.checked ? "" : key.value.trim() || undefined);
  let status = getSnapshot().smart;
  let testing = false;
  let busy = false;
  let recovering = false;
  let refreshId = 0;
  let revision = 0;

  function progress() {
    const model = snapshotModel();
    const update = (id: string, value: number, total: number, shown: boolean) => {
      byId(id + "-progress-row").classList.toggle("hidden", !shown || !total);
      byId(id + "-count").textContent = "已索引 " + value + " / " + total + (id === "ocr" ? " 张" : " 条");
      const bar = byId<HTMLProgressElement>(id + "-index-progress");
      bar.max = Math.max(1, total);
      bar.value = value;
    };
    update("ocr", status.ocrDone, status.ocrTotal, ocr.checked);
    update("model", status.modelDone, status.modelTotal, model.enabled);
    byId("ocr-index-status").textContent = !ocr.checked ? "已暂停" : status.ocr || "等待识别";
    const delay = status.retryAt ? " · " + date(status.retryAt) + " 重试" : "";
    byId("index-status").textContent = !model.enabled ? "已暂停" : (status.model || "等待索引") + delay;
    retry.disabled = busy || !model.enabled;
    rebuild.disabled =
      busy || !model.enabled || (!localService(model.url) && !model.cloudConsent) || !status.modelTotal;
  }

  function notice(message: string, error = false) {
    const node = byId("model-notice");
    node.classList.toggle("error", error);
    node.textContent = message;
  }

  function changed() {
    const saved = snapshotModel();
    return (
      name.value.trim() !== saved.model ||
      url.value.trim() !== saved.url ||
      images.checked !== saved.sendImages ||
      secret() !== undefined
    );
  }

  function credentialState(sameService: boolean, hasKey: boolean, unavailable: boolean) {
    if (clear.checked) return "保存后清除";
    if (key.value.trim()) return "未保存";
    if (!sameService) return "";
    if (recovering) return "正在读取…";
    if (unavailable) return "未读取到";
    return hasKey ? "已保存" : "未设置";
  }

  function update() {
    if (!form.isConnected) return;
    const saved = snapshotModel();
    const sameService = saved.url === url.value.trim();
    const hasKey = sameService && getSnapshot().hasApiKey;
    const error = sameService ? getSnapshot().credentialError : null;
    const local = localService(saved.url);
    const configured = !!saved.model && !!saved.url;
    const dirty = changed();
    const canEnable = configured && (local || saved.cloudConsent);
    enabled.checked = saved.enabled;
    consent.checked = saved.cloudConsent;
    search.checked = saved.allowSearch && saved.cloudConsent;
    enabled.disabled = !saved.enabled && (!canEnable || dirty);
    consent.disabled = !saved.cloudConsent && (dirty || !configured);
    search.disabled = !saved.cloudConsent || (dirty && !search.checked);
    byId("model-enable-hint").textContent = dirty
      ? saved.enabled
        ? "尚未保存，当前仍在使用已保存的配置。"
        : "请先保存模型设置。"
      : !configured
        ? "先填写并保存模型设置。"
        : !canEnable
          ? "请在「数据与隐私」中允许云端分析。"
          : "";
    const address = url.value.trim();
    const remote = !localService(address);
    const showCloud = !local || remote;
    byId("model-http-warning").classList.toggle("hidden", !remote || !/^http:/i.test(address));
    byId("local-model-note").classList.toggle("hidden", showCloud);
    byId("cloud-model-settings").classList.toggle("hidden", !showCloud);
    byId("model-privacy-hint").textContent = dirty
      ? "当前授权仅适用于已保存的模型，保存新配置后需重新授权。"
      : "关闭云端分析将立即暂停索引，并撤回发送搜索词的许可。";
    privacy.classList.toggle(
      "hidden",
      ![saved.url, address].some((address) => /^https?:\/\/api\.deepseek\.com\.?(?::\d+)?(?:\/|$)/i.test(address))
    );
    byId("clear-key-row").classList.toggle("hidden", !hasKey);
    byId("credential-recovery").classList.toggle("hidden", !error);
    byId("credential-error").textContent = error ? tr("解锁系统凭据库并允许访问后可重试，无需重新输入密钥。") : "";
    recover.disabled = !error || recovering || busy || testing;
    keyState.classList.toggle("unavailable", !!error && !recovering);
    keyState.textContent = tr(credentialState(sameService, hasKey, !!error));
    key.disabled = clear.checked;
    key.placeholder = tr(
      clear.checked
        ? "保存后删除已存密钥"
        : error
          ? "留空保留已存密钥"
          : hasKey
            ? "已保存，留空沿用此服务的密钥"
            : sameService
              ? "可选，保存到系统凭据库"
              : "留空使用此地址已保存的密钥"
    );
    byId("model-image-hint").textContent = images.checked
      ? "启用后还会发送图片缩略图。"
      : "关闭发图后，模型仍可收到本机识别的文字和标签。";
    byId("model-test-hint").textContent =
      "测试只发送生成的会议样本" + (images.checked ? "和示例图片" : "") + "，不会发送剪贴板内容。";
    save.disabled = busy || testing || recovering || !dirty;
    test.disabled = testing || busy || recovering;
    byId("testing-model").classList.toggle("hidden", !testing);
    progress();
  }

  function edit() {
    revision++;
    notice("");
    update();
  }
  url.oninput = () => {
    key.value = "";
    clear.checked = false;
    edit();
  };
  provider.onchange = () => {
    const preset = provider.value === "deepseek";
    const saved = snapshotModel();
    const restore = (saved.url.replace(/\/+$/, "") === "https://api.deepseek.com") === preset;
    url.disabled = preset;
    url.value = restore ? saved.url : preset ? "https://api.deepseek.com" : "http://127.0.0.1:11434/v1";
    name.value = restore ? saved.model : preset ? "deepseek-flash" : "";
    images.checked = restore && saved.sendImages;
    url.dispatchEvent(new Event("input"));
  };
  for (const field of [name, key, images]) field.addEventListener("input", edit);
  clear.onchange = () => {
    if (clear.checked) key.value = "";
    edit();
  };
  ocr.addEventListener("change", progress);
  privacy.onclick = () => {
    void invoke("open_model_privacy").catch((e) => toast(String(e), true));
  };

  function write(action: () => Promise<void>) {
    if (busy) return;
    busy = true;
    pane.inert = true;
    enqueue(async () => {
      try {
        await action();
      } finally {
        busy = false;
        pane.inert = false;
        update();
      }
    });
  }

  enabled.onchange = () => {
    const value = enabled.checked;
    write(async () => savePreferences({ model: { ...snapshotModel(), enabled: value } }));
  };
  consent.onchange = () => {
    const value = consent.checked;
    const model = snapshotModel();
    write(async () => {
      if (value) {
        const detail = model.sendImages ? "，包括图片缩略图" : "，包括本机识别出的图片文字和标签";
        const message = chinese
          ? "开启索引后，待分析的片段" +
            detail +
            "将发送到 " +
            model.url +
            " 的 " +
            model.model +
            " 模型。自动推荐分类图标会发送分类名。重建会重新发送已有片段，大模型翻译会发送原文。服务商可能按其政策保留数据或用于训练。"
          : `Indexing sends pending items, including ${model.sendImages ? "image thumbnails" : "recognized text and image labels"}, to ${model.model} at ${model.url}. Icon suggestions send category names. Rebuilding resends existing items, and model translation sends the source text. The provider may retain or use this data for training under its policy.`;
        if (
          !(await confirm(message, {
            title: tr("允许云端分析？"),
            kind: "warning",
            okLabel: tr("允许云端分析"),
            cancelLabel: tr("取消"),
          }))
        )
          return;
        if (!form.isConnected || changed() || model.url !== snapshotModel().url) return;
      }
      await savePreferences({
        model: { ...model, cloudConsent: value, allowSearch: false, enabled: value && model.enabled },
      });
    });
  };
  search.onchange = () => {
    const value = search.checked;
    write(async () => savePreferences({ model: { ...snapshotModel(), allowSearch: value } }));
  };

  function draft(): ModelSettings {
    const saved = snapshotModel();
    const address = url.value.trim();
    const keep = !changed();
    return {
      url: address,
      model: name.value.trim(),
      sendImages: images.checked,
      enabled: saved.enabled && (keep || localService(address)),
      cloudConsent: keep && saved.cloudConsent,
      allowSearch: keep && saved.allowSearch,
    };
  }

  form.onsubmit = (event) => {
    event.preventDefault();
    if (pane.classList.contains("hidden") || save.disabled || !url.reportValidity()) return;
    const model = draft();
    const apiKey = secret();
    // An inactive remote service can store its credential before a model is chosen.
    if ((model.enabled || localService(model.url) || apiKey === undefined) && !name.reportValidity()) return;
    write(async () => {
      await savePreferences({ model }, apiKey);
      key.value = "";
      clear.checked = false;
      notice(apiKey === "" ? "已清除密钥" : apiKey ? "设置和密钥已保存" : "模型设置已保存");
    });
  };

  async function refresh() {
    const request = ++refreshId;
    const result = await invoke<Snapshot>("snapshot");
    if (!form.isConnected || request !== refreshId) return;
    const current = getSnapshot();
    if (result.settings.model.url !== current.settings.model.url) return;
    current.credentialError = result.credentialError;
    current.hasApiKey = result.hasApiKey;
    status = result.smart;
    update();
  }

  // Read only the saved service. Never send the form draft, request a model
  // connection, or present a vault error (which may contain private details).
  async function recoverCredential(interactive: boolean) {
    if (!form.isConnected || busy || testing || recovering || !getSnapshot().credentialError) return;
    if (interactive && url.value.trim() !== snapshotModel().url) return;
    recovering = true;
    update();
    try {
      await invoke<boolean>("recover_credential", { interactive }).catch(() => false);
      if (form.isConnected) await refresh().catch(() => undefined);
    } finally {
      recovering = false;
      update();
    }
  }

  recover.onclick = () => void recoverCredential(true);
  const recoverSilently = () => void recoverCredential(false);
  window.addEventListener("focus", recoverSilently);
  form.closest("dialog")?.addEventListener("close", () => window.removeEventListener("focus", recoverSilently), {
    once: true,
  });

  test.onclick = async () => {
    if (test.disabled || !url.reportValidity() || !name.reportValidity()) return;
    const current = revision;
    testing = true;
    notice("正在测试连接…");
    update();
    try {
      await invoke("model_test", { model: draft(), apiKey: secret() });
      if (form.isConnected && revision === current) notice("连接测试成功");
      await refresh();
    } catch (error) {
      if (form.isConnected && revision === current) notice(String(error), true);
    } finally {
      testing = false;
      update();
    }
  };
  retry.onclick = () =>
    write(async () => {
      try {
        await invoke("model_retry", { rebuild: false });
        toast("已请求重试");
      } finally {
        await refresh();
      }
    });
  rebuild.onclick = () =>
    write(async () => {
      if (
        !(await confirm(tr("清除现有智能索引并重新分析所有片段？已有片段会重新发送到当前模型。"), {
          title: tr("重建智能索引？"),
          kind: "warning",
          okLabel: tr("重建"),
          cancelLabel: tr("取消"),
        }))
      )
        return;
      try {
        await invoke("model_retry", { rebuild: true });
        toast("已开始重建");
      } finally {
        await refresh();
      }
    });

  removeProgress?.();
  void listen<Snapshot["smart"]>("smart-status", ({ payload }) => {
    if (!form.isConnected) return;
    status = payload;
    progress();
  })
    .then((stop) => {
      if (!form.isConnected) stop();
      else {
        removeProgress = stop;
        void refresh().catch(() => undefined);
      }
    })
    .catch((error) => toast(String(error), true));
  update();
  recoverSilently();
}

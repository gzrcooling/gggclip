import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import QRCode from "qrcode";
import qrIcon from "lucide/icons/qr-code.svg?raw";
import downloadIcon from "lucide/icons/download.svg?raw";
import { enhanceChoices, placePopover } from "./choice";
import { tr, uiLocale } from "./i18n";
import { durationOptions } from "./settings";
import type { Clip, Settings, Share } from "./types";
import { button, esc, icon } from "./ui";
import "./sharing.css";

export const englishShare = uiLocale === "en-US";
type Toast = (message: string, error?: boolean) => void;
type MenuItem = [string, string, () => unknown];
type Choice = [string, string, (() => unknown) | MenuItem[]];

export const states: Record<string, string> = {
  starting: "正在生成链接…",
  active: "共享中",
  paused: "共享已暂停",
  expired: "已到期",
  ended: "分享已结束",
  failed: "生成链接失败",
};

function sending(record: Share) {
  return record.downloads.filter((item) => item.status === "sending").length;
}

function ongoing(record: Share) {
  return ["starting", "active"].includes(record.status) || sending(record) > 0;
}

function summary(record: Share) {
  const active = sending(record);
  if (active) return englishShare ? `${active} in progress` : `${active} 次下载中`;
  const sent = record.downloads.filter((d) => d.status === "finished").length;
  const failed = record.downloads.filter((d) => d.status === "interrupted").length;
  if (!sent && failed) return englishShare ? `${failed} interrupted` : `${failed} 次中断`;
  if (!sent && record.downloads.some((d) => d.status === "partial")) return tr("已发送分段");
  return englishShare ? `${sent} sent` : `已发送 ${sent} 次`;
}

function counts(record: Share) {
  return record.hasShared || record.url || record.downloads.length ? ` · ${summary(record)}` : "";
}

export function timestamp(ms: number, seconds = false) {
  const d = new Date(ms);
  return d.toLocaleString(uiLocale, {
    dateStyle: d.toDateString() === new Date().toDateString() ? undefined : "short",
    timeStyle: seconds ? "medium" : "short",
  });
}

export function copied(record: Share, settings: Settings) {
  if (englishShare)
    return settings.shareExternal
      ? `Link copied. For external access, use the forwarded address and port. Expires at ${timestamp(record.expires)}.`
      : `Link copied. Available on this LAN until ${timestamp(record.expires)}.`;
  const scope = settings.shareExternal
    ? "分享链接已复制。外网访问请使用转发地址和端口。"
    : "分享链接已复制，同一局域网可下载，";
  return `${scope}${timestamp(record.expires)} 失效。`;
}

export async function reportResumed(record: Share, settings: Settings, toast: Toast) {
  const items = await invoke<Share[]>("share_list");
  const next = items.find((item) => item.path === record.path);
  if (next?.error) toast(next.error, true);
  else if (next && next.id !== record.id && next.status === "active" && settings.shareCopy)
    toast(copied(next, settings));
}

export function reportCreated(records: Share[], settings: Settings, toast: Toast) {
  const failed = records.find((r) => r.status === "failed");
  if (failed) return toast(records.length > 1 ? "部分文件共享失败，请查看记录。" : failed.error || states.failed, true);
  if (records.length === 1 && records[0].status === "active") {
    toast(settings.shareCopy ? copied(records[0], settings) : "已生成分享链接");
  }
}

// The native service emits a change on state transitions, including the end of
// an in-flight transfer. Coalesce bursts from batch drops into one read.
export async function watchShares(signal: AbortSignal, render: (records: Share[]) => void, toast: Toast) {
  let running = false;
  let dirty = false;
  let retry = 0;
  async function refresh() {
    dirty = true;
    if (running || document.hidden || signal.aborted) return;
    running = true;
    clearTimeout(retry);
    try {
      do {
        dirty = false;
        const records = await invoke<Share[]>("share_list");
        if (!signal.aborted && !dirty) render(records);
      } while (dirty && !signal.aborted);
    } catch (error) {
      if (!signal.aborted) {
        toast(String(error), true);
        retry = window.setTimeout(refresh, 3000);
      }
    } finally {
      running = false;
    }
  }
  const stop = await listen("shares-changed", () => void refresh());
  if (signal.aborted) {
    stop();
    return;
  }
  signal.addEventListener(
    "abort",
    () => {
      clearTimeout(retry);
      stop();
    },
    { once: true }
  );
  document.addEventListener("visibilitychange", refresh, { signal });
  window.addEventListener(
    "focus",
    () => {
      if (dirty) void refresh();
    },
    { signal }
  );
  await refresh();
}

let byPath = new Map<string, Share>();
export async function startShareMonitor(onChange: () => void) {
  await watchShares(
    new AbortController().signal,
    (records) => {
      byPath = new Map(records.map((record) => [record.path, record]));
      onChange();
    },
    (message) => console.warn(message)
  );
}

export function activeShare(path: string) {
  const record = byPath.get(path);
  return record?.status === "active" && record.expires > Date.now() ? record : undefined;
}

export function shareCaption(path: string) {
  const record = byPath.get(path);
  const count = record && counts(record);
  return record && count ? `${tr(states[record.status] ?? record.status)}${count}` : tr("未共享");
}

export function shareMenu(clip: Clip, settings: Settings, toast: Toast): Choice[] {
  if (!settings.sharing || clip.kind !== "file") return [];
  const path = clip.filePath ?? clip.preview;
  const record = byPath.get(path);
  const items: Choice[] = [];
  const act = async (action: string) => {
    if (!record) return;
    await invoke("share_action", { id: record.id, action });
    if (action === "copy") toast(copied(record, settings));
    if (action === "resume") await reportResumed(record, settings, toast);
  };
  if (activeShare(path)) items.push(["复制分享链接", "link", () => act("copy")]);
  else if (record?.status !== "starting") {
    if (record?.status === "paused") items.push(["继续共享", "play", () => act("resume")]);
    const options = document.createElement("select");
    options.innerHTML = durationOptions(settings.shareMinutes);
    const durations: MenuItem[] = Array.from(options.options, (option) => [
      tr(option.label) + (option.selected ? (englishShare ? " (Default)" : "（默认）") : ""),
      option.selected ? "check" : "clock",
      async () => {
        if (option.value === "custom")
          return invoke("open_auxiliary", { pane: "preview", item: clip.id, share: "custom" });
        const records = await invoke<Share[]>("share_create", {
          id: clip.id,
          paths: [],
          minutes: Number(option.value),
        });
        reportCreated(records, settings, toast);
      },
    ]);
    items.push(["生成局域网分享链接", "share", durations]);
  }
  if (record && ongoing(record)) items.push(["停止分享", "pause", () => act("pause")]);
  return items;
}

export function bindQR(trigger: HTMLButtonElement, signal: AbortSignal) {
  const panel = document.createElement("div");
  panel.id = "preview-share-code";
  panel.className = "panel-popover preview-share-code";
  panel.setAttribute("role", "group");
  panel.setAttribute("aria-label", tr("用手机扫码下载"));
  panel.onmousedown = (event) => event.preventDefault();
  trigger.setAttribute("aria-expanded", "false");

  function place() {
    if (!panel.isConnected) return;
    placePopover(panel, trigger);
    // On a short window the whole code must still be visible to the camera.
    if (panel.offsetHeight < 225 && panel.querySelector("canvas")) {
      delete panel.dataset.side;
      panel.style.setProperty("--panel-space", `${innerHeight - 18}px`);
      panel.style.top = `${Math.max(8, Math.round((innerHeight - panel.offsetHeight) / 2))}px`;
    }
  }

  function close() {
    panel.remove();
    trigger.setAttribute("aria-expanded", "false");
    trigger.removeAttribute("aria-controls");
  }
  function outside(event: Event) {
    const target = event.target as Node;
    if (panel.isConnected && !panel.contains(target) && !trigger.contains(target)) close();
  }
  document.addEventListener("pointerdown", outside, { capture: true, signal });
  document.addEventListener("scroll", outside, { capture: true, signal });
  document.addEventListener("focusin", outside, { signal });
  window.addEventListener("blur", close, { signal });
  window.addEventListener("resize", close, { signal });
  window.addEventListener(
    "keydown",
    (event) => {
      if (event.key !== "Escape" || !panel.isConnected) return;
      event.preventDefault();
      event.stopPropagation();
      close();
      trigger.focus({ preventScroll: true });
    },
    { capture: true, signal }
  );
  signal.addEventListener("abort", close, { once: true });

  async function toggle(url: string) {
    if (panel.isConnected) return close();
    panel.innerHTML = `<div class="panel-popover-body"><strong>${qrIcon}用手机扫码下载</strong>
      <canvas aria-label="文件下载二维码"></canvas><p>${tr("手机与电脑需连接同一局域网。")}</p></div>`;
    trigger.focus({ preventScroll: true });
    trigger.setAttribute("aria-expanded", "true");
    trigger.setAttribute("aria-controls", panel.id);
    (trigger.closest("dialog") ?? document.body).append(panel);
    place();
    const canvas = panel.querySelector("canvas")!;
    try {
      await QRCode.toCanvas(canvas, url, {
        margin: 4,
        scale: Math.max(6, Math.ceil(6 * devicePixelRatio)),
        errorCorrectionLevel: "M",
      });
    } catch {
      if (!canvas.isConnected) return;
      canvas.remove();
      panel.querySelector("p")!.textContent = tr("无法生成二维码，可复制分享链接。");
      place();
    }
  }
  return { toggle, close, place };
}

function card(record: Share, settings: Settings) {
  const active = record.status === "active";
  const busy = ongoing(record);
  const paused = record.status === "paused";
  const restart = paused ? "继续共享" : record.status === "failed" ? "重试" : "重新共享";
  const remove = busy ? "停止共享并移除记录" : "移除共享记录";
  const control = (action: string, label: string, glyph = "", style = "") =>
    `<button type="button" class="button ${style}" data-share-action="${action}" title="${label}" aria-label="${label}">${glyph || label}</button>`;
  const name = Array.from(record.name);
  const end = name.splice(-Math.min(12, Math.ceil(name.length / 3))).join("");
  return `<div class="sharing-details">
    <span class="sharing-tile ${busy ? "ongoing" : ""}">${icon(busy ? "link" : "file")}</span>
    <div><strong title="${esc(record.path)}" aria-label="${esc(record.name)}"><span>${esc(name.join(""))}</span><span>${esc(end)}</span></strong>
      <p class="sharing-description"></p>${record.error ? `<p class="sharing-failure">${esc(record.error)}</p>` : ""}</div>
    </div>
    <div class="sharing-actions">
      ${control("reveal", "显示原文件", icon("folder"))}
      ${active ? control("copy", "复制链接", "", "accent") : ""}
      ${active && settings.shareQr ? control("qr", "显示下载二维码", qrIcon) : ""}
      ${busy ? control("pause", "停止", "", "danger") : control(paused ? "resume" : "retry", restart, "", "accent")}
      ${control("remove", remove, icon("trash"), "danger")}
    </div>`;
}

export async function mountSharing(dialog: HTMLDialogElement, settings: Settings, toast: Toast, expand?: string) {
  const life = new AbortController();
  const { signal } = life;
  dialog.addEventListener("close", () => life.abort(), { once: true });
  dialog.className = "wide sharing-dialog";
  dialog.setAttribute("aria-label", "文件共享管理");
  dialog.innerHTML = `
    <div class="dialog-body">
      <div class="sharing-header" id="drop-header">
        <div class="sharing-options">
          <button type="button" id="share-add" title="选择局域网共享文件"><span class="sharing-tile ongoing">${downloadIcon}</span>拖入文件以生成局域网分享链接</button>
          <div class="sharing-duration">
            <label>分享时长<select id="manage-duration">${durationOptions(settings.shareMinutes)}</select></label>
            <label class="hidden"><input id="manage-custom" type="number" min="1" max="1440" required
              placeholder="1–1440" aria-label="自定义分享分钟数">分钟</label>
          </div>
        </div>
        <p id="share-network"></p>
      </div>
      <div class="sharing-list" id="share-list" role="list"></div>
      <div class="sharing-empty hidden"><span class="empty-icon">${icon("link")}</span><strong>当前没有文件共享</strong></div>
    </div>
    <footer class="dialog-foot">
      <span role="status" id="share-message"></span>
      ${button("share-clear", "清理已结束", undefined, "danger")}
      ${button("share-stop-all", "停止全部", undefined, "danger")}
    </footer>
    <div id="dialog-toast" class="toast dialog-toast hidden" role="status"></div>`;
  enhanceChoices(dialog);
  if (!dialog.open) dialog.show();
  const get = <T extends HTMLElement = HTMLElement>(selector: string) => dialog.querySelector<T>(selector)!;
  const select = get<HTMLSelectElement>("#manage-duration");
  const custom = get<HTMLInputElement>("#manage-custom");
  const header = get("#drop-header");
  const message = get("#share-message");
  const list = get("#share-list");
  const clear = get<HTMLButtonElement>("#share-clear");
  const stop = get<HTMLButtonElement>("#share-stop-all");
  let records: Share[] = [];
  let shown = "";
  let qr: { trigger: HTMLElement; controller: AbortController; code: ReturnType<typeof bindQR> } | undefined;
  const closeQR = () => {
    qr?.controller.abort();
    qr = undefined;
  };
  signal.addEventListener("abort", closeQR, { once: true });
  function focusRow() {
    if (!expand) return;
    const row = Array.from(list.children).find((node) => (node as HTMLElement).dataset.share === expand);
    if (row) {
      row.scrollIntoView({ block: "nearest" });
      expand = undefined;
    }
  }

  function render(next: Share[]) {
    records = next;
    const removable = (r: Share) => !ongoing(r) && r.status !== "paused";
    stop.disabled = !records.some((r) => !removable(r));
    clear.disabled = !records.some(removable);
    if (!records.some((r) => r.id === shown && r.status === "active")) message.textContent = "";
    list.classList.toggle("hidden", !records.length);
    get(".sharing-empty").classList.toggle("hidden", !!records.length);
    const rows = new Map(Array.from(list.children, (row) => [(row as HTMLElement).dataset.share, row as HTMLElement]));
    for (const [index, record] of records.entries()) {
      const row = rows.get(record.id) ?? document.createElement("article");
      rows.delete(record.id);
      const signature = `${record.status}|${ongoing(record)}|${settings.shareQr}`;
      if (row.dataset.signature !== signature) {
        const selected = row.contains(document.activeElement)
          ? (document.activeElement as HTMLElement).dataset.shareAction
          : "";
        row.dataset.signature = signature;
        row.dataset.share = record.id;
        row.setAttribute("role", "listitem");
        row.innerHTML = card(record, settings);
        if (selected) {
          const replacement = selected === "pause" ? "resume" : selected === "resume" ? "pause" : selected;
          row.querySelector<HTMLButtonElement>(`[data-share-action="${replacement}"]`)?.focus({ preventScroll: true });
        }
      }
      const description = row.querySelector(".sharing-description")!;
      const title =
        record.status === "active"
          ? englishShare
            ? `Available until ${timestamp(record.expires)}`
            : `可下载，${timestamp(record.expires)} 到期`
          : tr(states[record.status] ?? record.status);
      const text = title + counts(record);
      if (description.textContent !== text) description.textContent = text;
      if (list.children[index] !== row) list.insertBefore(row, list.children[index] ?? null);
    }
    rows.forEach((row) => row.remove());
    if (qr && !qr.trigger.isConnected) closeQR();
    qr?.code.place();
    focusRow();
  }

  function showCopy(record: Share) {
    shown = record.id;
    message.textContent = copied(record, settings);
  }
  function report(error: unknown) {
    if (!signal.aborted) toast(String(error), true);
  }

  async function act(action: string, control: HTMLButtonElement) {
    const id = control.closest<HTMLElement>("[data-share]")?.dataset.share ?? "";
    const record = records.find((item) => item.id === id);
    if (action === "qr" && record) {
      if (record.expires <= Date.now()) return;
      if (qr?.trigger !== control) {
        closeQR();
        const controller = new AbortController();
        qr = { trigger: control, controller, code: bindQR(control, controller.signal) };
      }
      await qr.code.toggle(record.url);
      return;
    }
    control.disabled = true;
    try {
      await invoke("share_action", { id, action });
      if (signal.aborted) return;
      if (action === "copy" && record) showCopy(record);
      if (record && ["retry", "resume"].includes(action)) {
        const retried = (await invoke<Share[]>("share_list")).find((item) => item.path === record.path);
        if (retried && retried.status === "active" && settings.shareCopy && (action === "retry" || retried.id !== id))
          showCopy(retried);
        if (retried?.error) toast(retried.error, true);
      }
    } finally {
      if (control !== clear && control !== stop) control.disabled = false;
      else render(records);
    }
  }
  list.onclick = (event) => {
    const control = (event.target as HTMLElement).closest<HTMLButtonElement>("[data-share-action]");
    if (control) void act(control.dataset.shareAction!, control).catch(report);
  };
  clear.onclick = () => void act("clear", clear).catch(report);
  stop.onclick = () => void act("stop_all", stop).catch(report);

  function reset() {
    select.value = String(settings.shareMinutes);
    custom.value = "";
    select.dispatchEvent(new Event("change"));
  }
  select.onchange = () => {
    custom.parentElement!.classList.toggle("hidden", select.value !== "custom");
    if (select.value === "custom") custom.focus();
  };
  function minutes() {
    return select.value === "custom"
      ? custom.validity.valid && /^\d+$/.test(custom.value)
        ? custom.valueAsNumber
        : 0
      : Number(select.value);
  }
  async function add(paths: string[]) {
    if (!paths.length || !settings.sharing || signal.aborted) return;
    const duration = minutes();
    if (!duration) {
      custom.focus();
      toast("请输入 1 至 1440 之间的整数分钟数。", true);
      return;
    }
    reset();
    const result = await invoke<Share[]>("share_create", { paths: [...new Set(paths)], minutes: duration });
    if (signal.aborted || !result.length) return;
    expand = result[0].id;
    focusRow();
    if (result.length === 1 && settings.shareCopy && result[0].status === "active") showCopy(result[0]);
    else reportCreated(result, settings, toast);
  }
  get("#share-add").onclick = () => {
    void open({ multiple: true, directory: false, title: "选择局域网共享文件" })
      .then((selected) => (selected ? add(selected) : undefined))
      .catch(report);
  };
  async function network() {
    const text = await invoke<string>("share_network").then(
      (name) => `${tr("当前局域网")} ${name}`,
      () => (englishShare ? "No IPv4 address available for sharing" : "当前没有可用于共享的 IPv4 地址")
    );
    if (!signal.aborted) get("#share-network").textContent = text;
  }
  let dragging = false;
  const subscriptions = await Promise.all([
    listen<string>("share-item", ({ payload }) => {
      expand = payload;
      focusRow();
    }),
    listen<Settings>("settings-changed", ({ payload }) => {
      const wasDefault = Number(select.value) === settings.shareMinutes;
      settings = payload;
      if (!settings.sharing) {
        dialog.close();
        return;
      }
      if (wasDefault) reset();
      render(records);
      void network();
    }),
    getCurrentWindow().onDragDropEvent(({ payload }) => {
      if (payload.type === "enter") dragging = !!payload.paths.length;
      if (payload.type === "leave" || payload.type === "drop") dragging = false;
      header.classList.toggle("targeted", dragging && settings.sharing && !!minutes());
      if (payload.type === "drop") void add(payload.paths).catch(report);
    }),
  ]);
  const unsubscribe = () => subscriptions.forEach((stop) => stop());
  if (signal.aborted) {
    unsubscribe();
    return;
  }
  signal.addEventListener("abort", unsubscribe, { once: true });
  // Refresh the interface label even on systems without network-change events.
  const timer = window.setInterval(() => {
    if (!document.hidden) void network();
  }, 5000);
  signal.addEventListener("abort", () => clearInterval(timer), { once: true });
  window.addEventListener("focus", network, { signal });
  await Promise.all([network(), watchShares(signal, render, toast)]);
}

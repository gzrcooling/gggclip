import { invoke } from "@tauri-apps/api/core";
import { tr } from "./i18n";
import { bindQR, copied, englishShare, reportCreated, reportResumed, states, timestamp, watchShares } from "./sharing";
import qrIcon from "lucide/icons/qr-code.svg?raw";
import { enhanceChoices } from "./choice";
import { durationOptions } from "./settings";
import type { Detail, Settings, Share } from "./types";
import { button, esc, icon } from "./ui";
import "./preview-share.css";

const transfers: Record<string, [string, string]> = {
  sending: ["发送中", "arrowDown"],
  finished: ["发送完成", "check"],
  partial: ["已发送分段", "arrowDown"],
  interrupted: ["传输中断", "closeCircle"],
};

function downloadRows(downloads: Share["downloads"]) {
  if (!downloads.length) return `<li>${tr("还没有人发起下载。")}</li>`;
  return [...downloads]
    .sort((a, b) => b.started - a.started)
    .map((item) => {
      const [label, glyph] = transfers[item.status] ?? [item.status, "help"];
      return `<li><span>${esc(item.peer)} · ${timestamp(item.started, true)}</span>
      <span class="${esc(item.status)}">${icon(glyph)}${esc(tr(label))}</span></li>`;
    })
    .join("");
}

export function mountFileShare(
  root: HTMLElement,
  detail: Detail,
  settings: Settings,
  toast: (message: string, error?: boolean) => void,
  signal: AbortSignal
): void {
  if (signal.aborted || !settings.sharing) return;
  root.innerHTML = `
    <header><strong>${icon("link")}局域网文件共享</strong><span role="status">正在读取…</span></header>
    <div class="preview-share-actions hidden">
      <span class="muted"></span>${button("file-share-copy", "复制分享链接")}
      <button type="button" id="file-share-qr" class="icon-button" aria-label="显示下载二维码" title="显示下载二维码">${qrIcon}</button>
      ${button("file-share-stop", "停止分享", undefined, "danger")}
    </div>
    ${button("file-share-resume", "继续共享", undefined, "hidden")}
    <div class="preview-share-create hidden">
      <label>分享时长<select id="file-share-duration">${durationOptions(settings.shareMinutes)}</select></label>
      <label class="hidden"><input id="file-share-minutes" type="number" min="1" max="1440" required
        placeholder="1–1440" aria-label="自定义分享分钟数">分钟</label>
      ${button("file-share-start", "生成分享链接")}
    </div>
    <div class="preview-share-draining hidden"><span>已开始的下载仍在传输。</span>
      ${button("file-share-cancel", "停止传输", undefined, "danger")}</div>
    <p class="preview-share-note hidden"></p>
    <div class="preview-transfers hidden"><header>下载记录<span></span></header><ul></ul></div>`;
  enhanceChoices(root);
  const find = <T extends HTMLElement = HTMLElement>(selector: string) => root.querySelector<T>(selector)!;
  const status = find('[role="status"]');
  const actions = find(".preview-share-actions");
  const create = find(".preview-share-create");
  const note = find(".preview-share-note");
  const history = find(".preview-transfers");
  const duration = find<HTMLSelectElement>("#file-share-duration");
  const custom = find<HTMLInputElement>("#file-share-minutes");
  const start = find<HTMLButtonElement>("#file-share-start");
  const resume = find<HTMLButtonElement>("#file-share-resume");
  const qr = find<HTMLButtonElement>("#file-share-qr");
  qr.classList.toggle("hidden", !settings.shareQr);
  const code = bindQR(qr, signal);
  let current: Share | undefined;
  let busy = false;
  let lastRendered = "";

  const minutes = () => (duration.value === "custom" ? custom.valueAsNumber : Number(duration.value));
  const validate = () => {
    const invalid = duration.value === "custom" && (!custom.validity.valid || !/^\d+$/.test(custom.value));
    start.disabled = busy || invalid || current?.status === "starting";
  };
  duration.onchange = () => {
    custom.parentElement!.classList.toggle("hidden", duration.value !== "custom");
    if (duration.value === "custom") custom.focus();
    validate();
  };
  custom.oninput = validate;

  function render(records: Share[]) {
    const record = records.find((item) => item.path === detail.text);
    const key = JSON.stringify(record ?? null);
    if (key === lastRendered) return;
    lastRendered = key;
    const active = record?.status === "active";
    const starting = record?.status === "starting";
    if (current?.id !== record?.id || !active) code.close();
    current = record;
    status.textContent = tr(record ? (states[record.status] ?? record.status) : "未共享");
    status.classList.toggle("active", active);
    actions.classList.toggle("hidden", !active);
    create.classList.toggle("hidden", active);
    if (active)
      find(".preview-share-actions .muted").textContent = englishShare
        ? `Expires at ${timestamp(record.expires)}`
        : `${timestamp(record.expires)} 到期`;
    resume.classList.toggle("hidden", record?.status !== "paused");
    start.textContent = starting ? "正在生成…" : record?.status === "paused" ? "生成新链接" : "生成分享链接";
    note.textContent = record?.error ?? "";
    note.classList.toggle("hidden", !note.textContent);
    note.classList.toggle("error", !!record?.error);
    const downloads = record?.downloads ?? [];
    const draining = !active && downloads.some((item) => item.status === "sending");
    find(".preview-share-draining").classList.toggle("hidden", !draining && !starting);
    find(".preview-share-draining span").textContent = starting ? "正在生成链接…" : "已开始的下载仍在传输。";
    find("#file-share-cancel").textContent = starting ? "停止生成" : "停止传输";
    history.classList.toggle("hidden", !(record?.hasShared || record?.url || downloads.length));
    const count = downloads.filter((item) => item.status === "finished").length;
    find(".preview-transfers header span").textContent = englishShare ? `${count} sent` : `已发送 ${count} 次`;
    find(".preview-transfers ul").innerHTML = downloadRows(downloads);
    validate();
    code.place();
  }

  async function perform(action: "create" | "resume" | "pause" | "copy") {
    const record = current;
    if (signal.aborted || (busy && action !== "pause")) return;
    busy = true;
    code.close();
    validate();
    try {
      if (action === "create") {
        const result = await invoke<Share[]>("share_create", { id: detail.clip.id, paths: [], minutes: minutes() });
        if (!signal.aborted) reportCreated(result, settings, toast);
      } else if (record) {
        await invoke("share_action", { id: record.id, action });
        if (!signal.aborted && action === "copy") toast(copied(record, settings));
        if (!signal.aborted && action === "resume") await reportResumed(record, settings, toast);
      }
    } catch (error) {
      if (!signal.aborted) toast(String(error), true);
    } finally {
      busy = false;
      validate();
    }
  }
  start.onclick = () => void perform("create");
  resume.onclick = () => void perform("resume");
  find("#file-share-copy").onclick = () => void perform("copy");
  find("#file-share-stop").onclick = find("#file-share-cancel").onclick = () => void perform("pause");
  qr.onclick = () => {
    if (current && current.expires > Date.now()) void code.toggle(current.url);
  };
  void watchShares(signal, render, toast).catch((error) => {
    if (!signal.aborted) toast(String(error), true);
  });
}

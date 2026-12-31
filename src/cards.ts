import { invoke } from "@tauri-apps/api/core";
import { tr } from "./i18n";
import type { Clip, Detail, Settings } from "./types";
import { color, esc, icon, kinds } from "./ui";
import { watchFileCard, unwatchFileCard } from "./file-cards";

const sourceIcons = new Map<string, Promise<string | null>>();

export function cardDate(value: number) {
  const stamp = new Date(value);
  if (!Number.isFinite(stamp.getTime())) return "";
  if (stamp.toDateString() !== new Date().toDateString()) {
    const pad = (n: number) => String(n).padStart(2, "0");
    return `${stamp.getFullYear()}-${pad(stamp.getMonth() + 1)}-${pad(stamp.getDate())} ${pad(stamp.getHours())}:${pad(stamp.getMinutes())}:${pad(stamp.getSeconds())}`;
  }
  const minutes = Math.floor((Date.now() - value) / 60000);
  if (minutes < 1) return tr("刚刚");
  if (minutes < 60) return tr(`${minutes}分钟前`);
  return tr(`${Math.floor(minutes / 60)}小时前`);
}

export function cardBody(clip: Clip, prefs: Settings, onDesktop: boolean, shareCaption?: (path: string) => string) {
  const meta = kinds[clip.kind] ?? kinds.text;
  const content =
    clip.kind === "image"
      ? `<div class="card-media"><span>${icon("image")}</span><img class="card-image" data-image="${clip.id}" alt="剪贴板图片" draggable="false"></div>`
      : clip.kind === "file"
        ? `<p class="card-text" data-file="${clip.id}" data-captured="${clip.capturedAt}">${esc(clip.preview)}</p>`
        : clip.kind === "color"
          ? `<div class="card-color"><span class="swatch" data-swatch="${clip.id}"></span><p>${esc(clip.preview)}</p></div>`
          : `<p class="card-text">${esc(clip.preview || "富文本片段")}</p>`;
  const type = prefs.cardKind ? `<span class="card-type">${icon(meta.icon)}<span>${tr(meta.name)}</span></span>` : "";
  const metaBody = [
    onDesktop ? `<span class="on-desktop" title="${tr("已钉到桌面")}">${icon("desktop")}</span>` : "",
    prefs.cardAi && clip.aiCategory
      ? `<span class="ai-category">${icon("sparkles")}<span>${esc(clip.aiCategory)}</span></span>`
      : "",
    prefs.cardPin && clip.pinned ? `<span class="pinned" aria-label="已置顶">${icon("pin")}</span>` : "",
    prefs.cardTime ? `<time data-copy-time="${clip.capturedAt}"></time>` : "",
  ].join("");
  const footer = [
    prefs.cardSource && clip.source ? sourceApp(clip.source, clip.sourceId) : "",
    prefs.cardDetails && prefs.sharing && clip.filePath && shareCaption
      ? `<span class="card-detail">${esc(tr(shareCaption(clip.filePath)))}</span>`
      : "",
    prefs.cardDetails && clip.caption ? `<span class="card-detail">${esc(tr(clip.caption))}</span>` : "",
  ].join("");
  return `${type || metaBody ? `<div class="card-head">${type}<div class="card-meta">${metaBody}</div></div>` : ""}
    <div class="card-body">${clip.title ? `<strong class="card-title">${esc(clip.title)}</strong>` : ""}${content}</div>
    ${footer ? `<div class="card-foot">${footer}</div>` : ""}`;
}

export function cardLabel(clip: Clip) {
  return clip.title || clip.preview.slice(0, 80) || kinds[clip.kind].name;
}

export function updateCardTimes(root: ParentNode) {
  for (const time of root.querySelectorAll<HTMLTimeElement>("[data-copy-time]")) {
    const label = cardDate(Number(time.dataset.copyTime));
    if (time.textContent !== label) time.textContent = label;
  }
}

export function sourceApp(source: string, id?: string | null) {
  return `<span class="source-app" data-source-image="${esc(id || source)}">${icon("app")}<span>${esc(source)}</span></span>`;
}

export function sourceArt(root: ParentNode) {
  for (const node of root.querySelectorAll<HTMLElement>("[data-source-image]")) {
    const source = node.dataset.sourceId || node.dataset.sourceImage!;
    let image = sourceIcons.get(source);
    if (!image) {
      image = invoke<ArrayBuffer>("app_icon", { source })
        .then((data) => (data.byteLength ? URL.createObjectURL(new Blob([data], { type: "image/png" })) : null))
        .catch(() => null);
      sourceIcons.set(source, image);
      void image.then((value) => {
        if (!value)
          setTimeout(() => {
            if (sourceIcons.get(source) === image) sourceIcons.delete(source);
          }, 10000);
      });
      if (sourceIcons.size > 64) {
        const source = sourceIcons.keys().next().value!;
        const oldest = sourceIcons.get(source);
        sourceIcons.delete(source);
        void oldest?.then((url) => {
          if (url) URL.revokeObjectURL(url);
        });
      }
    }
    void image.then((url) => {
      const fallback = node.querySelector("svg");
      if (!url || !node.isConnected || !fallback) return;
      const icon = document.createElement("img");
      icon.alt = "";
      icon.draggable = false;
      icon.src = url;
      fallback.replaceWith(icon);
    });
  }
}

export function prepareCard(element: HTMLElement, content: string) {
  unwatchFileCard(element);
  element.innerHTML = content;
  const swatch = element.querySelector<HTMLElement>("[data-swatch]");
  if (swatch) {
    void invoke<Detail>("detail", { id: Number(swatch.dataset.swatch) })
      .then((detail) => {
        swatch.style.backgroundColor = color(detail.color ?? "");
      })
      .catch(() => undefined);
  }
  watchFileCard(element);
  sourceArt(element);
}

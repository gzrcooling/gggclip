import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import waveform from "lucide/icons/audio-lines.svg?raw";
import film from "lucide/icons/film.svg?raw";
import { tr } from "./i18n";
import type { FilePreview } from "./types";

type Thumbnail = FilePreview | { kind: "frame"; canvas: HTMLCanvasElement };
type Entry = { expires: number; preview: Thumbnail; bytes: number };
const cache = new Map<string, Entry>();
const queued = new Map<HTMLElement, string>();
const watched = new WeakSet<HTMLElement>();
const visible = new Set<HTMLElement>();
const readyAt = new WeakMap<HTMLElement, number>();
const running = new Map<string, { targets: Set<HTMLElement>; cancel: AbortController }>();
const key = (node: HTMLElement) =>
  node.dataset.image ? "image:" + node.dataset.image : `${node.dataset.file}:${node.dataset.captured}`;
let bytes = 0;

function evict(id: string) {
  bytes -= cache.get(id)?.bytes ?? 0;
  cache.delete(id);
}

function remember(id: string, preview: Thumbnail) {
  // Include the decoded image as well as its base64 copy. The decoder limits
  // each still to 520px, so this intentionally overestimates narrow images.
  const cost =
    preview.kind === "image"
      ? 520 * 520 * 4 + 2 * preview.png.length
      : preview.kind === "frame"
        ? preview.canvas.width * preview.canvas.height * 4
        : "text" in preview
          ? 2 * preview.text.length
          : 64;
  evict(id);
  bytes += cost;
  const immutable = id.startsWith("image:") && preview.kind === "image";
  cache.set(id, { preview, bytes: cost, expires: immutable ? Infinity : performance.now() + 30_000 });
  while (cache.size > 192 || bytes > 48 * 1024 * 1024) evict(cache.keys().next().value!);
}

function unqueue(node: HTMLElement) {
  visible.delete(node);
  queued.delete(node);
  readyAt.delete(node);
  const task = running.get(key(node));
  if (task?.targets.delete(node) && !task.targets.size) task.cancel.abort();
}

const observer = new IntersectionObserver(
  (entries) => {
    for (const entry of entries) {
      const node = entry.target as HTMLElement;
      if (!entry.isIntersecting || !node.isConnected || !watched.has(node)) {
        unqueue(node);
        continue;
      }
      visible.add(node);
      const id = key(node);
      const cached = cache.get(id);
      if (cached && cached.expires > performance.now()) {
        cache.delete(id);
        cache.set(id, cached);
        paint(node, cached.preview);
        continue;
      }
      if (cached) evict(id);
      const task = running.get(id);
      if (task && !task.cancel.signal.aborted) task.targets.add(node);
      else {
        // A fast flick should not open every file crossed en route.
        readyAt.set(node, performance.now() + 40);
        queued.set(node, id);
      }
    }
    drain();
  },
  { rootMargin: "100px" }
);

let deferUntil = 0;
let resume = 0;
export function deferCardDecoding() {
  deferUntil = performance.now() + 95;
  clearTimeout(resume);
  resume = window.setTimeout(drain, 100);
}
function drain() {
  const now = performance.now();
  let wake = Infinity;
  for (const [node, id] of queued) {
    if (running.size >= 2) return;
    if (running.has(id)) continue;
    const ready = Math.max(readyAt.get(node) ?? 0, deferUntil);
    if (now < ready) {
      wake = Math.min(wake, ready);
      continue;
    }
    queued.delete(node);
    if (!visible.has(node) || !node.isConnected || key(node) !== id) continue;
    const targets = new Set([node]);
    for (const [other, pending] of queued) {
      if (pending === id) {
        targets.add(other);
        queued.delete(other);
      }
    }
    const cancel = new AbortController();
    running.set(id, { targets, cancel });
    void load(node, cancel.signal)
      .then((preview) => {
        if (cancel.signal.aborted) return;
        remember(id, preview);
        for (const target of targets) {
          if (target.isConnected && visible.has(target) && key(target) === id) paint(target, preview);
        }
      })
      .finally(() => {
        running.delete(id);
        drain();
      });
  }
  if (Number.isFinite(wake)) {
    clearTimeout(resume);
    resume = window.setTimeout(drain, Math.ceil(wake - now));
  }
}

async function load(node: HTMLElement, signal: AbortSignal): Promise<Thumbnail> {
  try {
    const id = Number(node.dataset.image || node.dataset.file);
    if (node.dataset.image) {
      const data = await invoke<ArrayBuffer>("clip_image", { id, thumbnail: true });
      if (signal.aborted) return { kind: "unsupported" };
      const png = await new Promise<string>((resolve, reject) => {
        const reader = new FileReader();
        reader.onerror = () => reject(reader.error);
        reader.onload = () => resolve(String(reader.result).split(",")[1]);
        reader.readAsDataURL(new Blob([data], { type: "image/png" }));
      });
      return { kind: "image", png };
    }
    const file = await invoke<FilePreview>("file_preview", { id, card: true });
    if (file.kind !== "video" || signal.aborted) return file;
    // macOS usually supplies a native thumbnail. For a video the system can
    // decode in its WebView, capture a frame locally without starting playback.
    return await new Promise<Thumbnail>((resolve) => {
      const video = document.createElement("video");
      const fallback = () => finish(file);
      const timer = window.setTimeout(fallback, 3200);
      const finish = (result: Thumbnail) => {
        clearTimeout(timer);
        signal.removeEventListener("abort", fallback);
        video.onerror = video.onloadeddata = null;
        video.removeAttribute("src");
        video.load();
        resolve(result);
      };
      signal.addEventListener("abort", fallback, { once: true });
      video.onerror = fallback;
      video.onloadeddata = () => {
        const ratio = 520 / Math.max(video.videoWidth, video.videoHeight);
        if (!Number.isFinite(ratio)) return fallback();
        const canvas = document.createElement("canvas");
        canvas.width = Math.max(1, Math.round(video.videoWidth * ratio));
        canvas.height = Math.max(1, Math.round(video.videoHeight * ratio));
        const context = canvas.getContext("2d");
        if (!context) return fallback();
        try {
          context.drawImage(video, 0, 0, canvas.width, canvas.height);
        } catch {
          return fallback();
        }
        finish({ kind: "frame", canvas });
      };
      video.muted = true;
      video.playsInline = true;
      video.preload = "auto";
      video.src = convertFileSrc(String(id), "gggmedia");
    });
  } catch {
    return { kind: "unsupported" };
  }
}

function paint(node: HTMLElement, file: Thumbnail) {
  if (node instanceof HTMLImageElement) {
    if (file.kind === "image") {
      node.onload = () => node.classList.add("loaded");
      node.src = `data:image/png;base64,${file.png}`;
    }
    return;
  }
  if (!node.dataset.filename) node.dataset.filename = node.textContent ?? "";
  if (file.kind === "unsupported" || ("text" in file && !file.text.trim())) {
    if (node.previousElementSibling?.hasAttribute("data-file-title")) node.previousElementSibling.remove();
    node.className = "card-text";
    node.textContent = node.dataset.filename;
    return;
  }
  if (!node.previousElementSibling) {
    const title = document.createElement("strong");
    title.className = "card-title";
    title.dataset.fileTitle = "";
    title.textContent = node.dataset.filename;
    node.before(title);
  }
  if (file.kind === "image" || file.kind === "frame") {
    const image = document.createElement(file.kind === "image" ? "img" : "canvas");
    image.draggable = false;
    image.className = "card-image loaded";
    if (file.kind === "frame" && image instanceof HTMLCanvasElement) {
      image.width = file.canvas.width;
      image.height = file.canvas.height;
      image.setAttribute("aria-label", "视频首帧");
      image.getContext("2d")?.drawImage(file.canvas, 0, 0);
    } else if (file.kind === "image" && image instanceof HTMLImageElement) {
      image.alt = tr("图片文件");
      image.onerror = () => {
        if (image.parentElement === node) paint(node, { kind: "unsupported" });
      };
      image.src = `data:image/png;base64,${file.png}`;
    }
    node.className = "card-media";
    node.replaceChildren(image);
  } else if ("text" in file) {
    node.className = "card-text";
    const excerpt = file.text.trim().replace(/\s+/gu, " ");
    node.textContent = Array.from(excerpt).slice(0, 180).join("");
  } else {
    node.className = "card-text muted";
    node.innerHTML = file.kind === "audio" ? waveform + " " + tr("音频") : film + " " + tr("视频");
  }
}

export function watchFileCard(element: HTMLElement) {
  const node = element.querySelector<HTMLElement>("[data-file],[data-image]");
  if (node) {
    watched.add(node);
    observer.observe(node);
  }
}

export function unwatchFileCard(element: HTMLElement) {
  const node = element.querySelector<HTMLElement>("[data-file],[data-image]");
  if (node) {
    watched.delete(node);
    unqueue(node);
    observer.unobserve(node);
  }
}

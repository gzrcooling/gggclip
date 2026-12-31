import { tr } from "./i18n";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { LogicalSize, PhysicalPosition } from "@tauri-apps/api/dpi";
import { listen } from "@tauri-apps/api/event";
import { currentMonitor, getCurrentWindow } from "@tauri-apps/api/window";
import { confirm, save } from "@tauri-apps/plugin-dialog";
import MarkdownIt from "markdown-it";
import { enhanceChoices, placePopover } from "./choice";
import { languages, defaultTranslation, translationInfo } from "./intelligence";
import { mountFileShare } from "./preview-share";
import type { Detail, FilePreview, Settings, Share, Snapshot } from "./types";
import { button, byId, color, esc, icon, iconButton, kinds, option } from "./ui";
import "./preview.css";

const mac = /Mac/.test(navigator.userAgent);
const win = getCurrentWindow();
const dialog = byId<HTMLDialogElement>("dialog");
const markdown = new MarkdownIt({ html: false, linkify: false, typographer: false });
markdown.renderer.rules.image = (tokens, index) => esc(tokens[index].content);
markdown.renderer.rules.table_open = () => '<div class="markdown-table" tabindex="0"><table>';
markdown.renderer.rules.table_close = () => "</table></div>\n";
type Toast = (message: string, error?: boolean) => void;
type Preview = {
  id: number;
  signal: AbortSignal;
  toast: Toast;
  settings: Settings;
  dirty: boolean;
  saving: boolean;
  closeTranslation?: () => void;
  updateTranslation?: () => void;
  updateSharing?: () => void;
  updateAppend?: (id: number | null) => void;
  compact?: () => void;
};

function bind(view: Preview, id: string, action: () => unknown) {
  const control = byId<HTMLButtonElement>(id);
  if (!control) return;
  control.onclick = async () => {
    try {
      await action();
    } catch (error) {
      if (!view.signal.aborted) view.toast(String(error), true);
    }
  };
}

async function canLeave(view?: Preview) {
  if (view?.saving) {
    view.toast("正在保存，请稍候");
    return false;
  }
  if (!view?.dirty) return true;
  return confirm("还有未保存的修改。放弃后，这些修改将丢失。", {
    title: "放弃修改？",
    kind: "warning",
    okLabel: "放弃修改",
    cancelLabel: "继续编辑",
  });
}

function setDirty(view: Preview, dirty: boolean) {
  if (view.dirty === dirty) return;
  view.dirty = dirty;
  byId("unsaved").classList.toggle("hidden", !dirty);
  void invoke("preview_dirty", { dirty }).catch((e) => view.toast(String(e), true));
}

function saveControls(label: string, space = true) {
  return `${space ? '<span class="spacer"></span>' : ""}<span id="unsaved" class="hidden muted">未保存</span>${button("preview-save", label, undefined, "accent")}`;
}

function bindSave(
  view: Preview,
  editor: HTMLTextAreaElement,
  save: (text: string) => Promise<void>,
  allowEmpty = false
) {
  const control = byId<HTMLButtonElement>("preview-save");
  let saved = editor.value;
  const update = () => {
    setDirty(view, editor.value !== saved);
    control.disabled = view.saving || editor.readOnly || !view.dirty || (!allowEmpty && !editor.value.trim());
  };
  update();
  editor.addEventListener("input", update);
  bind(view, "preview-save", async () => {
    if (control.disabled) return;
    const value = editor.value;
    view.saving = true;
    update();
    try {
      await save(value);
      saved = value;
      view.toast(allowEmpty ? "已保存到原文件" : "已保存修改");
    } finally {
      view.saving = false;
      update();
    }
  });
  return update;
}

function showText(view: Preview, detail: Detail, content: HTMLElement, appendId: number | null) {
  const { clip, html, rtf } = detail;
  content.innerHTML = `<textarea id="preview-text" class="preview-text" aria-label="片段内容" spellcheck="false"></textarea>
    ${html || rtf ? `<details class="rich-source"><summary>查看富文本源码</summary><pre>${esc(html || rtf)}</pre></details>` : ""}
    <div class="preview-actions">
    ${detail.color ? `<span class="preview-swatch" style="background:${color(detail.color)}"></span>` : ""}
    ${button("preview-open", "打开链接", "arrowUpRight", "hidden")}
    <span id="append-hint" class="muted hidden">正在追加复制，结束后再编辑</span><span class="spacer"></span>
    ${button("preview-translate", "翻译")}${saveControls(html || rtf ? "保存为纯文本" : "保存", false)}</div>`;
  const editor = byId<HTMLTextAreaElement>("preview-text");
  editor.value = detail.text || html || "";
  if (detail.color) editor.classList.add("monospace");
  const open = byId("preview-open");
  let savedLink = "";
  let linkRevision = 0;
  function updateLink() {
    const hidden = !savedLink || editor.value !== savedLink;
    open.classList.toggle("hidden", hidden);
    byId("reveal-share")?.classList.toggle("hidden", hidden);
  }
  async function linkActions(item: Detail) {
    const revision = ++linkRevision;
    byId("reveal-share")?.remove();
    savedLink = item.clip.kind === "link" ? item.text : "";
    updateLink();
    if (!savedLink) return;
    let shareId: string | undefined;
    if (!item.clip.sharePath) {
      const records = await invoke<Share[]>("share_list");
      shareId = records.find((r) => r.url && r.url === savedLink.trim())?.id;
      if (!shareId || view.signal.aborted || revision !== linkRevision) return;
    }
    byId("preview-source").insertAdjacentHTML(
      "beforebegin",
      button("reveal-share", mac ? "在 Finder 显示原文件" : "定位原文件")
    );
    bind(view, "reveal-share", () =>
      shareId
        ? invoke("share_action", { id: shareId, action: "reveal" })
        : invoke("open_clip", { id: view.id, reveal: true })
    );
    updateLink();
  }
  bind(view, "preview-open", () => invoke("open_clip", { id: view.id, reveal: false }));
  editor.addEventListener("input", updateLink);
  void linkActions(detail).catch(() => undefined);

  const update = bindSave(view, editor, async (value) => {
    const edited = await invoke<number>("clip_action", { id: view.id, action: "edit", value });
    if (view.signal.aborted) return;
    // De-duplication can merge the edit into a different item.
    view.id = edited;
    dialog.querySelector(".preview-summary")?.remove();
    content.querySelector(".rich-source")?.remove();
    content.querySelector(".preview-swatch")?.remove();
    editor.classList.remove("monospace");
    byId("preview-save").textContent = "保存";
    byId("reveal-share")?.remove();
    ++linkRevision;
    savedLink = "";
    updateLink();
    // Saving already succeeded. Do not mark the draft dirty if a later refresh fails.
    try {
      const [item, snapshot] = await Promise.all([
        invoke<Detail>("detail", { id: edited }),
        invoke<Snapshot>("snapshot"),
      ]);
      if (view.signal.aborted) return;
      const type = kinds[item.clip.kind];
      dialog.querySelector(".preview-kind")!.innerHTML = icon(type.icon);
      dialog.querySelector(".preview-label strong")!.textContent = tr(type.name);
      editor.classList.toggle("monospace", !!item.color);
      if (item.color)
        open.insertAdjacentHTML(
          "beforebegin",
          `<span class="preview-swatch" style="background:${color(item.color)}"></span>`
        );
      view.updateAppend?.(snapshot.appendId);
      await linkActions(item);
    } catch {
      /* The item may have been removed since the save. */
    }
  });
  view.updateAppend = (id) => {
    editor.readOnly = id === view.id;
    byId("append-hint").classList.toggle("hidden", !editor.readOnly);
    update();
  };
  view.updateAppend(appendId);
  bindTranslation(view, editor, "preview-translate");
}

async function showImage(view: Preview, detail: Detail, content: HTMLElement) {
  const data = await invoke<ArrayBuffer>("clip_image", { id: view.id, thumbnail: false });
  if (view.signal.aborted) return;
  const url = URL.createObjectURL(new Blob([data], { type: "image/png" }));
  view.signal.addEventListener("abort", () => URL.revokeObjectURL(url), { once: true });
  content.innerHTML = `<div class="image-preview" id="image-pane"><img src="${esc(url)}" alt="剪贴板图片"></div>
    <textarea id="ocr-text" class="preview-text hidden" aria-label="识别结果" spellcheck="false"></textarea>
    <div class="preview-actions">${button("ocr-toggle", detail.ocr ? "查看文字" : "提取文字")}
      <span id="ocr-progress" class="spinner hidden" role="status" aria-label="正在提取文字"></span>
      ${button("ocr-copy", "复制文字", undefined, "hidden")}${button("ocr-translate", "翻译", undefined, "hidden")}
      <span class="spacer"></span>${button("preview-export", "导出图片", "image")}</div>`;
  const editor = byId<HTMLTextAreaElement>("ocr-text");
  const toggle = byId<HTMLButtonElement>("ocr-toggle");
  editor.value = detail.ocr ?? "";
  let recognized = !!detail.ocr;
  let showText = false;
  const update = () => {
    for (const id of ["ocr-copy", "ocr-translate"]) {
      const button = byId<HTMLButtonElement>(id);
      button.classList.toggle("hidden", !showText);
      button.disabled = !editor.value.trim();
    }
    view.updateTranslation?.();
  };
  editor.oninput = update;
  bind(view, "ocr-toggle", async () => {
    if (!recognized) {
      toggle.disabled = true;
      const progress = byId("ocr-progress");
      progress.classList.remove("hidden");
      try {
        const result = await invoke<string>("recognize_image", { id: view.id });
        if (view.signal.aborted) return;
        if (!result.trim()) {
          view.toast("未识别到文字");
          return;
        }
        editor.value = result;
        recognized = true;
      } finally {
        toggle.disabled = false;
        progress.classList.add("hidden");
      }
    }
    showText = !showText;
    toggle.textContent = showText ? "查看图片" : "查看文字";
    byId("image-pane").classList.toggle("hidden", showText);
    editor.classList.toggle("hidden", !showText);
    update();
  });
  bind(view, "ocr-copy", async () => {
    await invoke("copy_text", { text: editor.value });
    view.toast("已复制文字");
  });
  bindTranslation(view, editor, "ocr-translate");
  bind(view, "preview-export", async () => {
    const path = await save({
      defaultPath: `GGGclip Image ${view.id}.png`,
      filters: [{ name: "PNG 图片", extensions: ["png"] }],
    });
    if (path) {
      await invoke("export_image", { id: view.id, path });
      view.toast("图片已导出");
    }
  });
}

// Match the native preview's UTF-8 section boundaries. Never split a fenced
// code block. Prefer blank lines or the beginning of another block.
async function markdownSections(text: string, cancelled: () => boolean) {
  if (text.length < 8192) return [text];
  const bytes = new TextEncoder().encode(text);
  if (bytes.length <= 32768) return [text];
  const decoder = new TextDecoder("utf-8", { ignoreBOM: true });
  const sections: string[] = [];
  let start = 0;
  let marker = 0;
  let width = 0;
  let pause = 256 * 1024;
  for (let line = 0; line < bytes.length;) {
    const newline = bytes.indexOf(10, line);
    const end = newline < 0 ? bytes.length : newline;
    let first = line;
    while (first < end && [9, 13, 32].includes(bytes[first])) first++;
    const length = line - start;
    if (
      !marker &&
      length >= 8192 &&
      (first === end ||
        /^(?:#|>|[-+*] |[0-9]+[.)] )/.test(decoder.decode(bytes.subarray(line, Math.min(line + 64, end)))) ||
        (length >= 16384 && !bytes.subarray(line, end).includes(124)))
    ) {
      sections.push(decoder.decode(bytes.subarray(start, line)));
      start = line;
    }
    if (bytes[first] === 96 || bytes[first] === 126) {
      let after = first + 1;
      while (after < end && bytes[after] === bytes[first]) after++;
      if (!marker && after - first >= 3) {
        marker = bytes[first];
        width = after - first;
      } else if (
        marker === bytes[first] &&
        after - first >= width &&
        !decoder.decode(bytes.subarray(after, end)).trim()
      ) {
        marker = 0;
      }
    }
    line = end + 1;
    if (line >= pause) {
      await new Promise((resolve) => setTimeout(resolve, 0));
      if (cancelled()) return [];
      pause = line + 256 * 1024;
    }
  }
  sections.push(decoder.decode(bytes.subarray(start)));
  return sections;
}

function lazyMarkdown(view: Preview, source: HTMLTextAreaElement, rendered: HTMLElement) {
  let timer = 0;
  let revision = 0;
  let observer: IntersectionObserver | undefined;
  const render = async () => {
    const request = ++revision;
    const cancelled = () => view.signal.aborted || request !== revision;
    const sections = await markdownSections(source.value, cancelled);
    if (cancelled()) return;
    observer?.disconnect();
    const top = rendered.scrollTop;
    if (sections.length === 1) {
      rendered.innerHTML = markdown.render(sections[0]);
    } else {
      // Reserve space for unvisited sections. Only parse those near the viewport.
      const fragment = document.createDocumentFragment();
      const queue = new Map<HTMLElement, string>();
      observer = new IntersectionObserver(
        (entries, self) => {
          if (cancelled()) return;
          for (const entry of entries) {
            if (!entry.isIntersecting) continue;
            const node = entry.target as HTMLElement;
            self.unobserve(node);
            const text = queue.get(node);
            if (text === undefined) continue;
            node.innerHTML = markdown.render(text);
            node.style.removeProperty("height");
            queue.delete(node);
          }
        },
        { root: rendered, rootMargin: "480px 0px" }
      );
      for (const text of sections) {
        const node = document.createElement("section");
        node.className = "markdown-section";
        node.style.height = Math.min(8000, Math.max(80, Math.ceil(text.length / 55) * 21)) + "px";
        fragment.append(node);
        queue.set(node, text);
        observer.observe(node);
      }
      rendered.replaceChildren(fragment);
    }
    rendered.scrollTop = top;
  };
  void render();
  source.oninput = () => {
    ++revision;
    clearTimeout(timer);
    timer = window.setTimeout(render, 60);
  };
  view.signal.addEventListener(
    "abort",
    () => {
      clearTimeout(timer);
      observer?.disconnect();
    },
    { once: true }
  );
}

function bindMarkdown(view: Preview, file: Extract<FilePreview, { kind: "markdown" }>) {
  const source = byId<HTMLTextAreaElement>("markdown-source");
  const rendered = byId("markdown-render");
  const split = byId("markdown-split");
  const grip = byId("markdown-grip");
  source.value = file.text;
  source.readOnly = !file.stamp;
  source.setSelectionRange(0, 0);
  let percent = 50;
  function setSplit(value: number) {
    const minimum = Math.min(50, Math.ceil(22_000 / Math.max(1, split.clientWidth - 1)));
    percent = Math.min(100 - minimum, Math.max(minimum, Math.round(value)));
    split.style.setProperty("--source-width", `${percent}%`);
    grip.setAttribute("aria-valuemin", String(minimum));
    grip.setAttribute("aria-valuemax", String(100 - minimum));
    grip.setAttribute("aria-valuenow", String(percent));
  }
  const resize = new ResizeObserver(() => setSplit(percent));
  resize.observe(split);
  view.signal.addEventListener("abort", () => resize.disconnect(), { once: true });
  setSplit(percent);
  grip.onpointerdown = (event) => {
    event.preventDefault();
    grip.setPointerCapture(event.pointerId);
  };
  grip.onpointermove = (event) => {
    if (!grip.hasPointerCapture(event.pointerId)) return;
    const rect = split.getBoundingClientRect();
    setSplit((100 * (event.clientX - rect.left)) / rect.width);
  };
  grip.ondblclick = () => setSplit(50);
  grip.onkeydown = (event) => {
    if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
      event.preventDefault();
      setSplit(percent + (event.key === "ArrowLeft" ? -5 : 5));
    }
  };
  lazyMarkdown(view, source, rendered);
  rendered.onclick = (event) => {
    const link = (event.target as Element).closest<HTMLAnchorElement>("a");
    if (!link) return;
    event.preventDefault();
    if (/^https?:\/\//i.test(link.getAttribute("href") ?? "")) {
      void invoke("open_link", { url: link.href }).catch((error) => view.toast(String(error), true));
    }
  };
  if (file.stamp)
    bindSave(
      view,
      source,
      async (text) => {
        fileMessage(view, "");
        try {
          file.stamp = await invoke<string>("markdown_save", { id: view.id, text, stamp: file.stamp });
        } catch (error) {
          fileMessage(view, String(error));
          throw error;
        }
      },
      true
    );
}

function selectCustomDuration(view: Preview) {
  if (view.signal.aborted || !view.settings.sharing) return;
  const select = byId<HTMLSelectElement>("file-share-duration");
  if (!select) return;
  select.value = "custom";
  select.dispatchEvent(new Event("change"));
  // The asynchronous share lookup may still have the picker hidden.
  const input = byId<HTMLInputElement>("file-share-minutes");
  if (input?.offsetWidth) input.focus();
}

function fileMessage(view: Preview, message: string) {
  if (view.signal.aborted) return;
  const note = byId("file-error");
  note.textContent = tr(message);
  note.classList.toggle("hidden", !message);
}

function fileButtons(view: Preview) {
  const { id, signal } = view;
  const open = byId<HTMLButtonElement>("preview-open");
  const quick = byId<HTMLButtonElement>("quick-look");
  const reveal = byId<HTMLButtonElement>("preview-reveal");
  async function act(button: HTMLButtonElement, action: string, reveal?: boolean) {
    button.disabled = true;
    fileMessage(view, "");
    try {
      await invoke(action, { id, reveal });
    } catch (error) {
      fileMessage(view, String(error));
      if (button === quick) open.classList.remove("hidden");
    } finally {
      button.disabled = false;
    }
  }
  quick.onclick = () => void act(quick, "quick_look");
  open.onclick = () => void act(open, "open_clip", false);
  reveal.onclick = () => void act(reveal, "open_clip", true);
  // Keep the existing copy shortcut without adding it to the native file toolbar.
  window.addEventListener(
    "keydown",
    (event) => {
      if (
        !(mac ? event.metaKey : event.ctrlKey) ||
        event.key.toLowerCase() !== "c" ||
        event.defaultPrevented ||
        event.repeat ||
        event.isComposing ||
        event.shiftKey ||
        event.altKey ||
        (event.target as Element).closest("input,textarea,[contenteditable]") ||
        !window.getSelection()?.isCollapsed
      )
        return;
      event.preventDefault();
      void invoke<string>("clip_copy", { id, paste: false })
        .then((message) => {
          if (!signal.aborted) view.toast(message);
        })
        .catch((error) => fileMessage(view, String(error)));
    },
    { signal }
  );
  return (kind: FilePreview["kind"] | "unavailable" | "playback-error" | "readonly") => {
    quick.classList.toggle("hidden", !mac || !["image", "unsupported", "playback-error"].includes(kind));
    open.classList.toggle("hidden", kind === "unavailable" || (mac && !["readonly", "playback-error"].includes(kind)));
    if (kind === "readonly") reveal.after(open);
  };
}

function videoFullscreen(video: HTMLVideoElement) {
  const media = video as HTMLVideoElement & { webkitDisplayingFullscreen?: boolean; webkitPresentationMode?: string };
  const page = document as Document & { webkitFullscreenElement?: Element };
  return (
    video.hasAttribute("data-native-fullscreen") ||
    media.webkitDisplayingFullscreen ||
    media.webkitPresentationMode === "fullscreen" ||
    document.fullscreenElement?.contains(video) ||
    page.webkitFullscreenElement?.contains(video)
  );
}

function playFile(view: Preview, display: HTMLElement, kind: "audio" | "video", onError: () => void) {
  const { id, signal } = view;
  const player = document.createElement(kind);
  player.controls = true;
  player.preload = "metadata";
  player.setAttribute("aria-label", tr(kind === "audio" ? "音频" : "视频"));
  let failed = false;
  let pauseTimer = 0;
  const dispose = () => {
    clearTimeout(pauseTimer);
    player.onerror = player.onloadedmetadata = null;
    player.pause();
    player.removeAttribute("src");
    player.load();
  };
  player.onerror = () => {
    if (signal.aborted || failed) return;
    failed = true;
    dispose();
    display.innerHTML = '<p class="muted">此文件无法在内置播放器中播放。</p>';
    onError();
    view.compact?.();
  };
  if (player instanceof HTMLVideoElement) {
    player.playsInline = true;
    player.addEventListener(
      "webkitbeginfullscreen",
      () => {
        clearTimeout(pauseTimer);
        player.setAttribute("data-native-fullscreen", "");
      },
      { signal }
    );
    player.addEventListener("webkitendfullscreen", () => player.removeAttribute("data-native-fullscreen"), { signal });
    // A video container can contain only an audio track.
    player.onloadedmetadata = () => {
      if (signal.aborted || player.videoWidth || player.videoHeight) return;
      player.classList.add("audio-only");
      player.setAttribute("aria-label", tr("音频"));
      view.compact?.();
    };
    if (mac) {
      void invoke<FilePreview>("file_preview", { id, card: true })
        .then((frame) => {
          if (!signal.aborted && !failed && !player.currentTime && frame.kind === "image") {
            player.poster = `data:image/png;base64,${frame.png}`;
          }
        })
        .catch(() => undefined);
    }
  } else {
    view.compact?.();
  }
  display.replaceChildren(player);
  player.src = convertFileSrc(String(id), "gggmedia");
  // AppKit can move the movie to a separate fullscreen window. Its blur
  // notification can arrive before WebKit signals the presentation change.
  const pauseWhenInactive = () => {
    if (!(player instanceof HTMLVideoElement)) return player.pause();
    if (videoFullscreen(player)) return;
    clearTimeout(pauseTimer);
    pauseTimer = window.setTimeout(
      () => {
        if (!signal.aborted && !videoFullscreen(player)) player.pause();
      },
      mac ? 180 : 0
    );
  };
  window.addEventListener("focus", () => clearTimeout(pauseTimer), { signal });
  window.addEventListener("blur", pauseWhenInactive, { signal });
  document.addEventListener(
    "visibilitychange",
    () => {
      if (document.hidden) pauseWhenInactive();
      else clearTimeout(pauseTimer);
    },
    { signal }
  );
  signal.addEventListener("abort", dispose, { once: true });
}

function markdownPanes(readonly: boolean) {
  return `<div id="markdown-split" class="markdown-split">
    <section class="markdown-pane">
      <h3 id="markdown-source-label">${tr("Markdown 源码")}</h3>
      <textarea id="markdown-source" class="monospace" aria-labelledby="markdown-source-label"
        autocorrect="off" autocapitalize="off" autocomplete="off" spellcheck="false" ${readonly ? "readonly" : ""}></textarea>
    </section>
    <div id="markdown-grip" role="separator" tabindex="0" aria-orientation="vertical"
      aria-label="调整源码与预览宽度" aria-controls="markdown-source markdown-render" aria-valuenow="50"></div>
    <section class="markdown-pane">
      <h3 id="markdown-render-label">${tr("实时预览")}</h3>
      <article id="markdown-render" class="markdown-content" aria-labelledby="markdown-render-label" tabindex="0"></article>
    </section>
  </div>`;
}

async function showFile(view: Preview, detail: Detail, content: HTMLElement) {
  const { id, signal } = view;
  const path = Array.from(detail.text);
  const tail = path.splice(-Math.min(32, Math.ceil(path.length / 3))).join("");
  content.innerHTML = `<div class="file-info"><strong>${esc(detail.clip.preview)}</strong>
    <span class="file-path" title="${esc(detail.text)}" aria-label="${esc(detail.text)}" dir="ltr"><span>${esc(path.join(""))}</span><span>${esc(tail)}</span></span></div>
    <div class="preview-content" id="file-display"><span class="spinner" role="status" aria-label="正在读取文件"></span></div>
    <div class="preview-actions file-actions">${button("quick-look", "快速查看", undefined, "hidden")}
      ${button("preview-open", "打开原文件", undefined, "hidden")}${button("preview-reveal", mac ? "在 Finder 中显示" : "定位原文件")}
    </div><p id="file-error" class="hidden" role="alert"></p>`;
  const display = byId("file-display");
  const buttons = fileButtons(view);
  let shareEvents: AbortController | undefined;
  signal.addEventListener("abort", () => shareEvents?.abort(), { once: true });
  view.updateSharing = () => {
    shareEvents?.abort();
    dialog.querySelector(".preview-share")?.remove();
    if (!view.settings.sharing) return;
    shareEvents = new AbortController();
    const sharing = document.createElement("section");
    sharing.className = "preview-share";
    content.after(sharing);
    mountFileShare(sharing, detail, view.settings, view.toast, shareEvents.signal);
  };
  view.updateSharing();

  let file: FilePreview;
  try {
    file = await invoke<FilePreview>("file_preview", { id });
  } catch (error) {
    if (signal.aborted) return;
    display.innerHTML = `<p class="muted">${esc(tr(String(error)))}</p>`;
    buttons("unavailable");
    view.compact?.();
    return;
  }
  if (signal.aborted) return;
  display.dataset.kind = file.kind;
  buttons(file.kind);
  const excerpt = '<p class="muted file-excerpt">仅显示文件开头，预览为只读。</p>';
  if (file.kind === "text") {
    if (file.text) {
      // Setting textContent preserves a leading newline in a source file.
      display.innerHTML = '<pre tabindex="0" class="file-text"></pre>' + (file.truncated ? excerpt : "");
      display.firstElementChild!.textContent = file.text;
    } else {
      display.innerHTML = '<p class="muted">空文件</p>';
      view.compact?.();
    }
  } else if (file.kind === "markdown") {
    display.innerHTML = markdownPanes(!file.stamp) + (file.stamp ? "" : excerpt);
    if (file.stamp)
      content.querySelector(".file-actions")!.insertAdjacentHTML("beforeend", saveControls("保存到原文件"));
    else buttons("readonly");
    bindMarkdown(view, file);
  } else if (file.kind === "audio" || file.kind === "video") {
    playFile(view, display, file.kind, () => buttons("playback-error"));
  } else if (file.kind === "image") {
    const image = new Image();
    image.alt = detail.clip.preview;
    image.onerror = () => {
      if (signal.aborted) return;
      display.innerHTML = '<p class="muted">无法解码图片，可尝试打开原文件</p>';
      buttons("playback-error");
      view.compact?.();
    };
    display.innerHTML = '<div class="image-preview"></div>';
    display.firstElementChild!.append(image);
    image.src = `data:image/png;base64,${file.png}`;
  } else {
    display.replaceChildren();
    display.classList.add("hidden");
    view.compact?.();
  }
}

function bindTranslation(view: Preview, editor: HTMLTextAreaElement, id: string) {
  const control = byId<HTMLButtonElement>(id);
  const wrapper = document.createElement("span");
  wrapper.className = "translation-control";
  control.replaceWith(wrapper);
  wrapper.append(control);
  const engine = document.createElement("select");
  engine.id = id + "-engine";
  engine.setAttribute("aria-label", "选择翻译方式");
  engine.innerHTML = '<option hidden value=""></option>' + option("model", "大模型翻译") + option("system", "系统翻译");
  wrapper.append(engine);
  enhanceChoices(wrapper);
  const menu = byId<HTMLButtonElement>(engine.id + "-trigger");
  let system = false;
  const update = () => {
    const model = view.settings.model.enabled;
    const shown = !control.classList.contains("hidden") && (model || system);
    wrapper.classList.toggle("hidden", !shown);
    wrapper.classList.toggle("has-engine", model && system);
    menu.classList.toggle("hidden", !(model && system));
    menu.disabled = control.disabled = !/\p{L}/u.test(editor.value);
    control.title = model ? "大模型翻译" : "系统翻译";
  };
  view.updateTranslation = update;
  editor.addEventListener("input", update, { signal: view.signal });
  update();
  if (mac)
    void translationInfo("")
      .then((info) => {
        if (view.signal.aborted) return;
        system = info.system;
        update();
      })
      .catch(() => undefined);
  const run = async (useSystem: boolean) => {
    const text = editor.value;
    if (!/\p{L}/u.test(text)) return;
    view.closeTranslation?.();
    if (useSystem) {
      const { x, y, width, height } = control.getBoundingClientRect();
      await invoke("system_translate", { text, anchor: [x, y, width, height] });
      return;
    }
    const model = JSON.stringify(view.settings.model);
    const info = mac ? await translationInfo(text).catch(() => null) : null;
    if (view.signal.aborted || !view.settings.model.enabled || model !== JSON.stringify(view.settings.model)) return;
    translate(view, text, control, info?.source ?? "");
  };
  bind(view, id, () => run(!view.settings.model.enabled));
  engine.onchange = () => {
    const useSystem = engine.value === "system";
    engine.value = "";
    void run(useSystem).catch((error) => {
      if (!view.signal.aborted) view.toast(String(error), true);
    });
  };
}

function translate(view: Preview, text: string, anchor: HTMLElement, source: string) {
  if (new TextEncoder().encode(text).length > 12000)
    return view.toast("待翻译文本超过 12000 个 UTF-8 字节，请缩短后再试", true);
  const preferred = defaultTranslation(text, source);
  const panel = document.createElement("section");
  panel.className = "panel-popover translation";
  panel.setAttribute("role", "dialog");
  panel.setAttribute("aria-label", "翻译");
  panel.innerHTML = `<div class="panel-popover-body">
    <div class="preview-actions"><span class="model-name">${icon("sparkles")} ${esc(view.settings.model.model)}</span>
      <span class="spacer"></span>${iconButton("translation-close", "关闭翻译", "x")}</div>
    <div class="preview-actions">译为<select id="target-language" aria-label="译为">${languages.map(({ value, label }) => option(value, label, preferred)).join("")}</select></div>
    <p id="translation" aria-live="polite"></p>
    <div class="preview-actions">${button("translation-start", "重试", undefined, "hidden")}${button("translation-copy", "复制译文", "copy", "hidden")}</div>
    </div>`;
  dialog.append(panel);
  enhanceChoices(panel);
  const events = new AbortController();
  const { signal } = events;
  const close = () => {
    panel.remove();
    events.abort();
  };
  view.closeTranslation = close;
  view.signal.addEventListener("abort", close, { once: true, signal });
  document.addEventListener(
    "pointerdown",
    (event) => {
      if (!panel.contains(event.target as Node) && !(event.target as Element).closest(".choice-popover")) close();
    },
    { signal }
  );
  window.addEventListener("resize", close, { signal });
  document.addEventListener(
    "keydown",
    (event) => {
      if (event.key === "Escape" && !event.defaultPrevented && !event.isComposing) {
        event.preventDefault();
        close();
        anchor.focus();
      }
    },
    { signal }
  );
  bind(view, "translation-close", close);
  const select = byId<HTMLSelectElement>("target-language");
  const output = byId("translation");
  const retry = byId("translation-start");
  const copy = byId("translation-copy");
  let revision = 0;
  const start = async () => {
    const request = ++revision;
    retry.classList.add("hidden");
    copy.classList.add("hidden");
    output.textContent = "大模型正在翻译…";
    placePopover(panel, anchor);
    try {
      const result = await invoke<string>("model_translate", {
        text,
        language: select.value,
        model: view.settings.model,
      });
      if (signal.aborted || request !== revision) return;
      output.textContent = result;
      copy.classList.remove("hidden");
    } catch (error) {
      if (signal.aborted || request !== revision) return;
      output.textContent = String(error);
      retry.classList.remove("hidden");
    }
    placePopover(panel, anchor);
  };
  select.onchange = () => {
    localStorage.setItem("translation-language", select.value);
    void start();
  };
  bind(view, "translation-start", start);
  bind(view, "translation-copy", async () => {
    await invoke("copy_text", { text: output.textContent, capture: true });
    view.toast("已复制译文");
  });
  void start();
}

// Fit only short file previews. Preserve the user's width during playback and
// when the sharing section grows, and keep the top edge inside the work area.
let resizing = Promise.resolve();
// A decorated window can report the title bar as part of its native inner
// size. Measure once before changing that size. During a resize the WebView
// can still be reporting the previous viewport for a frame.
let viewportInset: number | undefined;
function configureSizing(item: Preview, markdown: boolean, file: boolean, reset: boolean) {
  let observer: ResizeObserver | undefined;
  let scheduled = 0;
  const { signal } = item;
  const body = dialog.querySelector<HTMLElement>(".dialog-body")!;
  const resize = (compact: boolean) => {
    resizing = resizing
      .then(async () => {
        if (signal.aborted) return;
        const [monitor, initialSize] = await Promise.all([
          currentMonitor().catch(() => null),
          viewportInset === undefined ? win.innerSize().catch(() => null) : null,
        ]);
        if (signal.aborted) return;
        const area = monitor?.workArea;
        const scale = monitor?.scaleFactor || devicePixelRatio;
        viewportInset ??= initialSize ? Math.max(0, Math.round(initialSize.height / scale) - innerHeight) : 0;
        const availableWidth = area ? area.size.width / scale : screen.availWidth;
        const availableHeight = area ? area.size.height / scale : screen.availHeight;
        const minimumWidth = Math.min(markdown ? 600 : 360, availableWidth - 32);
        const minimumHeight = Math.min((markdown ? 480 : file ? 185 : 280) + viewportInset, availableHeight - 56);
        if (!compact) await win.setMinSize(new LogicalSize(minimumWidth, minimumHeight));
        const width = compact || !reset ? window.innerWidth : markdown ? 1024 : 680;
        const currentHeight = innerHeight + viewportInset;
        const height = compact
          ? Math.ceil(Math.max(body.scrollHeight, body.getBoundingClientRect().height)) + viewportInset
          : reset
            ? markdown
              ? 740
              : 560
            : currentHeight;
        const w = Math.max(minimumWidth, Math.min(availableWidth - 32, width));
        const h = Math.max(minimumHeight, Math.min(availableHeight - 56, height));
        if (signal.aborted) return;
        if (Math.abs(innerWidth - w) > 1 || currentHeight !== Math.round(h)) {
          await win.setSize(new LogicalSize(Math.round(w), Math.round(h)));
        }
        if (!area || signal.aborted) return;
        const [position, size] = await Promise.all([win.outerPosition(), win.outerSize()]);
        const x = Math.max(area.position.x, Math.min(position.x, area.position.x + area.size.width - size.width));
        const y = Math.max(area.position.y, Math.min(position.y, area.position.y + area.size.height - size.height));
        if (!signal.aborted && (x !== position.x || y !== position.y))
          await win.setPosition(new PhysicalPosition(x, y));
      })
      .catch(() => undefined);
  };
  resize(false);
  item.compact = () => {
    if (signal.aborted || observer || markdown) return;
    body.classList.add("compact-file");
    observer = new ResizeObserver(() => {
      cancelAnimationFrame(scheduled);
      scheduled = requestAnimationFrame(() => resize(true));
    });
    observer.observe(body);
    signal.addEventListener(
      "abort",
      () => {
        observer?.disconnect();
        cancelAnimationFrame(scheduled);
      },
      { once: true }
    );
  };
}

export async function initializePreview(
  toast: Toast,
  sourceArt: (root: ParentNode) => void,
  cardDate: (time: number) => string
) {
  let view: Preview | undefined;
  let active = new AbortController();
  let revision = 0;
  let confirming = false;
  let wide: boolean | undefined;

  async function leave() {
    if (confirming) return false;
    confirming = true;
    try {
      return await canLeave(view);
    } finally {
      confirming = false;
    }
  }

  async function show(id: number) {
    if (!id || confirming) return;
    const request = ++revision;
    if (view?.id === id) {
      if (await invoke<boolean>("take_custom_share", { id })) {
        if (request === revision) selectCustomDuration(view);
        return;
      }
      if (view.dirty || view.saving || request !== revision) return;
    }
    // Resolve before discarding the current view. A deleted target or a slow
    // lookup must not tear down a newer preview or any unsaved editor.
    const [detail, snapshot] = await Promise.all([invoke<Detail>("detail", { id }), invoke<Snapshot>("snapshot")]);
    if (request !== revision || !(await leave()) || request !== revision) return;
    if (view?.dirty) setDirty(view, false);
    active.abort();
    active = new AbortController();
    const { signal } = active;
    const item = (view = { id, signal, settings: snapshot.settings, dirty: false, saving: false, toast });
    const { clip } = detail;
    const type = kinds[clip.kind];
    const md = clip.kind === "file" && /\.(markdown|md)$/i.test(detail.text);
    const title = clip.title || tr(clip.kind === "image" ? "图片预览" : "片段预览");
    void win.setTitle(title).catch(() => undefined);
    const resetSize = wide !== md || !!dialog.querySelector(".compact-file");
    wide = md;
    dialog.innerHTML = `<div class="dialog-body">
      <header class="preview-label"><span class="preview-kind">${icon(type.icon)}</span>
      <strong>${tr(type.name)}</strong><span class="spacer"></span>
      <span id="preview-source">${clip.source ? `<span class="source-app" data-source-image="${esc(clip.source)}" data-source-id="${esc(clip.sourceId)}" title="${esc(clip.source)}" aria-label="${esc(clip.source)}">${icon("app")}</span>` : ""}</span>
      <time>${cardDate(clip.capturedAt)}</time></header>
      <div id="preview-content" class="preview-content"><span class="spinner" role="status" aria-label="正在读取片段"></span></div>
      ${detail.summary ? `<section class="preview-summary"><strong>${icon("sparkles")} AI 描述</strong><p>${esc(detail.summary)}</p></section>` : ""}
      </div><div id="dialog-toast" class="toast dialog-toast hidden" role="status"></div>`;
    if (!dialog.open) dialog.show();
    dialog.tabIndex = -1;
    dialog.focus({ preventScroll: true });
    sourceArt(dialog);
    configureSizing(item, md, clip.kind === "file", resetSize);
    const content = byId("preview-content");
    try {
      if (clip.kind === "file") {
        const file = showFile(item, detail, content);
        void invoke<boolean>("take_custom_share", { id })
          .then((custom) => {
            if (custom && !signal.aborted) selectCustomDuration(item);
          })
          .catch(report);
        await file;
      } else if (clip.kind === "image") await showImage(item, detail, content);
      else showText(item, detail, content, snapshot.appendId);
    } catch (error) {
      if (!signal.aborted) content.textContent = String(error);
    }
  }

  const report = (error: unknown) => toast(String(error), true);
  await win.onCloseRequested(async (event) => {
    if (!(await leave())) {
      event.preventDefault();
      return;
    }
    active.abort();
  });
  await listen<string>(
    "system-translation-copy",
    ({ payload }) => {
      void invoke("copy_text", { text: payload, capture: true })
        .then(() => toast("已复制译文"))
        .catch(report);
    },
    { target: { kind: "WebviewWindow", label: "preview" } }
  );
  await listen("preview-quit", () => {
    void leave()
      .then((ok) => {
        if (ok) return invoke("quit_after_preview");
      })
      .catch(report);
  });
  await listen<Settings>("settings-changed", ({ payload }) => {
    if (!view) return;
    const old = view.settings;
    view.settings = payload;
    if (!payload.model.enabled) dialog.querySelector(".preview-summary")?.remove();
    if (JSON.stringify(old.model) !== JSON.stringify(payload.model)) {
      view.closeTranslation?.();
      view.updateTranslation?.();
    }
    if (
      old.sharing !== payload.sharing ||
      old.shareQr !== payload.shareQr ||
      old.shareMinutes !== payload.shareMinutes ||
      old.shareCopy !== payload.shareCopy ||
      old.shareExternal !== payload.shareExternal
    ) {
      view.updateSharing?.();
    }
  });
  await listen("history-changed", () => {
    const current = view;
    if (current?.updateAppend) {
      void invoke<Snapshot>("snapshot")
        .then((state) => {
          if (!current.signal.aborted) current.updateAppend?.(state.appendId);
        })
        .catch(report);
    }
  });
  await listen<number>("preview-item", ({ payload }) => void show(payload).catch(report));
  window.addEventListener("keydown", (event) => {
    if (event.isComposing || event.defaultPrevented || event.keyCode === 229) return;
    const target = event.target as HTMLElement;
    const video = dialog.querySelector<HTMLVideoElement>("#file-display video");
    if (video && videoFullscreen(video)) return;
    const plainSpace =
      event.key === " " &&
      !event.shiftKey &&
      !event.ctrlKey &&
      !event.metaKey &&
      !event.altKey &&
      !target.closest("input,textarea,select,button,[contenteditable],video,audio,.panel-popover");
    if (
      (event.key === "Escape" && !event.ctrlKey && !event.metaKey && !event.altKey && !event.shiftKey) ||
      plainSpace
    ) {
      event.preventDefault();
      if (!event.repeat) void invoke("close_auxiliary").catch(report);
    } else if ((mac ? event.metaKey : event.ctrlKey) && event.key.toLowerCase() === "s") {
      event.preventDefault();
      byId<HTMLButtonElement>("preview-save")?.click();
    }
  });
  const initial = await invoke<number>("pending_preview");
  if (!revision) await show(initial);
}

import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { cardBody, cardLabel, prepareCard, updateCardTimes } from "./cards";
import { cardPreview, countBadge } from "./drag-card";
import { unwatchFileCard } from "./file-cards";
import { chinese, tr } from "./i18n";
import type { Clip, Settings } from "./types";
import { byId } from "./ui";
import "./desktop-pin.css";

const mac = /Mac/.test(navigator.userAgent);
type PinView = { clip: Clip; settings: Settings };
type Press = {
  button: number;
  x: number;
  y: number;
  offsetX: number;
  offsetY: number;
  toggle: boolean;
  ids?: number[];
};
const multiClick = (e: MouseEvent) => (mac ? e.metaKey : e.ctrlKey);
const plainMiddle = (e: MouseEvent) => e.button === 1 && !e.altKey && !e.ctrlKey && !e.shiftKey && !e.metaKey;
const moved = (e: MouseEvent, start: Press) => Math.hypot(e.screenX - start.x, e.screenY - start.y) >= 5;

export async function initializeDesktopPin() {
  const win = getCurrentWebviewWindow();
  const root = byId("app");
  root.innerHTML = `<article id="pin-paste" role="button" class="card" aria-disabled="true"></article>
    <div id="pin-status" role="status" hidden></div>`;
  const card = byId("pin-paste");
  const status = byId("pin-status");
  let firstClick = false;
  let clearedOnClick = false;
  let view: PinView | undefined;
  let shareCaption: ((path: string) => string) | undefined;
  let sharing = false;
  let revision = 0;
  let timer = 0;
  let busy = false;
  let down: Press | undefined;
  let exporting: Press | undefined;
  let selected: number[] = [];
  let selectionRevision = 0;
  let rendered = "";

  function notify(message: string, error = false) {
    window.clearTimeout(timer);
    status.classList.toggle("error", error);
    status.textContent = tr(message);
    status.hidden = false;
    timer = window.setTimeout(() => (status.hidden = true), error ? 3800 : 1400);
  }

  function group() {
    return view && selected.length > 1 && selected.includes(view.clip.id) ? [...selected] : undefined;
  }

  function markSelection() {
    if (!view) return;
    const { clip, settings } = view;
    const position = selected.indexOf(clip.id) + 1;
    const multiple = position > 0 && selected.length > 1;
    card.classList.toggle("selected", position > 0);
    card.setAttribute("aria-pressed", String(position > 0));
    let order = card.querySelector<HTMLElement>(".selection-order");
    if (position) {
      if (!order) {
        order = document.createElement("span");
        order.className = "selection-order";
        card.querySelector(".card-head")!.prepend(order);
      }
      order.textContent = String(position);
      card.setAttribute("aria-description", chinese ? `已选，第 ${position} 条` : `Selected, item ${position}`);
    } else {
      order?.remove();
      card.removeAttribute("aria-description");
    }
    const action = tr(selected.length ? "单击取消多选" : settings.desktopDoubleClick ? "双击粘贴" : "单击粘贴");
    const key = mac ? "⌘" : "Ctrl";
    const drag = multiple
      ? chinese
        ? `，拖动可合并 ${selected.length} 张卡片`
        : `, drag to combine ${selected.length} selected cards`
      : chinese
        ? "，拖动移位"
        : ", drag to move";
    card.title =
      action +
      drag +
      (chinese
        ? `，${key} + 单击多选，右键操作，中键回收`
        : `, ${key}+click to select, right-click for actions, middle-click to dismiss`);
    card.ariaLabel = cardLabel(clip) + " · " + card.title;
  }

  function updateSelection(ids: number[]) {
    if (selected.length === ids.length && selected.every((id, i) => id === ids[i])) return;
    selected = ids;
    firstClick = false;
    if (!down?.toggle) down = undefined;
    markSelection();
  }

  async function changeSelection(action: "toggle" | "clear" | "get") {
    const request = ++selectionRevision;
    try {
      const ids = await invoke<number[]>("desktop_pin_selection", { action });
      // A broadcast from another pin may already contain a more recent click.
      if (request === selectionRevision) updateSelection(ids);
    } catch (err) {
      notify(String(err), true);
    }
  }

  function render() {
    if (!view) return;
    const { clip, settings } = view;
    card.className = `card ${clip.kind} ${clip.current && settings.cardCurrent ? "current" : ""}`;
    const content = cardBody(clip, settings, true, shareCaption);
    if (rendered !== content) {
      prepareCard(card, content);
      rendered = content;
    }
    markSelection();
    updateCardTimes(card);
    if (clip.filePath && settings.sharing && !sharing) {
      sharing = true;
      void import("./sharing").then((module) => {
        shareCaption = module.shareCaption;
        return module.startShareMonitor(render);
      });
    }
  }

  async function refresh() {
    const request = ++revision;
    firstClick = false;
    down = undefined;
    card.ariaDisabled = "true";
    try {
      const next = await invoke<PinView>("desktop_pin_view");
      if (request !== revision) return;
      view = next;
      render();
      card.ariaDisabled = "false";
    } catch {
      if (request !== revision) return;
      unwatchFileCard(card);
      view = undefined;
      rendered = "";
      card.textContent = chinese ? "片段已移除或暂时无法读取" : "This item is no longer available.";
    }
  }

  async function dragSelection(start: Press, id: number, ids: number[]) {
    exporting = start;
    try {
      const preview = await cardPreview(card, start.offsetX, start.offsetY, ids.length, countBadge(ids.length));
      if (exporting !== start) return;
      const onReady = new Channel<void>(() => {
        if (exporting === start) card.classList.add("exporting");
      });
      await invoke("start_drag", { id, ids, preview, onReady });
    } catch (err) {
      if (exporting === start) notify(String(err), true);
    } finally {
      if (exporting === start) {
        exporting = undefined;
        card.classList.remove("exporting");
      }
    }
  }

  // Keep the original grip and selection even if another window updates
  // while we are rendering the system drag image.
  function press(e: MouseEvent) {
    exporting = undefined;
    card.classList.remove("exporting");
    down = undefined;
    if (mac && e.ctrlKey && e.button === 0) {
      firstClick = false;
      return;
    }
    if (e.button !== 0 || multiClick(e)) firstClick = false;
    if (e.button !== 0 && e.button !== 1) return;
    e.preventDefault();
    if (e.button === 1 && !plainMiddle(e)) return;
    const rect = card.getBoundingClientRect();
    down = {
      button: e.button,
      x: e.screenX,
      y: e.screenY,
      offsetX: Math.max(0, Math.min(rect.width, e.clientX - rect.left)),
      offsetY: Math.max(0, Math.min(rect.height, e.clientY - rect.top)),
      toggle: multiClick(e),
      ids: group(),
    };
  }
  card.ondragstart = () => false;
  card.onmousedown = press;
  card.onpointermove = (event) => {
    // After a native drag AppKit can consume mouseUp. WebKit may then
    // deliver the next physical press as pointermove with button 0.
    if (mac && !down && event.pointerType === "mouse" && event.button === 0 && event.buttons === 1) press(event);
  };
  window.addEventListener("mousemove", (e) => {
    if (!down || !moved(e, down)) return;
    firstClick = false;
    const start = down;
    down = undefined;
    if (start.button !== 0 || !(e.buttons & 1)) return;
    if (start.ids) {
      if (!busy && view && card.ariaDisabled === "false") void dragSelection(start, view.clip.id, start.ids);
    } else if (!mac && !start.toggle) {
      // AppKit moves individual windows in DesktopPin.swift.
      void win.startDragging().catch((err) => notify(String(err), true));
    }
  });
  window.addEventListener("mouseup", (e) => {
    if (!down) return;
    if (down.button !== e.button || moved(e, down)) {
      firstClick = false;
      down = undefined;
      return;
    }
    if (e.button === 1) {
      down = undefined;
      e.preventDefault();
      if (plainMiddle(e) && card.contains(e.target as Node))
        void invoke("close_desktop_pin").catch((err) => notify(String(err), true));
    }
  });
  window.addEventListener("blur", () => {
    firstClick = false;
    down = undefined;
  });
  card.addEventListener("auxclick", (e) => e.preventDefault());
  let opening = false;
  card.oncontextmenu = async (event) => {
    event.preventDefault();
    event.stopPropagation();
    firstClick = false;
    down = undefined;
    if (busy || opening || !view || card.ariaDisabled !== "false") return;
    opening = true;
    const ids = group();
    try {
      const { showPinMenu } = await import("./desktop-menu");
      if (view)
        await showPinMenu(event, view, () => paste(ids), notify, ids && { ids, clear: () => changeSelection("clear") });
    } catch (err) {
      notify(String(err), true);
    } finally {
      opening = false;
    }
  };
  card.onclick = (event) => {
    const start = down;
    down = undefined;
    if (busy || opening || card.ariaDisabled !== "false" || event.button !== 0 || (mac && event.ctrlKey)) return;
    if (event.detail && (!start || start.button !== 0 || moved(event, start))) return;
    if (start?.toggle || multiClick(event)) {
      firstClick = false;
      void changeSelection("toggle");
      return;
    }
    // All pins share the selection, including pins outside the group. Wait
    // for a real click so a drag can still use the group captured at press.
    if (selected.length) {
      firstClick = false;
      clearedOnClick = true;
      void changeSelection("clear");
      return;
    }
    // The clear broadcast can arrive between the two clicks of a double-click.
    if (clearedOnClick && event.detail > 1) return;
    clearedOnClick = false;
    // Use the OS double-click interval. Both clicks must be valid on this
    // card. A drag, focus change or refresh cancels the first click.
    if (view?.settings.desktopDoubleClick && event.detail) {
      const paste = firstClick && event.detail === 2;
      firstClick = event.detail === 1;
      if (!paste) return;
    }
    void paste();
  };

  async function paste(ids?: number[]) {
    if (busy || card.ariaDisabled !== "false") return;
    busy = true;
    try {
      notify(ids ? await invoke<string>("paste_selection", { ids }) : await invoke<string>("paste_desktop_pin"));
    } catch (err) {
      notify(String(err), true);
    } finally {
      busy = false;
    }
  }

  const stops = await Promise.all([
    win.listen("desktop-pin-refresh", refresh),
    win.listen<number[]>("desktop-pin-selection", ({ payload }) => {
      selectionRevision++;
      updateSelection(payload);
    }),
    listen("settings-changed", refresh),
  ]);
  const clock = window.setInterval(() => updateCardTimes(card), 30_000);
  window.addEventListener(
    "pagehide",
    () => {
      revision++;
      selectionRevision++;
      exporting = undefined;
      window.clearTimeout(timer);
      window.clearInterval(clock);
      unwatchFileCard(card);
      stops.forEach((stop) => stop());
    },
    { once: true }
  );
  await Promise.all([refresh(), changeSelection("get")]);
}

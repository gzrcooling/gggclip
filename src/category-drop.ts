import { Channel, invoke } from "@tauri-apps/api/core";
import { getCurrentWindow, type DragDropEvent } from "@tauri-apps/api/window";
import { placePopover } from "./choice";
import { chinese } from "./i18n";
import { byId, esc, icon } from "./ui";
import { badgeInset, cardPreview, countBadge, reserveBadge, stackOffsets } from "./drag-card";
import type { Category, Clip } from "./types";
import "./category-drop.css";

const windows = /Windows/.test(navigator.userAgent);
const mac = /Mac/.test(navigator.userAgent);

type Grip = { card: HTMLElement; x: number; y: number; pointerId: number; offsetX: number; offsetY: number };

function grip(card: HTMLElement, event: MouseEvent, pointerId: number): Grip {
  const rect = card.getBoundingClientRect();
  return {
    card,
    pointerId,
    x: event.clientX,
    y: event.clientY,
    offsetX: Math.max(0, Math.min(rect.width, event.clientX - rect.left)),
    offsetY: Math.max(0, Math.min(rect.height, event.clientY - rect.top)),
  };
}

// Lift the actual rendered card, including its loaded media, badges and
// footer. The grid retains its slot, so the drop targets cannot move.
function duplicateCard(source: HTMLElement) {
  const copy = source.cloneNode(true) as HTMLElement;
  copy.removeAttribute("id");
  copy.removeAttribute("data-clip");
  copy.removeAttribute("tabindex");
  copy.setAttribute("aria-hidden", "true");
  copy.inert = true;
  copy.draggable = false;
  copy.classList.remove("drag-source");
  // cloneNode copies a canvas element without its bitmap (video posters).
  const posters = copy.querySelectorAll("canvas");
  source.querySelectorAll("canvas").forEach((original, i) => {
    posters[i].getContext("2d")?.drawImage(original, 0, 0);
  });
  return copy;
}

function lift(start: Grip, count: number) {
  const source = start.card;
  const rect = source.getBoundingClientRect();
  const copy = duplicateCard(source);
  copy.classList.add("drag-card");
  const badge = countBadge(count);
  if (badge) reserveBadge(copy, badge);
  const inset = badge ? badgeInset : 0;

  // Follow the pointer at full speed. The entire pile shares one grab point
  // and category scale. Only the cards behind the one grabbed fly into place.
  const layer = document.createElement("div");
  layer.className = "drag-layer";
  const pile = document.createElement("div");
  pile.className = "drag-grip";
  pile.style.transform = `translate3d(${-start.offsetX}px,${-start.offsetY}px,0) scale(1)`;
  pile.style.width = `${rect.width}px`;
  pile.style.height = `${rect.height}px`;
  const offsets = stackOffsets(count);
  const extra = offsets[0] ?? 0;
  const animations: Animation[] = [];
  layer.append(pile);
  document.body.append(layer);
  if (offsets.length) {
    const others = [...document.querySelectorAll<HTMLElement>(".cards .card.selected")]
      .filter((card) => card !== source)
      .map((card) => ({ card, from: card.getBoundingClientRect() }))
      .filter(({ from }) => from.bottom > 0 && from.top < innerHeight)
      .sort((a, b) => Math.abs(b.from.top - rect.top) - Math.abs(a.from.top - rect.top));
    const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;
    for (const [index, offset] of offsets.entries()) {
      const original = others[index];
      const sheet = original ? duplicateCard(original.card) : document.createElement("div");
      sheet.className = "card drag-sheet";
      sheet.style.transform = `translate3d(${offset}px,${offset}px,0)`;
      pile.append(sheet);
      if (reduce) continue;
      const x = original ? original.from.left - rect.left : offset * 3;
      const y = original ? original.from.top - rect.top : offset * 3;
      animations.push(
        sheet.animate(
          [
            { transform: `translate3d(${x}px,${y}px,0) scale(.98)`, opacity: 0.65 },
            { transform: `translate3d(${offset + 3}px,${offset + 3}px,0)`, opacity: 1, offset: 0.8 },
            { transform: sheet.style.transform, opacity: 1 },
          ],
          { duration: 200 + index * 32, easing: "cubic-bezier(.22,.72,.25,1)", fill: "both" }
        )
      );
    }
  }
  pile.append(copy);
  if (badge) pile.append(badge);
  // Crossing the header on the way out is not a filing gesture.
  // Only a short hover over a real destination changes the scale.
  let compact = false;
  let hover = 0;
  let last: [number, number, DOMRect, DOMRect?];
  const draw = (x: number, y: number, bar: DOMRect, menu?: DOMRect) => {
    // Keep the full-size card below the targets even when grabbed near
    // its bottom. Across the toolbar and at the sides smoothly return to
    // the original grab point before handing the card off to the OS.
    const below = bar.bottom + 8 + inset + start.offsetY;
    const weight = Math.max(0, Math.min(1, y / Math.max(1, bar.top), x / 16, (innerWidth - x) / 16));
    const overlap = Math.max(0, below - Math.max(y, bar.top));
    const anchorY = y + weight * overlap;
    const left = x - start.offsetX;
    const visibleLeft = Math.max(8 + inset, Math.min(innerWidth - rect.width - extra - 8, left));
    const anchorX = x + weight * Math.min(1, overlap / 16) * (visibleLeft - left);
    layer.style.transform = `translate3d(${anchorX}px,${anchorY}px,0)`;
    let scale = 1;
    let dx = -start.offsetX;
    let dy = -start.offsetY;
    if (compact) {
      // Leave the whole row visible. In the overflow list keep the card
      // alongside the choices, including in a single-column 360px panel.
      const space = menu ? menu.left - 20 : 150;
      scale = Math.min(0.5, Math.max(1, space) / (rect.width + extra + inset));
      const w = (rect.width + extra + inset) * scale;
      const h = (rect.height + extra + inset) * scale;
      const left = menu ? menu.left - w - 10 : x - w / 2;
      const top = menu ? y - h / 2 : y + 14;
      dx = Math.max(8, Math.min(innerWidth - w - 8, left)) + inset * scale - anchorX;
      dy = Math.max(bar.bottom + 8, Math.min(innerHeight - h - 8, top)) + inset * scale - anchorY;
    }
    copy.classList.toggle("compact", compact);
    pile.style.transform = `translate3d(${dx}px,${dy}px,0) scale(${scale})`;
  };
  const move = (x: number, y: number, bar: DOMRect, overCategory: boolean, menu?: DOMRect) => {
    last = [x, y, bar, menu];
    if (!overCategory && !menu) {
      clearTimeout(hover);
      hover = 0;
      compact = false;
    } else if (!compact && !hover) {
      hover = window.setTimeout(() => {
        compact = true;
        draw(...last);
      }, 85);
    }
    draw(...last);
  };
  function remove() {
    clearTimeout(hover);
    for (const animation of animations) animation.cancel();
    layer.remove();
  }
  function exit(x: number, y: number) {
    for (const animation of animations) animation.finish();
    pile.style.transition = "none";
    move(x, y, rect, false);
  }
  return { move, exit, remove, badge };
}

let noticeRequest = 0;
let clearNotice = () => {};
function dismissNotice() {
  noticeRequest++;
  clearNotice();
}
function confirmSave(category: Category, inserted: number, total: number) {
  clearNotice();
  const anchor = document.querySelector<HTMLElement>(`[data-scope="${category.id}"]`) ?? byId("category-more-trigger");
  if (!anchor) return;
  const notice = document.createElement("div");
  notice.className = "panel-popover category-notice";
  notice.setAttribute("role", "status");
  const title = document.createElement("span");
  title.dataset.userContent = "";
  const name = category.name;
  if (total === 1) {
    title.textContent = chinese
      ? inserted
        ? `已保存到「${name}」`
        : `「${name}」中已有此片段`
      : inserted
        ? `Saved to “${name}”`
        : `Already in “${name}”`;
  } else {
    const skipped = total - inserted;
    title.textContent = chinese
      ? `「${name}」新增 ${inserted} 条` + (skipped ? `，已存在 ${skipped} 条` : "")
      : `${inserted} added to “${name}”` + (skipped ? `, ${skipped} already saved` : "");
  }
  notice.innerHTML = icon(inserted ? "check" : "folder");
  notice.append(title);
  if (inserted) anchor.classList.add("category-saved");
  document.body.append(notice);
  placePopover(notice, anchor);
  const timer = window.setTimeout(() => clearNotice(), 1700);
  clearNotice = () => {
    window.clearTimeout(timer);
    anchor.classList.remove("category-saved");
    notice.remove();
    clearNotice = () => {};
  };
}

// Called from both the context menu and a drop. A category copy does not
// change the list we dragged from. Leave its scroll offset and selection alone.
export async function saveToCategory(selection: number | number[], category: Category) {
  const ticket = ++noticeRequest;
  const ids = Array.isArray(selection) ? selection : [selection];
  const inserted = ids.length > 1
    ? await invoke<number>("selection_action", { ids, action: "category", category: category.id })
    : Number((await invoke<number | null>("clip_action", {
        id: ids[0], action: "category", category: category.id,
      })) !== null);
  if (ticket === noticeRequest) confirmSave(category, inserted, ids.length);
}

interface Drag {
  clip: Clip;
  selection?: { ids: number[] };
  card: HTMLElement;
  mode: "local" | "native";
  scrollTop: number;
  floating?: ReturnType<typeof lift>;
  preview: ReturnType<typeof cardPreview>;
  ending?: number;
}

interface Options {
  current: (id: number) => Clip | undefined;
  selection: (id: number) => Drag["selection"];
  categories: () => Category[];
  report: (message: string, error?: boolean) => void;
}

// A drag that crosses the window boundary can return through the native
// receiver. Only the original gesture can commit a category copy.
export function bindCategoryDrop(cards: HTMLElement, options: Options) {
  const rail = byId("categories");
  const history = byId("history");
  let active: Drag | undefined;
  let press: Grip | undefined;
  let suppressClick = false;
  function release() {
    const grip = press;
    press = undefined;
    if (grip?.card.hasPointerCapture(grip.pointerId)) grip.card.releasePointerCapture(grip.pointerId);
  }

  let target: HTMLElement | undefined;
  let popup: HTMLElement | undefined;
  let scrollTimer = 0;
  let scrollDirection = 0;
  const report = (error: unknown) => options.report(String(error), true);

  function highlight(next?: HTMLElement) {
    if (target === next) return;
    target?.classList.remove("drag-target");
    target = next;
    target?.classList.add("drag-target");
  }

  function hideMore() {
    if (!popup) return;
    window.clearInterval(scrollTimer);
    scrollDirection = 0;
    popup.remove();
    popup = undefined;
    byId("category-more-trigger")?.classList.remove("drag-open");
  }

  function showMore(trigger: HTMLElement) {
    if (popup) return;
    const choices = byId<HTMLSelectElement>("category-more");
    const list = document.createElement("div");
    list.className = "panel-popover-body choice-list";
    for (const choice of choices.options) {
      if (!choice.value) continue;
      const row = document.createElement("div");
      row.className = "choice-option";
      row.dataset.category = choice.value;
      row.innerHTML = icon(choice.dataset.icon ?? "folder") + `<span data-user-content>${esc(choice.label)}</span>`;
      list.append(row);
    }
    popup = document.createElement("div");
    popup.className = "panel-popover choice-popover category-drop-menu";
    popup.append(list);
    document.body.append(popup);
    trigger.classList.add("drag-open");
    placePopover(popup, trigger);
  }

  // Scrolling by the edges works even if the host stops dispatching dragover
  // while the cursor is stationary. Never commit an item that scrolled away.
  function scrollAtEdge(x: number, y: number) {
    const list = popup?.firstElementChild as HTMLElement | undefined;
    const rect = list?.getBoundingClientRect();
    const direction =
      rect && x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom
        ? y < rect.top + 15
          ? -1
          : y > rect.bottom - 15
            ? 1
            : 0
        : 0;
    if (direction === scrollDirection) return;
    window.clearInterval(scrollTimer);
    scrollDirection = direction;
    if (direction && list) {
      scrollTimer = window.setInterval(() => {
        const before = list.scrollTop;
        list.scrollTop += direction * 5;
        if (before === list.scrollTop) window.clearInterval(scrollTimer);
        else highlight(hit(x, y));
      }, 24);
    }
  }

  function hit(x: number, y: number) {
    const node = document.elementFromPoint(x, y);
    if (!node) return;
    let item = node.closest<HTMLElement>("[data-category], #category-more-trigger");
    // Count the narrow gutter and vertical padding as part of the tab.
    if (!item && node === rail) {
      item =
        Array.from(rail.querySelectorAll<HTMLElement>(".nav-row, #category-more-trigger")).find((el) => {
          const rect = el.getBoundingClientRect();
          return x >= rect.left - 2 && x < rect.right + 2;
        }) ?? null;
    }
    if (!item) return;
    if (item.id === "category-more-trigger") {
      showMore(item);
      return;
    }
    const id = Number(item.dataset.category);
    if (id > 0 && (active?.selection || id !== active?.clip.category)) return item;
  }

  function point(x: number, y: number) {
    const item = hit(x, y);
    if (popup) {
      const rect = popup.getBoundingClientRect();
      // Bridge the small space between More and the popover tip.
      if (
        item?.closest(".nav-row") ||
        x < rect.left - 6 ||
        x > rect.right + 6 ||
        y > rect.bottom + 6 ||
        y < rail.getBoundingClientRect().top
      )
        hideMore();
    }
    active?.floating?.move(x, y, rail.getBoundingClientRect(), !!item, popup?.getBoundingClientRect());
    scrollAtEdge(x, y);
    highlight(item);
    return item;
  }

  function leave() {
    highlight();
    hideMore();
  }

  function finish() {
    if (active) {
      clearTimeout(active.ending);
      active.floating?.remove();
      active.card.classList.remove("drag-source");
      rail.classList.remove("filing");
      history.classList.remove("filing", "drag-multiple");
      cards.style.removeProperty("width");
      active = undefined;
    }
    leave();
  }

  function drop(item?: HTMLElement) {
    const clip = active?.clip;
    const ids = active?.selection?.ids;
    const category = options.categories().find((c) => c.id === Number(item?.dataset.category));
    finish();
    if (
      !clip ||
      !category ||
      !category.id ||
      (!ids && category.id === clip.category) ||
      options.current(clip.id)?.category !== clip.category
    )
      return;
    void saveToCategory(ids ?? clip.id, category).catch(report);
  }

  function endSoon(session: Drag) {
    // Native completion can precede Tauri's drop
    // callback. Keep this specific gesture available for one last delivery.
    if (active !== session || session.ending !== undefined) return;
    session.ending = window.setTimeout(() => {
      if (active === session) finish();
    }, 150);
  }

  function nativeEvent(payload: DragDropEvent) {
    if (active?.mode === "local") return;
    if (!active) {
      if (payload.type === "drop" && payload.paths.length) {
        void invoke<number>("dropped_files", { paths: payload.paths })
          .then((count) => {
            if (count) options.report(`已添加 ${count} 个文件`);
          })
          .catch(report);
      }
      return;
    }
    if (payload.type === "leave") return leave();
    // Wry 0.58 returns AppKit points and GTK widget coordinates. Only
    // WebView2 uses ScreenToClient physical pixels, despite Tauri's type.
    const scale = windows ? devicePixelRatio : 1;
    const item = point(payload.position.x / scale, payload.position.y / scale);
    if (payload.type === "drop") drop(item);
  }

  function handOff(session: Drag, x: number, y: number) {
    session.mode = "native";
    session.floating?.exit(x, y);
    leave();
    release();
    // Let the portion still inside the window remain visible until the
    // OS actually takes over. Completion may come after a newer press.
    const clear = () => {
      session.floating?.remove();
      session.floating = undefined;
    };
    void session.preview
      .then((preview) => {
        if (active !== session) return;
        const onReady = new Channel<void>(clear);
        return invoke<boolean>("start_drag", { id: session.clip.id, ids: session.selection?.ids, preview, onReady });
      })
      .then(() => {
        clear();
        endSoon(session);
      })
      .catch((error) => {
        if (active !== session) return;
        finish();
        report(error);
      });
  }

  // WebKit can start a native selection (and edge scrolling) on mousedown,
  // before the pointer has crossed the threshold for a card drag.
  cards.addEventListener("mousedown", (event) => {
    if (press && event.button === 0) event.preventDefault();
  });
  cards.ondragstart = (event) => event.preventDefault();
  document.addEventListener("selectstart", (event) => {
    if (press || active) event.preventDefault();
  });
  history.addEventListener(
    "scroll",
    () => {
      if (active && history.scrollTop !== active.scrollTop) history.scrollTop = active.scrollTop;
    },
    true
  );
  function resetGesture() {
    suppressClick = false;
    release();
    dismissNotice();
    if (active) finish();
  }
  document.addEventListener("pointerdown", resetGesture, true);
  function pressCard(event: PointerEvent) {
    if (event.button !== 0 || !event.isPrimary || event.pointerType === "touch" || (event.ctrlKey && mac)) return;
    const card = (event.target as Element).closest<HTMLElement>("[data-clip]");
    if (!card) return;
    const clip = options.current(Number(card.dataset.clip));
    if (!clip) return;
    press = grip(card, event, event.pointerId);

    // Keep receiving the final up even when the pointer crosses the toolbar.
    // Some WebViews do not expose capture until the first move.
    try {
      card.setPointerCapture(event.pointerId);
    } catch {
      /* window listeners below still apply */
    }
  }
  cards.onpointerdown = pressCard;
  // AppKit consumes mouseUp on a system drag. WebKit can then report
  // the NEXT button press as pointermove(button=0) instead of pointerdown.
  // Ordinary motion with the button held has button=-1 and cannot rearm.
  cards.onpointermove = (event) => {
    if (mac && !press && event.pointerType === "mouse" && event.button === 0 && event.buttons === 1) {
      resetGesture();
      pressCard(event);
    }
  };
  window.addEventListener("pointermove", (event) => {
    const start = press;
    if (!start || event.pointerId !== start.pointerId) return;
    if (!(event.buttons & 1)) return cancelPress();
    if (!active) {
      if (Math.hypot(event.clientX - start.x, event.clientY - start.y) < 4) return;
      const clip = options.current(Number(start.card.dataset.clip));
      if (!clip || !start.card.isConnected) return cancelPress();
      suppressClick = true;
      dismissNotice();
      rail.classList.add("filing");
      const selection = options.selection(clip.id);
      const count = selection?.ids.length ?? 1;
      const floating = lift(start, count);
      // Rasterize once while moving inside, before the edge crossing.
      const preview = cardPreview(start.card, start.offsetX, start.offsetY, count, floating.badge);
      // A local drop needs no bitmap. Only report errors on export.
      void preview.catch(() => {});
      active = { clip, selection, card: start.card, mode: "local", scrollTop: history.scrollTop, floating, preview };
      history.classList.toggle("drag-multiple", !!selection);
      start.card.classList.add("drag-source");
      // Removing a classic scrollbar must not change column widths.
      cards.style.width = `${cards.getBoundingClientRect().width}px`;
      history.classList.add("filing");
    }
    if (active?.mode !== "local" || !active.floating) return;
    event.preventDefault();
    const { clientX: x, clientY: y } = event;
    if (x < 0 || y < 0 || x >= innerWidth || y >= innerHeight) return handOff(active, x, y);
    point(x, y);
  });
  window.addEventListener(
    "pointerup",
    (event) => {
      if (press?.pointerId !== event.pointerId) return;
      release();
      if (active?.mode !== "local") return;
      event.preventDefault();
      drop(hit(event.clientX, event.clientY));
    },
    true
  );
  function cancelPress(event?: PointerEvent) {
    if (!press || (event && event.pointerId !== press.pointerId)) return;
    release();
    if (active?.mode === "local") finish();
  }
  window.addEventListener("pointercancel", cancelPress);
  window.addEventListener("lostpointercapture", (event) => {
    if (event.target === press?.card && !press.card.hasPointerCapture(event.pointerId) && !(event.buttons & 1))
      cancelPress(event);
  });
  window.addEventListener("blur", () => cancelPress());
  for (const name of ["click", "dblclick"]) {
    window.addEventListener(
      name,
      (event) => {
        if (suppressClick && event instanceof MouseEvent && event.detail > 0) {
          event.preventDefault();
          event.stopImmediatePropagation();
        }
      },
      true
    );
  }

  document.addEventListener(
    "keydown",
    (event) => {
      if (event.key === "Escape" && (active || press)) {
        release();
        event.preventDefault();
        event.stopImmediatePropagation();
        finish();
      }
    },
    true
  );
  window.addEventListener("resize", () => {
    cancelPress();
    leave();
    dismissNotice();
  });
  return {
    listen: () => getCurrentWindow().onDragDropEvent(({ payload }) => nativeEvent(payload)),
  };
}

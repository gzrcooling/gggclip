import { chinese, installLocalization, tr } from "./i18n";
import { categorySymbol, localSymbol, symbols } from "./categories";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { bindCategoryDrop, saveToCategory } from "./category-drop";
import { open, save } from "@tauri-apps/plugin-dialog";
import { mountSharing, startShareMonitor, shareCaption } from "./sharing";
import { clipMenu, selectionMenu, type MenuAction, type MenuLeaf } from "./clip-menu";
import { localService } from "./intelligence";
import type { Category, Clip, Detail, Filter, Page, Settings, Snapshot } from "./types";
import { button, byId, esc, icon, iconButton, option } from "./ui";
import { deferCardDecoding, unwatchFileCard } from "./file-cards";
import { cardBody, cardDate, cardLabel, prepareCard, sourceArt, updateCardTimes } from "./cards";
import appIcon from "./app-icon.png";
import { enhanceChoices, placePopover } from "./choice";
import { groupSources, mountSourceFilter, renderSourceControl, syncSources, type SourceGroup } from "./source-filter";
import { dateOptions, mountDateFilter } from "./calendar";
import { bindAutostart, bindSettingsTabs, bindShortcut, bindIntelligence, settingsForm } from "./settings";

// WebKit can apply :focus-visible to programmatic focus after a mouse click.
document.addEventListener("keydown", () => document.documentElement.classList.add("keyboard"), true);
document.addEventListener(
  "pointerdown",
  () => {
    document.documentElement.classList.remove("keyboard");
    pasteOnRelease = undefined;
  },
  true
);

const mac = /Mac/.test(navigator.userAgent);
const initial = ":";
const clipNodes = new Map<number, { element: HTMLElement; content: string }>();
const params = new URLSearchParams(location.search);
const pane = params.get("pane");
const isAuxiliary = pane === "settings" || pane === "sharing" || pane === "preview";
if (isAuxiliary) document.body.dataset.pane = pane;
let appState: Snapshot;
let clips: Clip[] = [];
let selected: number | null = null;
// The automatic highlight on the first result is a keyboard cursor. Only
// explicit selections join a drag, in the order the user picked them.
let picked: number[] = [];
// A normal click can start a group, but only Cmd/Ctrl selections survive
// filter changes. The keyboard cursor always stays within the current page.
let selecting = false;
let hiddenPicks = 0;
const sameSelection = (ids: number[]) => ids.length === picked.length && ids.every((id, i) => picked[i] === id);
let pastingSelection = false;
let pasteOnRelease: { ids: number[]; automatic: boolean } | undefined;
let desktopPins = new Set<number>();
let desktopRevision = 0;
let more = false;
let loading = false;
let revision = 0;
let resultKey = "";
const queryKey = () => JSON.stringify([filter, related]);
const resultsReady = () => resultKey === queryKey() && q.value === filter.query;
const currentResult = (id: number) => resultsReady() && clips.some((c) => c.id === id);
let relatedTimer = 0;
let expansion = 0;
let scopeRevision = 0;
let selectedDate = "";
let related: string[] = [];
const filter: Filter = {
  category: 0,
  kind: "",
  query: "",
  sourceIds: [],
  includeUnknown: false,
  from: null,
  until: null,
  offset: 0,
};
let searchTimer = 0;
let scrollResetPending = false;
let categoryMarkup = "";
let popoverTrigger: HTMLElement | null = null;
let refreshTimer = 0;
let toastTimer = 0;
let temporaryStatus = "";

byId("app").innerHTML = `
  <main class="workspace">
    <header class="workspace-head">
      <div class="toolbar" data-tauri-drag-region>
        <div class="brand" data-tauri-drag-region><img src="${appIcon}" alt="" data-tauri-drag-region><span data-tauri-drag-region>GGGclip</span></div>
        <div class="search" role="search">
          ${icon("search")}
          <input id="query" type="search" maxlength="300" autocomplete="off" placeholder="搜索片段名称或内容" aria-label="搜索片段名称或内容">
          ${iconButton("clear-query", "清除搜索", "x", "hidden")}
        </div>
        <div class="header-actions">
          ${iconButton("capture", "捕获选项", "clipboard")}
          ${iconButton("always-top", "置顶面板", "pin")}
          ${iconButton("settings-view", "设置", "settings")}
          ${iconButton("close-view", "关闭面板", "x")}
        </div>
      </div>
      <nav aria-label="分类" id="categories" class="category-rail"></nav>
      <div class="filter-row">
        <div id="types" class="types" aria-label="按内容类型筛选">
          ${[
            ["", "全部"],
            ["text", "文本"],
            ["image", "图片"],
            ["link", "链接"],
            ["file", "文件"],
            ["color", "颜色"],
          ]
            .map(
              ([value, label]) =>
                `<button class="type" data-type="${value}" type="button" aria-pressed="false">${label}</button>`
            )
            .join("")}
        </div>
        <div class="extra-filters">
          ${button("share-view", "共享管理", "network", "hidden")}
          ${iconButton("smart-search", "使用模型扩展搜索", "sparkles", "hidden")}
          <button type="button" class="filter-control" id="date-control" aria-label="按日期筛选">${icon("calendar")}<span>日期</span>${icon("chevron")}</button>
          <button type="button" class="filter-control" id="source-control" aria-label="按来源 App 筛选">${icon("app")}<span>来源 App</span>${icon("chevron")}</button>
        </div>
      </div>
      <p class="notice hidden" id="notice"></p>
    </header>
    <section class="history" id="history" aria-label="剪贴板片段">
      <div id="cards" class="cards" role="list"></div>
      <button id="more" class="button more hidden" type="button">${icon("arrowDown")} 加载更多</button>
    </section>
    <footer class="statusbar">
      <div class="status-text">
        <span id="count">正在读取历史…</span>
        ${iconButton("clear-selection", "取消多选", "x", "hidden")}
        <span id="key-hints" class="hidden">↑ ↓ 选择 · 空格预览</span>
      </div>
      <span class="status-actions">
        ${button("grant-access", "开启辅助功能", undefined, "minimal hidden")}
        ${iconButton("browser-open", "在浏览器中打开", "arrowUpRight", "hidden")}
        <button id="recall-pins" type="button" class="button minimal hidden">
          ${icon("recall")}<span>${tr("全部回收")}</span><b></b>
        </button>
        ${button("preview", "预览", "eye", "minimal")}
        <span id="app-version" class="app-version"></span>
      </span>
    </footer>
  </main>
  <dialog id="dialog"></dialog><div id="auxiliary-status" class="toast hidden" role="status"></div>
  <div id="context" class="context panel-popover hidden" role="menu"></div>
  <div id="toast" class="toast hidden" role="status"></div>
`;

const dialog = byId<HTMLDialogElement>("dialog");
const q = byId<HTMLInputElement>("query");
const cardList = byId("cards");
const history = byId("history");
const context = byId("context");

let sourceMenu: ReturnType<typeof mountSourceFilter> | undefined;
let sources: SourceGroup[] = [];
let sourceRevision = 0;
let customDates = { from: "", until: "" };
function on(id: string, action: (event: MouseEvent) => unknown) {
  byId<HTMLButtonElement>(id).onclick = (event) => void perform(() => action(event));
}

async function perform<T>(action: () => T | Promise<T>) {
  try {
    return await action();
  } catch (error) {
    toast(String(error), true);
  }
}

function toast(message: string, error = false) {
  if (!isAuxiliary && appState && !dialog.open && !error && !selecting) {
    byId("toast").classList.add("hidden");
    temporaryStatus = message;
    renderStatus();
    window.clearTimeout(toastTimer);
    toastTimer = window.setTimeout(() => {
      temporaryStatus = "";
      renderStatus();
    }, 2600);
    return;
  }
  const node = dialog.open ? byId("dialog-toast") : isAuxiliary ? byId("auxiliary-status") : byId("toast");
  node.textContent = message;
  node.classList.toggle("error", error);
  node.classList.remove("hidden");
  window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => node.classList.add("hidden"), error ? 5500 : 2600);
}

function modal(title: string, body: string, footer = "", wide = false) {
  dialog.className = wide ? "wide" : "";
  dialog.innerHTML = `<header class="dialog-head"><h2>${esc(title)}</h2>${iconButton("dialog-close", "关闭", "x")}</header>
    <div class="dialog-body">${body}</div>${footer ? `<footer class="dialog-foot">${footer}</footer>` : ""}
    <div id="dialog-toast" class="toast dialog-toast hidden" role="status"></div>`;
  enhanceChoices(dialog);
  on("dialog-close", () => dialog.close());
  if (!dialog.open) {
    if (isAuxiliary) dialog.show();
    else dialog.showModal();
  }
  return dialog.querySelector<HTMLElement>(".dialog-body")!;
}

dialog.addEventListener("close", () => {
  if (isAuxiliary) void perform(() => invoke("close_auxiliary"));
  else if (selected) byId(`clip-${selected}`)?.focus({ preventScroll: true });
});

function renderSidebar() {
  const rail = byId("categories");
  const context2d = document.createElement("canvas").getContext("2d");
  if (context2d) context2d.font = `12px ${getComputedStyle(rail).fontFamily}`;
  const width = (category: Category) =>
    41 + Math.min(142, context2d?.measureText(category.name).width ?? category.name.length * 12);
  const ordered = appState.categories;
  let remaining = rail.clientWidth - 62;
  const overflow: Category[] = [];
  const needsOverflow = ordered.reduce((total, category) => total + width(category), 0) > remaining;
  if (needsOverflow) remaining -= 54;
  const current = ordered.find((category) => category.id === filter.category);
  if (current && current.id !== 0) remaining -= width(current);
  const visible = ordered.filter((category) => {
    if (category.id === current?.id && category.id !== 0) return true;
    if (category.id === 0 || width(category) <= remaining) {
      remaining -= width(category);
      return true;
    }
    overflow.push(category);
    return false;
  });
  const markup =
    visible
      .map((category) => {
        const current = category.id === filter.category;
        return `<div class="nav-row ${current ? "active" : ""}" data-category="${category.id}">
      <button type="button" class="nav-action" data-scope="${category.id}" ${current ? 'aria-current="page"' : ""}>
        <span class="category-icon" >${icon(categorySymbol(category))}</span><span>${esc(category.name)}</span>
      </button>
    </div>`;
      })
      .join("") +
    '<span class="spacer"></span>' +
    (overflow.length
      ? `<label class="filter-control category-more"><span>更多</span>${icon("chevron")}<select id="category-more" aria-label="更多分类">
    ${option("", "更多分类")}${overflow.map((category) => option(category.id, category.name, "", categorySymbol(category))).join("")}</select></label>`
      : "") +
    iconButton("add-category", "新建分类", "plus");
  if (markup === categoryMarkup) return;
  const focused = rail.contains(document.activeElement) ? (document.activeElement as HTMLElement) : null;
  const scope = focused?.dataset.scope;
  categoryMarkup = markup;
  rail.innerHTML = markup;
  enhanceChoices(rail);
  if (scope !== undefined)
    rail.querySelector<HTMLButtonElement>(`[data-scope="${scope}"]`)?.focus({ preventScroll: true });
  else if (focused?.id) byId(focused.id)?.focus({ preventScroll: true });
  on("add-category", () => categoryEditor());
  if (overflow.length)
    byId<HTMLSelectElement>("category-more").onchange = (event) => {
      const value = (event.target as HTMLSelectElement).value;
      if (value) void perform(() => changeScope(Number(value)));
    };
  for (const node of document.querySelectorAll<HTMLButtonElement>("[data-scope]")) {
    node.onclick = () => void perform(() => changeScope(Number(node.dataset.scope)));
    node.oncontextmenu = (event) => {
      const category = appState.categories.find((category) => category.id === Number(node.dataset.scope));
      if (!category?.id) return;
      event.preventDefault();
      showMenu(event, [
        ["编辑分类…", "settings", () => categoryEditor(category)],
        ["删除分类…", "trash", () => removeCategory(category)],
      ]);
    };
  }
}

function renderControls() {
  const settings = appState.settings;
  for (const node of byId("types").querySelectorAll<HTMLButtonElement>("[data-type]")) {
    const active = node.dataset.type === filter.kind;
    node.classList.toggle("active", active);
    node.setAttribute("aria-pressed", String(active));
  }
  byId("capture").setAttribute("aria-haspopup", "menu");
  byId("capture").classList.toggle("active", appState.appending);
  byId("grant-access").classList.toggle(
    "hidden",
    !mac || appState.restartRequired || appState.accessibility || !settings.autoPaste
  );
  const pinTitle = settings.alwaysOnTop ? "取消置顶" : "置顶面板";
  byId("always-top").title = pinTitle;
  byId("always-top").setAttribute("aria-label", pinTitle);
  byId("always-top").classList.toggle("active", settings.alwaysOnTop);
  byId("always-top").setAttribute("aria-pressed", String(settings.alwaysOnTop));
  const smart = byId("smart-search");
  smart.classList.toggle("hidden", !settings.model.enabled);
  smart.classList.toggle("active", Boolean(filter.aiCategory));
  smart.title = filter.aiCategory || "按智能分类筛选";
  smart.setAttribute("aria-label", smart.title);
  byId("share-view").classList.toggle("hidden", !settings.sharing || filter.kind !== "file");
  refreshFilterLabels();
  const notice = appState.restartRequired
    ? "应用已更新，请从菜单栏退出后重新打开 GGGclip"
    : (appState.captureError ?? appState.shortcutError);
  byId("notice").textContent = notice;
  byId("notice").classList.toggle("hidden", !notice);
}

function refreshFilterLabels() {
  const date = byId("date-control");
  const source = byId("source-control");
  const pickedDate = dateOptions.find(([value]) => value === selectedDate)?.[1];
  date.querySelector("span")!.textContent =
    selectedDate === "custom"
      ? customDates.from === customDates.until
        ? customDates.from
        : `${customDates.from} – ${customDates.until}`
      : selectedDate
        ? (pickedDate ?? "日期")
        : "日期";
  renderSourceControl(source, filter, sources);
  date.title = selectedDate ? date.querySelector("span")!.textContent! : "不限日期";
  date.setAttribute("aria-label", "按日期筛选，" + date.title);
  date.classList.toggle("active", Boolean(selectedDate));
}
function renderStatus() {
  const multiple = picked.length > 1;
  const historyCount = pausedMessage() ?? (more ? `已显示 ${clips.length} 条` : `${clips.length} 条片段`);
  const count = selecting
    ? chinese
      ? `已选 ${picked.length} 条`
      : `${picked.length} selected`
    : temporaryStatus || (loading ? "正在读取历史…" : historyCount);
  byId("count").textContent = count;
  byId("clear-selection").classList.toggle("hidden", !selecting);
  const hints = byId("key-hints");
  hints.classList.toggle("drag-hint", multiple);
  if (hiddenPicks) hints.textContent = chinese ? `含 ${hiddenPicks} 条未显示` : `${hiddenPicks} not shown`;
  else if (multiple) hints.textContent = chinese ? "按选择顺序拖出" : "Drag in selection order";
  else hints.textContent = tr("↑ ↓ 选择 · 空格预览");
  byId("count").title = hiddenPicks ? `${count} · ${hints.textContent}` : "";
  hints.classList.toggle("hidden", !selecting && (!selected || Boolean(temporaryStatus) || Boolean(pausedMessage())));
  byId<HTMLButtonElement>("preview").disabled = selected === null || !currentResult(selected);
  byId("browser-open").classList.toggle("hidden", multiple || clips.find((clip) => clip.id === selected)?.kind !== "link");
  byId("more").classList.toggle("hidden", !more);
}

function pausedMessage() {
  if (appState.appending)
    return appState.appendUntil
      ? `正在追加复制 · ${Math.max(0, Math.ceil((appState.appendUntil - Date.now()) / 1000))} 秒`
      : "正在追加复制";
  if (!appState.settings.capture) return "捕获已暂停";
  if (appState.shortcutError && !appState.wayland) return "全局快捷键未注册";
  return null;
}

function clipCard(clip: Clip, prefs: Settings): string {
  return `<article class="card ${clip.kind} ${clip.current && prefs.cardCurrent ? "current" : ""} ${clip.id === selected ? "selected" : ""}"
      role="listitem" aria-label="${esc(cardLabel(clip))}">
    ${cardBody(clip, prefs, desktopPins.has(clip.id), shareCaption)}
  </article>`;
}

const rowPitch = 134; // .card height plus .cards gap
const columns = () => (matchMedia("(max-width:499px)").matches ? 1 : 2);
let drawnStart = -1;
function cardRange(scrollTop = history.scrollTop) {
  const count = columns();
  const rows = Math.ceil(clips.length / count);
  const start = Math.min(Math.max(0, rows - 1), Math.max(0, Math.floor(scrollTop / rowPitch) - 4));
  const end = Math.min(rows, start + Math.ceil(history.clientHeight / rowPitch) + 9);
  return { count, rows, start, end };
}
function renderCards(scrollTop = history.scrollTop) {
  const { count, rows, start, end } = cardRange(scrollTop);
  drawnStart = start;
  const visible = clips.slice(start * count, end * count);
  cardList.style.paddingTop = `${start * rowPitch}px`;
  cardList.style.paddingBottom = `${(rows - end) * rowPitch}px`;
  const remaining = new Set(visible.map((clip) => clip.id));
  for (const [id, node] of clipNodes) {
    if (remaining.has(id)) continue;
    unwatchFileCard(node.element);
    node.element.remove();
    clipNodes.delete(id);
  }

  if (clips.length === 0) {
    const glyph = filter.query ? "search" : filter.category ? "folder" : "clipboard";
    const title =
      filter.query || filter.kind || filter.sourceIds.length || filter.includeUnknown || filter.from || filter.until
        ? "当前分类没有匹配的片段"
        : "暂无记录";
    cardList.innerHTML = `<div class="empty">
      <span class="empty-icon">${icon(glyph)}</span>
      <h2>${title}</h2>
    </div>`;
    renderStatus();
    return;
  }

  cardList.querySelector(".empty")?.remove();
  const prefs = appState.settings;
  let next = cardList.firstElementChild;
  for (const clip of visible) {
    const content = cardBody(clip, prefs, desktopPins.has(clip.id), shareCaption);
    let node = clipNodes.get(clip.id);
    if (!node) {
      const element = document.createElement("article");
      element.id = `clip-${clip.id}`;
      element.dataset.clip = String(clip.id);
      element.setAttribute("role", "listitem");
      node = { element, content: "" };
      clipNodes.set(clip.id, node);
    }

    const element = node.element;
    element.draggable = false;
    const lifted = element.classList.contains("drag-source");
    element.className = `card ${clip.kind} ${clip.current && prefs.cardCurrent ? "current" : ""}`;
    if (lifted) element.classList.add("drag-source");
    element.setAttribute("aria-label", cardLabel(clip));
    if (node.content !== content) {
      prepareCard(element, content);
      node.content = content;
    }
    markSelection(element, clip.id);
    if (next !== element) cardList.insertBefore(element, next);
    next = element.nextElementSibling;
  }
  updateCardTimes(cardList);
  renderStatus();
}
function markSelection(card: HTMLElement, id: number) {
  const position = selecting ? picked.indexOf(id) + 1 : 0;
  card.classList.toggle("selected", selected === id || position > 0);
  card.tabIndex = id === (selected ?? clips[0]?.id) ? 0 : -1;
  let order = card.querySelector<HTMLElement>(".selection-order");
  if (!position) {
    order?.remove();
    card.querySelector(".selection-only")?.remove();
    card.removeAttribute("aria-description");
    return;
  }
  if (!order) {
    let head = card.querySelector(".card-head");
    if (!head) {
      head = document.createElement("div");
      head.className = "card-head selection-only";
      card.prepend(head);
    }
    order = document.createElement("span");
    order.className = "selection-order";
    head.prepend(order);
  }
  order.textContent = String(position);
  card.setAttribute("aria-description", chinese ? `已选，第 ${position} 条` : `Selected, item ${position}`);
}

function syncSelection() {
  if (!selecting) {
    hiddenPicks = 0;
    if (!clips.some((clip) => clip.id === selected)) {
      picked = [];
      selected = clips[0]?.id ?? null;
    }
    return;
  }
  const visible = new Set(clips.map((clip) => clip.id));
  const shown = picked.filter((id) => visible.has(id));
  hiddenPicks = picked.length - shown.length;
  selected = shown.at(-1) ?? null;
}

function redrawSelection() {
  temporaryStatus = "";
  for (const [key, { element }] of clipNodes) markSelection(element, key);
  renderStatus();
}

function select(id: number, toggle = false) {
  if (!toggle) picked = [id];
  else if (picked.includes(id)) picked = picked.filter((item) => item !== id);
  else picked.push(id);
  selecting = toggle && picked.length > 0;
  selected = picked.at(-1) ?? null;
  if (selecting) syncSelection();
  else hiddenPicks = 0;
  redrawSelection();
}

function clearSelection(cursor = selected) {
  picked = [];
  selecting = false;
  hiddenPicks = 0;
  const first = Math.floor(history.scrollTop / rowPitch) * columns();
  selected = cursor && clipNodes.has(cursor) ? cursor : (clips[first]?.id ?? null);
  redrawSelection();
}

async function load(append = false, reset = false) {
  if (append && (loading || !more)) return;
  const key = queryKey();
  if (append && key !== resultKey) return;
  const request = ++revision;
  if (key !== resultKey) {
    if (!sourceMenu) dismissPopover();
    cardList.inert = true;
    renderStatus();
  }

  loading = true;
  scrollResetPending ||= reset;
  const previous = clips;
  try {
    // A filter change can hide a pick without deleting it. Recheck against
    // the whole store without replacing a newer selection made mid-request.
    const held = selecting && !append ? [...picked] : null;
    // The store caps individual responses at 10,000. Keep the old viewport
    // intact until all pages arrive; parallel list queries cancel each other.
    const target = !append && !scrollResetPending && clips.length > 50 ? clips.length : 0;
    const fetchPage = (offset: number, remaining: number) => invoke<Page>("list", {
      filter: { ...filter, offset, limit: remaining ? Math.min(10_000, remaining) : null },
      related,
    });
    const [page, existing] = await Promise.all([
      fetchPage(append ? clips.length : 0, target),
      held ? invoke<number[]>("existing_selection", { ids: held }) : null,
    ]);
    if (request !== revision || key !== queryKey()) return;
    if (page.more && page.clips.length < target) {
      const ids = new Set(page.clips.map((clip) => clip.id));
      let offset = page.clips.length;
      while (page.more && offset < target) {
        const next = await fetchPage(offset, target - offset);
        if (request !== revision || key !== queryKey()) return;
        page.more = next.more;
        if (!next.clips.length) break;
        offset += next.clips.length;
        for (const clip of next.clips) {
          // A new capture can shift a boundary between two calls.
          if (!ids.has(clip.id)) page.clips.push(clip);
          ids.add(clip.id);
        }
      }
    }
    if (held && existing && selecting && sameSelection(held)) {
      picked = existing;
      selecting = picked.length > 0;
    }
    if (key !== resultKey && !selecting) picked = [];
    resultKey = key;
    cardList.inert = false;
    if (append) {
      const existing = new Set(clips.map((clip) => clip.id));
      clips = clips.concat(page.clips.filter((clip) => !existing.has(clip.id)));
    } else {
      clips = page.clips;
    }
    more = page.more;
    syncSelection();
  } catch (error) {
    if (request === revision && key === queryKey()) throw error;
  } finally {
    if (request === revision) {
      loading = false;
      const focusedCard = document.activeElement?.classList.contains("card");
      let scrollTop = scrollResetPending ? 0 : history.scrollTop;
      if (scrollTop > 0 && !append && clips !== previous) {
        // An insertion can push the anchor outside the old virtual window.
        // Derive its new row by ID before reconciling DOM nodes.
        const top = history.getBoundingClientRect().top;
        const anchor = [...cardList.querySelectorAll<HTMLElement>(".card")].find(
          (card) => card.getBoundingClientRect().bottom > top
        );
        if (anchor) {
          const id = Number(anchor.dataset.clip);
          const from = previous.findIndex((clip) => clip.id === id);
          const to = clips.findIndex((clip) => clip.id === id);
          const count = columns();
          if (from >= 0 && to >= 0)
            scrollTop = Math.max(0, scrollTop + (Math.floor(to / count) - Math.floor(from / count)) * rowPitch);
        }
      }
      renderCards(scrollTop);
      if (history.scrollTop !== scrollTop) history.scrollTop = scrollTop;
      scrollResetPending = false;
      if (focusedCard && selected && document.activeElement?.id !== `clip-${selected}`) {
        byId(`clip-${selected}`)?.focus({ preventScroll: true });
      }
    }
  }
}

async function updateSources() {
  const request = ++sourceRevision;
  const section = filter.category;
  const list = await invoke<[string, string][]>("sources", { category: section });
  if (request !== sourceRevision || section !== filter.category) return;
  const next = groupSources(list);
  if ((sourceMenu || filter.sourceIds.length) && JSON.stringify(sources) === JSON.stringify(next)) return;
  const previous = queryKey();
  sources = next;
  syncSources(filter, sources);
  sourceMenu?.update(sources);
  refreshFilterLabels();
  if (previous !== queryKey()) await load(false, true);
}

async function refresh(data = true) {
  const request = ++scopeRevision;
  const pinVersion = desktopRevision;
  const snapshot = await invoke<Snapshot>("snapshot");
  if (request !== scopeRevision) return;
  const modelChanged = JSON.stringify(appState?.settings.model) !== JSON.stringify(snapshot.settings.model);
  appState = snapshot;
  if (pinVersion === desktopRevision) updateDesktopPins(snapshot.desktopPins ?? []);
  if (modelChanged) {
    related = [];
    if (!appState.settings.model.enabled) filter.aiCategory = "";
    scheduleExpansion();
  }
  if (!appState.categories.some((category) => category.id === filter.category)) filter.category = 0;
  renderSidebar();
  renderControls();
  if (data) await Promise.all([load(), updateSources()]);
}

async function changeScope(category: number) {
  if (filter.category === category) return;
  filter.category = category;
  selectedDate = "";
  customDates = { from: "", until: "" };
  filter.from = filter.until = null;
  dismissPopover();
  filter.sourceIds = [];
  filter.includeUnknown = false;
  sources = [];
  filter.kind = "";
  filter.aiCategory = "";
  selected = null;
  if (!selecting) picked = [];
  related = [];
  scheduleExpansion();
  renderSidebar();
  renderControls();
  await Promise.all([load(false, true), updateSources()]);
}

async function clipAction(id: number, action: "pin" | "delete" | "edit" | "rename", value?: string) {
  const result = await invoke<number>("clip_action", { id, action, value });
  if (action === "edit") select(result);
  await load();
}

async function copySelected(paste = false, id = selected) {
  if (!id || !currentResult(id)) return;
  const result = await invoke<string>("clip_copy", { id, paste });
  toast(result);
}

async function pasteSelection(automatic = false) {
  if (picked.length < 2 || pastingSelection || !resultsReady() || history.classList.contains("filing")) return;
  pastingSelection = true;
  try {
    const ids = [...picked];
    const result = automatic && !appState.settings.autoPaste
      ? await invoke<string>("copy_selection", { ids })
      : await invoke<string>("paste_selection", automatic ? { ids, automatic } : { ids });
    if (result) toast(result);
  } finally {
    pastingSelection = false;
  }
}

async function savePreferences(settings: Partial<Settings>, apiKey?: string) {
  await invoke("save_settings", { settings, apiKey });
  if (isAuxiliary) {
    // The write already succeeded. An unavailable refresh must not trigger
    // rollback of another setting that was part of the same guide step.
    appState = await invoke<Snapshot>("snapshot").catch(() => ({
      ...appState, settings: { ...appState.settings, ...settings },
    }));
  } else await refresh(false);
}

function updateDesktopPins(ids: number[]) {
  if (ids.length === desktopPins.size && ids.every((id) => desktopPins.has(id))) return;
  desktopPins = new Set(ids);
  const button = byId("recall-pins");
  button.classList.toggle("hidden", !ids.length);
  button.querySelector("b")!.textContent = String(ids.length);
  button.title = button.ariaLabel = tr("全部回收桌面片段") + " (" + ids.length + ")";
  if (appState && clips.length) renderCards();
}

const openingPins = new Set<number>();
async function pinToDesktop(id: number, mode: "show" | "toggle" | "pin" | "recall" = "show") {
  if (openingPins.has(id) || ((mode === "show" || mode === "toggle") && !currentResult(id))) return false;
  const pinned = desktopPins.has(id);
  if ((mode === "pin" && pinned) || (mode === "recall" && !pinned)) return false;
  openingPins.add(id);
  try {
    if (mode === "recall" || (mode === "toggle" && pinned)) {
      await invoke("close_desktop_pin", { id });
    } else {
      const card = clipNodes.get(id)?.element ?? cardList.querySelector(".card");
      const width = Math.round(card?.getBoundingClientRect().width || 261);
      await invoke("pin_to_desktop", { id, width });
      if (mode !== "pin") toast("已钉到桌面");
    }
    return true;
  } finally {
    openingPins.delete(id);
  }
}

function selectionDesktopActions(ids: number[]): MenuAction[] {
  async function apply(mode: "pin" | "recall") {
    let count = 0;
    for (const id of ids) {
      if (await pinToDesktop(id, mode)) count++;
    }
    if (mode === "pin") toast(chinese ? `已钉到桌面 ${count} 条` : `Pinned ${count} to desktop`);
    else toast(chinese ? `已回收 ${count} 条桌面卡片` : `Dismissed ${count} from desktop`);
  }
  const actions: MenuAction[] = [];
  if (ids.some((id) => !desktopPins.has(id)))
    actions.push(["将所选钉到桌面", "desktop", () => apply("pin")]);
  if (ids.some((id) => desktopPins.has(id)))
    actions.push(["回收所选桌面卡片", "recall", () => apply("recall")]);
  return actions;
}

function menuFor(event: MouseEvent, id: number) {
  const clip = clips.find((item) => item.id === id);
  if (!clip || !currentResult(id)) return;
  event.preventDefault();
  if (picked.length > 1 && picked.includes(id)) {
    const ids = [...picked];
    const actions = selectionMenu(ids, appState.categories, {
      paste: pasteSelection,
      desktop: selectionDesktopActions(ids),
      clear: () => clearSelection(id),
      notify: toast,
    });
    showMenu(event, actions, undefined, ids);
    return;
  }
  if (!selecting || !picked.includes(id)) select(id);
  const actions = clipMenu(clip, appState, {
    preview: () => openPreview(id),
    paste: () => copySelected(true, id),
    copy: () => copySelected(false, id),
    save: (c) => saveToCategory(id, c),
    desktop: [[desktopPins.has(id) ? "显示桌面片段" : "钉到桌面", "desktop", () => pinToDesktop(id)]],
    pin: () => clipAction(id, "pin"),
    rename: () => renameClip(clip),
    edit: () => editText(id),
    remove: () => deleteClip(id),
    notify: toast,
  });
  showMenu(event, actions);
}

function dismissPopover(restoreFocus = false) {
  if (context.classList.contains("hidden")) return;
  sourceMenu?.destroy();
  sourceMenu = undefined;
  context.classList.add("hidden");
  if (popoverTrigger?.hasAttribute("aria-controls")) {
    popoverTrigger.setAttribute("aria-expanded", "false");
    popoverTrigger.removeAttribute("aria-controls");
  }
  context.replaceChildren();
  if (restoreFocus) popoverTrigger?.focus({ preventScroll: true });
  popoverTrigger = null;
}

function showPopover(event: MouseEvent, body: string, kind: "menu" | "filter", anchor?: HTMLElement) {
  event.stopPropagation();
  const wasOpen = Boolean(anchor && popoverTrigger === anchor && !context.classList.contains("hidden"));
  dismissPopover(wasOpen);
  if (wasOpen) return false;

  const filterPanel = kind === "filter";
  popoverTrigger = anchor ?? (event.target as HTMLElement).closest<HTMLElement>("button,article");
  if (anchor) {
    anchor.setAttribute("aria-expanded", "true");
    anchor.setAttribute("aria-controls", "context");
  }
  context.classList.toggle("filter-popover", filterPanel);
  context.setAttribute("role", filterPanel ? "group" : "menu");
  context.setAttribute("aria-label", anchor?.getAttribute("aria-label") ?? "片段操作");
  context.innerHTML = `<div class="panel-popover-body">${body}</div>`;
  context.classList.remove("hidden");
  placePopover(context, anchor ?? event);
  if (kind === "menu" || event.detail === 0) {
    const first = context.querySelector<HTMLElement>(".chosen") ?? context.querySelector<HTMLElement>("button:enabled");
    first?.focus({ preventScroll: true });
  }
  return true;
}

function showMenu(event: MouseEvent, actions: MenuAction[], anchor?: HTMLElement, selection?: number[]) {
  const markup = (actions: MenuAction[]) =>
    actions
      .map(
        ([title, glyph, action], index) =>
          `<button type="button" role="menuitem" class="${glyph === "trash" ? "danger" : ""}" data-index="${index}" ${action === null ? "disabled" : ""}
      ${Array.isArray(action) ? 'aria-haspopup="menu" aria-expanded="false"' : ""}>${icon(glyph)}<span>${esc(title)}</span>${Array.isArray(action) ? icon("chevron") : ""}</button>`
      )
      .join("");
  if (!showPopover(event, markup(actions), "menu", anchor)) return;
  let last: HTMLButtonElement | undefined;
  const hide = () => {
    last?.setAttribute("aria-expanded", "false");
    context.querySelector(".nested-menu")?.remove();
    last = undefined;
  };
  const act = (fn: MenuLeaf[2]) => {
    dismissPopover(true);
    if (selection && (!sameSelection(selection) || !resultsReady())) return;
    if (fn) void perform(fn);
  };
  for (const item of context.querySelectorAll<HTMLButtonElement>("button")) {
    const action = actions[Number(item.dataset.index)][2];
    if (!Array.isArray(action)) {
      item.onmouseenter = hide;
      item.onclick = () => act(action);
      if (selection && action === pasteSelection)
        item.onkeydown = (event) => {
          if (event.key !== "Enter") return;
          event.preventDefault();
          event.stopPropagation();
          if (!sameSelection(selection)) return;
          dismissPopover(true);
          queuePaste(event, false);
        };
      continue;
    }
    const submenu = (focus = false) => {
      if (last !== item) {
        hide();
        last = item;
        item.setAttribute("aria-expanded", "true");
        const menu = document.createElement("div");
        menu.className = "panel-popover nested-menu";
        menu.setAttribute("role", "menu");
        menu.innerHTML = `<div class="panel-popover-body">${markup(action)}</div>`;
        context.append(menu);
        const rect = item.getBoundingClientRect(),
          frame = context.getBoundingClientRect();
        menu.style.left = `${frame.right + menu.offsetWidth < innerWidth - 4 ? frame.width - 4 : Math.max(4 - frame.left, -menu.offsetWidth + 4)}px`;
        menu.style.top = `${Math.max(4, Math.min(innerHeight - menu.offsetHeight - 4, rect.top - 6)) - frame.top}px`;
        for (const child of menu.querySelectorAll<HTMLButtonElement>("button")) {
          child.onclick = () => act(action[Number(child.dataset.index)][2]);
          child.onkeydown = (e) => {
            if (e.key === "ArrowLeft" || e.key === "Escape") {
              e.preventDefault();
              item.focus();
              hide();
            }
          };
        }
      }
      if (focus) context.querySelector<HTMLButtonElement>(".nested-menu button:enabled")?.focus();
    };
    item.onmouseenter = () => submenu();
    item.onclick = () => submenu(true);
    item.onkeydown = (e) => {
      if (e.key === "ArrowRight") {
        e.preventDefault();
        submenu(true);
      }
    };
  }
}

function categoryEditor(category?: Category) {
  modal(
    category ? "编辑分类" : "新建分类",
    `<form id="category-form" class="form">
    <label>名称<input id="category-name" required value="${esc(category?.name)}" autofocus></label>
    <label>图标<select id="category-icon">${Object.entries({
      auto: "自动",
      ...symbols,
      ...(category && ["code", "heart", "bookmark"].includes(category.icon)
        ? { code: "代码", heart: "收藏", bookmark: "书签" }
        : {}),
    })
      .map(([value, label]) =>
        option(
          value,
          label,
          category?.icon.startsWith("suggested:") ? "auto" : (category?.icon ?? "auto"),
          value === "auto" ? undefined : value
        )
      )
      .join("")}</select></label>
    </form>`,
    `${category ? button("category-remove", "删除分类", "trash", "danger") : ""}<span class="spacer"></span>
      <button type="submit" class="button accent" form="category-form">保存</button>`
  );
  byId<HTMLFormElement>("category-form").onsubmit = (event) => {
    event.preventDefault();
    void perform(async () => {
      const name = byId<HTMLInputElement>("category-name").value.trim();
      const symbol = byId<HTMLSelectElement>("category-icon").value;
      const color = category?.color ?? "#2455ac";
      const id = await invoke<number>("category_save", { id: category?.id, name, color, icon: symbol });
      if (symbol === "auto" && !localSymbol(name) && appState.settings.model.enabled) {
        void invoke<string | null>("model_category_icon", { name, symbols: Object.keys(symbols) })
          .then(async (value) => {
            if (value && Object.hasOwn(symbols, value)) await invoke("category_suggest", { id, name, symbol: value });
          })
          .catch(() => undefined);
      }
      dialog.close();
      if (!category) {
        await refresh(false);
        await changeScope(id);
      } else await refresh();
    });
  };
  if (category) on("category-remove", () => removeCategory(category));
}

function removeCategory(category: Category) {
  confirmAction("删除分类？", `「${category.name}」中的所有已保存片段都会删除。`, async () => {
    await invoke("category_delete", { id: category.id });
    if (filter.category === category.id) await changeScope(0);
    dialog.close();
    await refresh();
  });
}

function confirmAction(title: string, description: string, action: () => unknown) {
  modal(title, `<p>${esc(description)}</p>`, button("confirm", "确认", undefined, "danger") + button("cancel", "取消"));
  on("confirm", action);
  on("cancel", () => dialog.close());
}

function deleteClip(id: number) {
  if (currentResult(id)) void perform(() => clipAction(id, "delete"));
}
async function editText(id: number, fromDesktop = false) {
  const detail = await invoke<Detail>("detail", { id });
  if (fromDesktop ? dialog.open : !currentResult(id)) return;
  modal(
    "编辑纯文本",
    `<textarea id="edit-text" class="edit-plain" aria-label="片段正文" autofocus></textarea>
    ${detail.html || detail.rtf ? '<p class="muted">保存后将转为纯文本</p>' : ""}`,
    button("cancel", "取消") + button("save-plain", "保存", undefined, "accent")
  );
  const editor = byId<HTMLTextAreaElement>("edit-text");
  const save = byId<HTMLButtonElement>("save-plain");
  editor.value = detail.text;
  const initial = editor.value;
  save.disabled = true;
  editor.oninput = () => {
    save.disabled = editor.value === initial || !editor.value.trim();
  };
  on("cancel", () => dialog.close());
  on("save-plain", async () => {
    save.disabled = true;
    try {
      await clipAction(id, "edit", editor.value);
      dialog.close();
    } finally {
      save.disabled = false;
    }
  });
}
function renameClip(clip: Clip) {
  modal(
    "重命名片段",
    `<form id="rename-form" class="form"><label>片段名称
    <input id="clip-title" maxlength="120" value="${esc(clip.title)}" placeholder="清空名称可恢复默认显示" autofocus></label></form>`,
    '<button class="button accent" type="submit" form="rename-form">保存</button>'
  );
  byId<HTMLFormElement>("rename-form").onsubmit = (event) => {
    event.preventDefault();
    void perform(async () => {
      await clipAction(clip.id, "rename", byId<HTMLInputElement>("clip-title").value);
      dialog.close();
    });
  };
}

async function showSettings() {
  const { bindGuide } = await import("./guide");
  modal("设置", settingsForm(appState, mac), "", true);
  dialog.classList.add("settings-dialog");
  bindSettingsTabs();
  bindAutostart();
  const refreshShortcuts = bindShortcut(mac, () => appState, savePreferences, toast);
  if (mac) {
    on("open-accessibility", () => invoke("open_accessibility"));
    const check = ({ accessibility, restartRequired }: Snapshot) => {
      const status = byId("access-status");
      byId<HTMLButtonElement>("open-accessibility").disabled = !!restartRequired;
      if (status)
        status.textContent = restartRequired
          ? "应用已更新，请从菜单栏退出后重新打开 GGGclip"
          : accessibility
            ? "已授权"
            : "自动回贴需要授权";
    };
    window.addEventListener(
      "focus",
      () =>
        void perform(async () => {
          const snapshot = await invoke<Snapshot>("snapshot");
          appState.accessibility = snapshot.accessibility;
          appState.restartRequired = snapshot.restartRequired;
          check(snapshot);
          refreshShortcuts(snapshot);
        })
    );
    check(appState);
  }
  const input = (id: string) => byId<HTMLInputElement>(id);
  const checked = (id: string) => input(id).checked;
  const value = (id: string) => input(id).value;
  const form = byId<HTMLFormElement>("settings-form");
  const duration = byId<HTMLSelectElement>("pref-duration");
  const minutes = input("pref-minutes");
  const port = input("pref-port");
  const ocrLanguage = input("pref-ocr-language");
  const preset = document.querySelector<HTMLSelectElement>("#ocr-preset");
  if (preset) {
    preset.onchange = () => {
      const custom = preset.value === "custom";
      byId("ocr-custom").classList.toggle("hidden", !custom);
      if (custom) {
        ocrLanguage.focus();
        ocrLanguage.select();
      } else {
        ocrLanguage.value = preset.value;
        ocrLanguage.dispatchEvent(new Event("change", { bubbles: true }));
      }
    };
  }
  duration.onchange = () => {
    byId("custom-duration").classList.toggle("hidden", duration.value !== "custom");
    if (duration.value === "custom") {
      minutes.value = String(appState.settings.shareMinutes);
      minutes.focus();
      minutes.select();
    }
  };
  const sharingHint = () => {
    input("pref-external").disabled = !checked("pref-sharing");
    byId("external-hint").textContent = checked("pref-external")
      ? "能访问转发端口并持有有效链接的人可以下载。外网使用转发地址和端口，保留链接路径。"
      : "下载设备需与本机位于同一 IPv4 子网。";
  };
  input("pref-sharing").onchange = input("pref-external").onchange = sharingHint;
  sharingHint();
  const network = byId("pref-network");
  const networkInfo = () =>
    void invoke<string>("share_network")
      .then((address) => {
        network.textContent = "当前局域网　" + address;
      })
      .catch(() => {
        network.textContent = "当前没有可用于共享的 IPv4 地址";
      });
  networkInfo();
  const timer = window.setInterval(() => {
    if (network.isConnected) networkInfo();
    else clearInterval(timer);
  }, 10000);
  function preferences(): Settings {
    return {
      capture: checked("pref-capture"),
      autoPaste: checked("pref-paste"),
      desktopDoubleClick: value("pref-desktop-click") === "double",
      desktopRestoreClipboard: checked("pref-desktop-restore"),
      alwaysOnTop: checked("pref-top"),
      recentUse: value("pref-order") === "use",
      shortcut: value("pref-shortcut"),
      mouseShortcut: value("pref-mouse"),
      placement: value("pref-placement"),
      retentionDays: Number(value("pref-retention")),
      cardSource: checked("pref-source"),
      cardTime: checked("pref-time"),
      cardKind: checked("pref-kind"),
      cardPin: checked("pref-pin"),
      cardCurrent: checked("pref-current"),
      cardAi: checked("pref-ai-card"),
      cardDetails: checked("pref-details"),
      ocr: checked("pref-ocr"),
      ocrLanguage: ocrLanguage.validity.valid ? ocrLanguage.value.trim() : appState.settings.ocrLanguage,
      sharing: checked("pref-sharing"),
      shareMinutes:
        duration.value === "custom"
          ? minutes.validity.valid
            ? Number(minutes.value)
            : appState.settings.shareMinutes
          : Number(duration.value),
      sharePort: appState.settings.sharePort,
      shareQr: checked("pref-qr"),
      shareCopy: checked("pref-share-copy"),
      shareExternal: checked("pref-external"),
      model: {
        enabled: checked("pref-model"),
        url: value("pref-model-url").trim(),
        model: value("pref-model-name").trim(),
        cloudConsent: checked("pref-consent"),
        allowSearch: checked("pref-model-search"),
        sendImages: checked("pref-model-images"),
      },
    };
  }
  const samples: Clip[] = [
    {
      id: -1,
      category: 0,
      kind: "text",
      title: "会议备注",
      preview: "周五下午两点评审首页。",
      capturedAt: Date.now(),
      pinned: true,
      source: "TextEdit",
      aiCategory: "会议",
      current: false,
      caption: "11 字符",
    },
    {
      id: -2,
      category: 0,
      kind: "link",
      title: null,
      preview: "https://example.com/guide",
      capturedAt: Date.now() - 600000,
      pinned: false,
      source: "Safari",
      aiCategory: "参考资料",
      current: true,
      caption: "25 字符",
    },
  ];
  const renderSample = () => {
    const old = selected;
    selected = -1;
    byId("sample-cards").innerHTML = samples.map((clip) => clipCard(clip, preferences())).join("");
    sourceArt(byId("sample-cards"));
    updateCardTimes(byId("sample-cards"));
    selected = old;
  };
  renderSample();
  for (const checkbox of dialog.querySelectorAll<HTMLInputElement>(".display-options input"))
    checkbox.onchange = renderSample;
  let pending = Promise.resolve<unknown>(undefined);
  function enqueue(save: () => Promise<void>) {
    pending = pending.then(() => perform(save));
  }
  // Only submit the control being changed. The main window can toggle capture
  // and pinning while a settings window is open.
  const fields: Record<string, keyof Settings> = {
    capture: "capture",
    paste: "autoPaste",
    "desktop-click": "desktopDoubleClick",
    "desktop-restore": "desktopRestoreClipboard",
    top: "alwaysOnTop",
    order: "recentUse",
    placement: "placement",
    retention: "retentionDays",
    source: "cardSource",
    time: "cardTime",
    kind: "cardKind",
    pin: "cardPin",
    current: "cardCurrent",
    "ai-card": "cardAi",
    details: "cardDetails",
    ocr: "ocr",
    "ocr-language": "ocrLanguage",
    sharing: "sharing",
    duration: "shareMinutes",
    minutes: "shareMinutes",
    qr: "shareQr",
    "share-copy": "shareCopy",
    external: "shareExternal",
  };
  const pendingFields = new Map<keyof Settings, object>();
  await listen<Settings>("settings-changed", ({ payload }) => {
    appState.settings = payload;
    if (!pendingFields.has("capture")) input("pref-capture").checked = payload.capture;
    if (!pendingFields.has("alwaysOnTop")) input("pref-top").checked = payload.alwaysOnTop;
  });
  function restoreControl(target: HTMLInputElement | HTMLSelectElement, field: keyof Settings) {
    const value = appState.settings[field];
    if (target instanceof HTMLInputElement && target.type === "checkbox") {
      target.checked = Boolean(value);
      if (target.closest(".display-options")) renderSample();
      if (field === "sharing" || field === "shareExternal") sharingHint();
    } else if (field === "shareMinutes") {
      minutes.value = String(value);
      const custom = !Array.from(duration.options).some((o) => o.value === String(value));
      duration.value = custom ? "custom" : String(value);
      duration.dispatchEvent(new Event("change"));
    } else {
      target.value = field === "desktopDoubleClick" ? (value ? "double" : "single")
        : field === "recentUse" ? (value ? "use" : "copy") : String(value);
      if (target instanceof HTMLSelectElement) target.dispatchEvent(new Event("change"));
      if (field === "ocrLanguage" && preset) {
        const custom = !Array.from(preset.options).some((o) => o.value === value);
        preset.value = custom ? "custom" : String(value);
        byId("ocr-custom").classList.toggle("hidden", !custom);
        // Update the caption without submitting another OCR change.
        preset.dispatchEvent(new Event("sync-caption"));
      }
    }
  }
  form.addEventListener("change", (event) => {
    const target = event.target as HTMLInputElement | HTMLSelectElement;
    if (target === port || !target.closest('[data-settings-pane]:not([data-settings-pane="model"])')) return;
    if (!target.reportValidity() || (target === duration && duration.value === "custom")) return;
    const field = fields[target.id.replace(/^pref-/, "")];
    if (!field) return;
    const draft = { [field]: preferences()[field] };
    pendingFields.set(field, draft);
    enqueue(async () => {
      try {
        await savePreferences(draft);
      } catch (error) {
        if (pendingFields.get(field) !== draft) return;
        const snapshot = await invoke<Snapshot>("snapshot").catch(() => null);
        if (pendingFields.get(field) !== draft) return;
        if (snapshot) appState = snapshot;
        restoreControl(target, field);
        if (field === "capture") {
          const status = !snapshot
            ? (chinese ? "无法确认捕获状态，请重新检查设置" : "Could not verify capture status. Check Settings again.")
            : snapshot.settings.capture
              ? (chinese ? "捕获剪贴板仍然开启" : "Clipboard capture is still on.")
              : (chinese ? "捕获剪贴板仍然关闭" : "Clipboard capture is still off.");
          toast(status + "  " + tr(String(error)), true);
          return;
        }
        throw error;
      } finally {
        if (pendingFields.get(field) === draft) pendingFields.delete(field);
      }
    });
  });
  on("check-port", async () => {
    if (!port.reportValidity()) return;
    if (!port.value) return toast("自动模式将由系统分配端口");
    const [available, used] = await invoke<[number, boolean]>("share_port", { port: Number(port.value) });
    toast(used ? `当前共享正在使用端口 ${available}` : `端口 ${available} 可用`);
  });
  on("save-port", () => {
    if (!port.reportValidity()) return;
    const sharePort = Number(port.value);
    enqueue(async () => {
      await savePreferences({ sharePort });
      byId("applied-port").textContent = String(sharePort || "自动");
      toast("已保存端口设置");
    });
  });
  bindIntelligence(() => appState, savePreferences, toast, enqueue);
  const backupStatus = document.createElement("output");
  backupStatus.className = "backup-status";
  backupStatus.setAttribute("aria-live", "polite");
  byId("settings-import").parentElement!.after(backupStatus);
  async function backup(exporting: boolean) {
    const buttons = ["settings-export", "settings-import"].map((id) => byId<HTMLButtonElement>(id));
    if (buttons.some((button) => button.disabled)) return;
    buttons.forEach((button) => (button.disabled = true));
    try {
      const path = exporting
        ? await save({
            defaultPath: "GGGclip.pastedepotbackup",
            filters: [
              { name: "PasteDepot 备份", extensions: ["pastedepotbackup"] },
              { name: "GGGclip 备份", extensions: ["gggclipbackup"] },
            ],
          })
        : await open({
            multiple: false,
            filters: [
              {
                name: tr("剪贴板备份"),
                extensions: ["gggclipbackup", "gggclipboardbackup", "pastedepotbackup", "pastedepotwinbackup"],
              },
            ],
          });
      if (!path) return;
      backupStatus.textContent = exporting ? "正在导出备份…" : "正在合并备份…";
      backupStatus.setAttribute("aria-busy", "true");
      if (exporting) {
        await invoke("backup_export", { path });
        backupStatus.textContent = "备份已导出";
      } else {
        const [entries, categories] = await invoke<[number, number]>("backup_import", { path });
        appState = await invoke<Snapshot>("snapshot");
        const retention = byId<HTMLSelectElement>("pref-retention");
        const days = String(appState.settings.retentionDays);
        if (!Array.from(retention.options).some((option) => option.value === days))
          retention.add(new Option(tr(`${days} 天`), days));
        retention.value = days;
        // Refresh the custom choice label without submitting a preferences change.
        retention.dispatchEvent(new Event("change"));
        backupStatus.textContent = `已导入 ${entries} 条片段、${categories} 个分类`;
      }
    } catch (error) {
      backupStatus.textContent = String(error);
      throw error;
    } finally {
      buttons.forEach((button) => (button.disabled = false));
      backupStatus.removeAttribute("aria-busy");
    }
  }
  on("settings-export", () => backup(true));
  on("settings-import", () => backup(false));
  on("open-help", () => invoke("open_auxiliary", { pane: "help" }));
  on("open-github", () => invoke("open_link", { url: "https://github.com/gzrcooling/gggclip" }));
  bindGuide(Boolean(appState.guidePending), () => appState, savePreferences, toast);
}

function updateDates(force = true) {
  const { from, until } = filter;
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  const at = (offset: number) => {
    const day = new Date(today);
    day.setDate(day.getDate() + offset);
    return day.getTime();
  };
  const customDay = (id: string, next: boolean) => {
    const value = id === "from" ? customDates.from : customDates.until;
    if (!value) return null;
    const day = new Date(`${value}T00:00:00`);
    if (next) day.setDate(day.getDate() + 1);
    return day.getTime();
  };
  filter.from = filter.until = null;
  if (selectedDate === "custom") {
    filter.from = customDay("from", false);
    filter.until = customDay("until", true);
  } else if (selectedDate) {
    filter.from = at(selectedDate === "today" ? 0 : selectedDate === "yesterday" ? -1 : 1 - Number(selectedDate));
    filter.until = at(selectedDate === "yesterday" ? 0 : 1);
  }
  if (force || from !== filter.from || until !== filter.until) return load(false, true);
}

function openPreview(id = selected) {
  if (id && currentResult(id)) return invoke("open_auxiliary", { pane: "preview", item: id });
}

on("grant-access", () => invoke("open_accessibility"));
on("settings-view", () => invoke("open_auxiliary", { pane: "settings" }));
on("share-view", () => invoke("open_auxiliary", { pane: "sharing", toggle: true }));
on("preview", () => openPreview());
on("clear-selection", () => clearSelection());
on("recall-pins", async () => {
  await invoke("recall_desktop_pins");
  toast("已回收全部桌面片段");
});
on("browser-open", () => {
  if (selected && currentResult(selected)) return invoke("open_clip", { id: selected, reveal: false });
});
on("close-view", () => invoke("hide_panel"));
on("more", () => load(true));
on("capture", (event) =>
  showMenu(
    event,
    [
      [
        appState.settings.capture ? "暂停捕获" : "恢复捕获",
        appState.settings.capture ? "pause" : "play",
        () => savePreferences({ capture: !appState.settings.capture }),
      ],
      [
        appState.appending ? "结束追加复制" : "追加复制",
        "append",
        async () => {
          await invoke("toggle_append");
          await refresh(false);
          renderStatus();
        },
      ],
    ],
    byId("capture")
  )
);
on("always-top", async () => {
  await savePreferences({ alwaysOnTop: !appState.settings.alwaysOnTop });
});
on("smart-search", async (event) => {
  const category = filter.category;
  event.stopPropagation();
  const names = await invoke<string[]>("ai_categories", { category });
  if (category !== filter.category) return;
  const options = ["", ...names];
  const body = options
    .map(
      (name, i) =>
        `<button class="filter-option ${name === (filter.aiCategory ?? "") ? "chosen" : ""}" data-ai="${i}">${icon(i ? "sparkles" : "grid")}<span>${esc(name || "全部智能分类")}</span><span class="filter-check">${icon("check")}</span></button>`
    )
    .join("");
  if (!showPopover(event, body, "filter", byId("smart-search"))) return;
  for (const option of context.querySelectorAll<HTMLButtonElement>("[data-ai]"))
    option.onclick = () => {
      filter.aiCategory = options[Number(option.dataset.ai)];
      dismissPopover(true);
      renderControls();
      void perform(() => load(false, true));
    };
});
function scheduleExpansion() {
  const ticket = ++expansion;
  clearTimeout(relatedTimer);
  const { model } = appState.settings;
  const query = filter.query.trim();
  if (ticket > 1) void invoke("model_related", { query: "" }).catch(() => undefined);
  if (
    !model.enabled ||
    [...query].length < 2 ||
    !(localService(model.url) || (model.cloudConsent && model.allowSearch))
  )
    return;
  relatedTimer = window.setTimeout(async () => {
    if (ticket !== expansion) return;
    try {
      const terms = await invoke<string[]>("model_related", { query });
      if (ticket !== expansion || filter.query.trim() !== query || !terms.length) return;
      related = terms;
      await load(false, true);
    } catch {
      /* Local matches remain available when the service is offline. */
    }
  }, 650);
}
function queueSearch() {
  byId("clear-query").classList.toggle("hidden", !q.value);
  if (filter.query === q.value) return;
  window.clearTimeout(searchTimer);
  filter.query = q.value;
  related = [];
  cardList.inert = true;
  dismissPopover();
  renderStatus();
  scheduleExpansion();
  searchTimer = window.setTimeout(() => void perform(() => load(false, true)), 160);
}

q.oninput = (event) => {
  if (!(event instanceof InputEvent && event.isComposing)) queueSearch();
};
q.addEventListener("compositionend", queueSearch);
on("clear-query", () => {
  q.value = "";
  queueSearch();
  q.focus();
});
byId("types").onclick = (event) => {
  const tab = (event.target as HTMLElement).closest<HTMLButtonElement>("[data-type]");
  if (!tab || filter.kind === tab.dataset.type) return;
  filter.kind = tab.dataset.type ?? "";
  renderControls();
  void perform(() => load(false, true));
};
on("date-control", (event) => {
  const control = byId("date-control");
  if (!showPopover(event, '<div class="date-filter"></div>', "filter", control)) return;
  mountDateFilter(
    context.querySelector<HTMLElement>(".date-filter")!,
    selectedDate,
    customDates,
    (key, range) => {
      selectedDate = key;
      if (range) customDates = range;
      dismissPopover(true);
      refreshFilterLabels();
      void perform(updateDates);
    },
    event.detail === 0
  );
  placePopover(context, control);
});

on("source-control", (event) => {
  const control = byId("source-control");
  if (!showPopover(event, '<div class="source-filter"></div>', "filter", control)) return;
  sourceMenu = mountSourceFilter(
    context.querySelector(".source-filter")!,
    filter,
    sources,
    () => {
      refreshFilterLabels();
      void perform(() => load(false, true));
    },
    () => dismissPopover(true)
  );
  placePopover(context, control);
});
let scrollFrame = 0,
  lastTop = 0,
  lastScroll = 0;
history.onscroll = () => {
  const now = performance.now();
  if (Math.abs(history.scrollTop - lastTop) > Math.max(64, 2 * (now - lastScroll))) deferCardDecoding();
  lastTop = history.scrollTop;
  lastScroll = now;
  if (!scrollFrame)
    scrollFrame = requestAnimationFrame(() => {
      scrollFrame = 0;
      if (appState && drawnStart !== cardRange().start) renderCards();
    });
  if (more && history.scrollHeight - history.scrollTop - history.clientHeight < 250) void perform(() => load(true));
};
// Use a matched down/up pair for WKWebView versions without auxclick.
// Suppress browser auto-scroll / primary selection and never pin a recycled row.
let middlePress: { id: number; x: number; y: number } | undefined;
const plainMiddle = (e: MouseEvent) => e.button === 1 && !e.altKey && !e.ctrlKey && !e.shiftKey && !e.metaKey;
cardList.addEventListener("mousedown", (event) => {
  middlePress = undefined;
  if (event.button !== 1) return;
  const card = (event.target as Element).closest<HTMLElement>("[data-clip]");
  if (!card) return;
  // Even Shift+middle can start Windows autoscroll and consume the next press.
  event.preventDefault();
  if (!plainMiddle(event)) return;
  const id = Number(card.dataset.clip);
  if (currentResult(id)) middlePress = { id, x: event.clientX, y: event.clientY };
});
window.addEventListener("mouseup", (event) => {
  const down = middlePress;
  middlePress = undefined;
  if (!down || !plainMiddle(event)) return;
  event.preventDefault();
  const card = (event.target as Element)?.closest?.<HTMLElement>("[data-clip]");
  if (
    card &&
    cardList.contains(card) &&
    down.id === Number(card.dataset.clip) &&
    Math.hypot(event.clientX - down.x, event.clientY - down.y) <= 6
  )
    void perform(() => pinToDesktop(down.id, "toggle"));
});
window.addEventListener("blur", () => {
  middlePress = undefined;
  pasteOnRelease = undefined;
});
cardList.addEventListener("auxclick", (event) => {
  if (event.button === 1) event.preventDefault();
});
const multiClick = (event: MouseEvent) => (mac ? event.metaKey : event.ctrlKey);
cardList.onclick = (event) => {
  if (event.button !== 0) return;
  const card = (event.target as HTMLElement).closest<HTMLElement>("[data-clip]");
  if (card) {
    const id = Number(card.dataset.clip);
    if (!currentResult(id)) return;
    select(id, multiClick(event));
    const focus = selected ? byId(`clip-${selected}`) : null;
    (focus ?? card).focus({ preventScroll: true });
  }
};
cardList.ondblclick = (event) => {
  if (event.button !== 0 || multiClick(event)) return;
  const card = (event.target as HTMLElement).closest<HTMLElement>("[data-clip]");
  if (card) void perform(() => copySelected(true, Number(card.dataset.clip)));
};
cardList.oncontextmenu = (event) => {
  const card = (event.target as HTMLElement).closest<HTMLElement>("[data-clip]");
  if (card) menuFor(event, Number(card.dataset.clip));
};
const categoryDrop = isAuxiliary
  ? null
  : bindCategoryDrop(cardList, {
      current: (id) => (currentResult(id) ? clips.find((clip) => clip.id === id) : undefined),
      selection: (id) => (picked.length > 1 && picked.includes(id) ? { ids: [...picked] } : undefined),
      categories: () => appState.categories,
      report: toast,
    });

document.addEventListener("click", (event) => {
  if (!context.contains(event.target as Node)) dismissPopover();
});
window.addEventListener("resize", () => dismissPopover());
window.addEventListener("blur", () => dismissPopover());
context.addEventListener("focusout", (event) => {
  if (event.relatedTarget && !context.contains(event.relatedTarget as Node) && event.relatedTarget !== popoverTrigger)
    dismissPopover();
});
// Keep focus here until Enter is released. A held Enter must never repeat
// into the destination chat after the paste command switches applications.
function queuePaste(event: KeyboardEvent, automatic = true) {
  if (event.repeat || event.isComposing || event.keyCode === 229 || pastingSelection || !resultsReady()) return;
  if (!event.ctrlKey && !event.metaKey && !event.shiftKey && !event.altKey) pasteOnRelease = { ids: [...picked], automatic };
}
document.addEventListener("keyup", (event) => {
  if (event.key !== "Enter" || !pasteOnRelease) return;
  const { ids, automatic } = pasteOnRelease;
  pasteOnRelease = undefined;
  if (event.defaultPrevented || event.isComposing || dialog.open || !context.classList.contains("hidden")) return;
  if (sameSelection(ids)) void perform(() => pasteSelection(automatic));
});
document.addEventListener("keydown", (event) => {
  if (!event.repeat) pasteOnRelease = undefined;
  if (pane === "preview" || event.defaultPrevented || event.isComposing || event.keyCode === 229) return;
  const modifier = mac ? event.metaKey : event.ctrlKey;
  if (dialog.open) {
    if (event.key === "Escape" && isAuxiliary) {
      event.preventDefault();
      dialog.close();
      return;
    }
    return;
  }
  if (!context.classList.contains("hidden")) {
    if (event.key === "Escape") {
      event.preventDefault();
      dismissPopover(true);
    } else if (
      ["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key) &&
      !(event.target as HTMLElement).matches("input,select,textarea")
    ) {
      const group = (event.target as HTMLElement).closest(".nested-menu") ?? context.firstElementChild!;
      const buttons = [...group.querySelectorAll<HTMLButtonElement>("button:not(:disabled):not(.hidden)")];
      if (buttons.length) {
        event.preventDefault();
        const index = buttons.indexOf(document.activeElement as HTMLButtonElement);
        const next =
          event.key === "Home"
            ? 0
            : event.key === "End"
              ? buttons.length - 1
              : index < 0
                ? event.key === "ArrowUp"
                  ? buttons.length - 1
                  : 0
                : (index + (event.key === "ArrowUp" ? -1 : 1) + buttons.length) % buttons.length;
        buttons[next].focus();
      }
    }
    return;
  }
  if (modifier && event.key === ",") {
    event.preventDefault();
    if (!event.repeat) void perform(() => invoke("open_auxiliary", { pane: "settings" }));
    return;
  }
  const typing = (event.target as HTMLElement).matches("input,textarea,select,[contenteditable]");
  if (modifier && event.key.toLowerCase() === "f") {
    event.preventDefault();
    q.focus();
    q.select();
  } else if (event.key === "Escape") {
    event.preventDefault();
    if (selecting) clearSelection();
    else void perform(() => invoke("hide_panel"));
  } else if (!resultsReady()) {
    return;
  } else if (
    picked.length > 1 &&
    modifier &&
    event.key.toLowerCase() === "c" &&
    (!typing || (event.target === q && !q.value))
  ) {
    event.preventDefault();
    if (!event.repeat && !event.shiftKey && !event.altKey && !pastingSelection)
      void perform(async () => toast(await invoke<string>("copy_selection", { ids: [...picked] })));
  } else if (
    event.key === "Enter" &&
    picked.length > 1 &&
    (!typing || event.target === q) &&
    !(event.target as HTMLElement).closest("button")
  ) {
    event.preventDefault();
    queuePaste(event);
  } else if (
    (!typing || (event.target === q && ["ArrowUp", "ArrowDown"].includes(event.key))) &&
    ["ArrowDown", "ArrowUp", "ArrowLeft", "ArrowRight"].includes(event.key) &&
    clips.length
  ) {
    event.preventDefault();
    const index = clips.findIndex((clip) => clip.id === selected);
    const step = event.key === "ArrowUp" || event.key === "ArrowLeft" ? -1 : 1;
    const key = resultKey;
    void perform(async () => {
      if (index + step >= clips.length && more) await load(true);
      if (key !== queryKey() || !clips.length) return;
      const target = Math.max(0, Math.min(clips.length - 1, index + step));
      const clip = clips[target];
      const y = Math.floor(target / columns()) * rowPitch;
      if (y < history.scrollTop) history.scrollTop = y;
      else if (y + rowPitch > history.scrollTop + history.clientHeight)
        history.scrollTop = y + rowPitch - history.clientHeight;
      select(clip.id);
      if (!byId(`clip-${clip.id}`)) renderCards();
      if (event.target !== q) byId(`clip-${clip.id}`)?.focus({ preventScroll: true });
    });
  } else if (
    selected &&
    (!typing || (event.target === q && !q.value)) &&
    event.key === " " &&
    !event.ctrlKey &&
    !event.metaKey &&
    !event.altKey &&
    !event.shiftKey &&
    !(event.target as HTMLElement).closest("button")
  ) {
    event.preventDefault();
    if (!event.repeat) void perform(() => openPreview());
  } else if (
    (!typing || (event.target === q && event.key === "Enter")) &&
    !(event.target as HTMLElement).closest("button") &&
    selected
  ) {
    if (
      event.key === "Enter" ||
      ["Delete", "Backspace"].includes(event.key) ||
      (modifier && event.key.toLowerCase() === "c")
    ) {
      event.preventDefault();
      if (event.repeat) return;
      if (event.key === "Enter") {
        const clip = clips.find((clip) => clip.id === selected);
        if (modifier && clip?.kind === "link") void perform(() => invoke("open_clip", { id: selected, reveal: false }));
        else void perform(() => copySelected(true));
      }
      if (["Delete", "Backspace"].includes(event.key)) {
        if (picked.length > 1) toast(chinese ? "请单选要删除的卡片" : "Select a single card to delete it");
        else deleteClip(selected);
      }
      if (event.key.toLowerCase() === "c") void perform(() => copySelected());
    }
  }
});

async function initialize() {
  await listen<number[]>(
    "desktop-pins-changed",
    ({ payload }) => {
      desktopRevision++;
      updateDesktopPins(payload);
    },
    { target: { kind: "WebviewWindow", label: "main" } }
  );
  if (!chinese) void invoke("english_menu").catch(() => undefined);
  await listen<Settings>("settings-changed", ({ payload }) => {
    if (appState) appState.settings = payload;
  });
  await refresh();
  void startShareMonitor(() => renderCards());
  window.setInterval(() => {
    if (appState.appending) renderStatus();
  }, 1000);
  await listen<[number, "edit" | "rename"]>(
    "desktop-pin-editor",
    ({ payload: [id, action] }) => {
      if (dialog.open) return toast("请先完成当前编辑", true);
      void perform(async () => {
        if (action === "edit") return editText(id, true);
        const detail = await invoke<Detail>("detail", { id });
        if (!dialog.open) renameClip(detail.clip);
      });
    },
    { target: { kind: "WebviewWindow", label: "main" } }
  );
  await listen<string>("app-error", ({ payload }) => toast(payload, true));
  await listen<[number, number]>("edited-clip", ({ payload: [old, id] }) => {
    if (selected === old) selected = id;
    if (picked.includes(old)) picked = [...new Set(picked.map((item) => (item === old ? id : item)))];
  });
  void getVersion()
    .then((version) => {
      byId("app-version").textContent = `v${version}`;
      byId("app-version").title = `运行版本 ${version}`;
    })
    .catch(() => undefined);
  const checkDay = () => {
    if (selectedDate) void perform(() => updateDates(false));
    updateCardTimes(cardList);
  };
  window.setInterval(checkDay, 30000);
  await listen("history-changed", () => {
    window.clearTimeout(refreshTimer);
    refreshTimer = window.setTimeout(() => void perform(() => refresh()), 160);
  });
  await listen("panel-shown", () => {
    checkDay();
    if (appState.settings.recentUse && !filter.category && !selecting) {
      picked = [];
      history.scrollTop = 0;
      selected = clips[0]?.id ?? null;
    }
    void perform(() => refresh());
    if (!dialog.open) q.focus({ preventScroll: true });
  });
  new ResizeObserver(() => {
    if (appState) renderSidebar();
  }).observe(byId("categories"));
  new ResizeObserver(() => {
    if (appState) renderCards();
  }).observe(history);
  q.focus({ preventScroll: true });
  await categoryDrop?.listen();
}
async function initializeAuxiliary() {
  if (pane === "preview") {
    const { initializePreview } = await import("./preview");
    return initializePreview(toast, sourceArt, cardDate);
  }
  appState = await invoke<Snapshot>("snapshot");
  if (pane === "settings") {
    await showSettings();
  }
  if (pane === "sharing") await mountSharing(dialog, appState.settings, toast, params.get("share") ?? undefined);
}
installLocalization();
void perform(isAuxiliary ? initializeAuxiliary : initialize);

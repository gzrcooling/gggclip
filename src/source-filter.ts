import { sourceApp, sourceArt } from "./cards";
import { chinese, tr } from "./i18n";
import type { Filter } from "./types";
import { esc, icon, iconButton } from "./ui";
import "./source-filter.css";

export type SourceGroup = { id: string; name: string; ids: string[] };

const normalize = (value: string) => value.trim().normalize("NFKC").toLowerCase();

// Earlier versions sometimes stored an app's name as its ID. Keep those
// records searchable and prefer the actual app ID for the icon.
export function groupSources(rows: [string, string][]) {
  const groups = new Map<string, SourceGroup>();
  for (const [id, label] of rows) {
    const name = label.trim() || id;
    const key = normalize(name);
    const group = groups.get(key);
    if (!group) groups.set(key, { id, name, ids: [id] });
    else {
      group.ids.push(id);
      if (group.id === group.name && id !== name) {
        group.id = id;
        group.name = name;
      }
    }
  }
  return [...groups.values()];
}

// Reconcile new captures, changes of ID casing and removal of a group's
// primary ID without dropping other selections or retaining stale aliases.
export function syncSources(filter: Filter, groups: SourceGroup[]) {
  if (!filter.sourceIds.length) return;
  const current = new Set(filter.sourceIds.map((id) => id.toLowerCase()));
  filter.sourceIds = groups
    .filter((group) => group.ids.some((id) => current.has(id.toLowerCase())))
    .flatMap((group) => group.ids);
}

function selectedGroups(filter: Filter, groups: SourceGroup[]) {
  if (!filter.sourceIds.length) return [];
  const selected = new Set(filter.sourceIds);
  return groups.filter((group) => selected.has(group.id));
}

const countLabel = (count: number) => (chinese ? `已选 ${count} 项` : `${count} selected`);

export function renderSourceControl(control: HTMLElement, filter: Filter, groups: SourceGroup[]) {
  const selected = selectedGroups(filter, groups);
  const names = selected.map((g) => g.name);
  if (filter.includeUnknown) names.unshift(tr("未知来源"));
  const count = names.length;
  const single = count === 1 ? selected[0] : undefined;
  const label = count > 1 ? countLabel(count) : (names[0] ?? tr("来源 App"));
  const title = count > 1 ? names.slice(0, 8).join(chinese ? "、" : ", ") + (count > 8 ? "…" : "") : label;
  const id = single?.id ?? (count === 1 ? "__unknown" : "");
  control.classList.toggle("active", count > 0);
  control.classList.toggle("many-sources", count >= 100);
  if (control.dataset.source === id && control.title === title && control.textContent?.trim() === label) return;
  control.dataset.source = id;
  control.innerHTML =
    (single ? sourceApp(label, single.id) : icon("app") + `<span>${esc(label)}</span>`) + icon("chevron");
  control.title = title;
  control.setAttribute("aria-label", tr("按来源 App 筛选") + (chinese ? "，" : ", ") + label);
  if (single) sourceArt(control);
}

function option(id: string, name: string, glyph?: string) {
  return `<button type="button" class="filter-option" data-option="${esc(id)}" title="${esc(name)}">
    ${glyph ? icon(glyph) + `<span>${esc(name)}</span>` : sourceApp(name, id)}
    <span class="filter-check">${icon("check")}</span></button>`;
}

export function mountSourceFilter(
  root: HTMLElement,
  filter: Filter,
  groups: SourceGroup[],
  change: () => void,
  close: () => void
) {
  root.innerHTML = `<div class="filter-title"><span>${icon("app")}</span>${tr("来源 App")}
      <small aria-live="polite"></small><button type="button" class="source-done">${tr("完成")}</button></div>
    <div class="search source-search">${icon("search")}
      <input type="search" id="source-search" aria-label="${tr("搜索来源")}" placeholder="${tr("搜索来源")}" autocomplete="off" spellcheck="false">
      ${iconButton("clear-source-search", tr("清除搜索"), "closeCircle", "hidden")}</div>
    <div class="filter-options">${option("", tr("全部来源"), "grid")}${option("__unknown", tr("未知来源"), "help")}</div>
    <div class="source-options"><div class="source-window" role="list"></div></div>
    <p class="muted hidden" role="status"></p>`;
  const search = root.querySelector<HTMLInputElement>("#source-search")!;
  const clear = root.querySelector<HTMLButtonElement>("#clear-source-search")!;
  const list = root.querySelector<HTMLElement>(".source-options")!;
  const content = list.querySelector<HTMLElement>(".source-window")!;
  const empty = root.querySelector<HTMLElement>(".muted")!;
  const count = root.querySelector("small")!;
  const all = root.querySelector<HTMLButtonElement>('[data-option=""]')!;
  const unknown = root.querySelector<HTMLButtonElement>('[data-option="__unknown"]')!;
  // Avoid resolving icons for hundreds of hidden entries on every open.
  const icons = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        icons.unobserve(entry.target);
        sourceArt(entry.target);
      }
    },
    { root: list, rootMargin: "50px" }
  );
  // Retain ordinary Tab navigation for short lists. A long list only needs
  // the eight visible rows, a buffer on each edge and the active button.
  const pitch = 29; // .filter-option height + 2px gap
  const buffer = 4;
  const mounted = new Map<number, HTMLButtonElement>();
  let ordered: SourceGroup[] = [];
  let matches: SourceGroup[] = [];
  let selected = new Set(filter.sourceIds);
  const searchable = new WeakMap<SourceGroup, string>();

  function mark(button: HTMLButtonElement, checked: boolean) {
    button.classList.toggle("chosen", checked);
    button.setAttribute("aria-pressed", String(checked));
  }
  function refreshChecks() {
    selected = new Set(filter.sourceIds);
    const total = selectedGroups(filter, groups).length + Number(filter.includeUnknown);
    for (const [index, button] of mounted) mark(button, selected.has(matches[index].id));
    mark(unknown, filter.includeUnknown);
    mark(all, total === 0);
    count.textContent = total ? countLabel(total) : "";
  }

  function draw() {
    const virtual = matches.length > 200;
    const start = virtual ? Math.max(0, Math.floor(list.scrollTop / pitch) - buffer) : 0;
    const end = virtual ? Math.min(matches.length, start + 8 + 2 * buffer) : matches.length;
    for (const [index, button] of mounted) {
      if ((index >= start && index < end) || button === document.activeElement) continue;
      icons.unobserve(button);
      button.parentElement!.remove();
      mounted.delete(index);
    }
    // Keep overlapping rows mounted, including their loaded icons and focus.
    let next = content.firstElementChild as HTMLElement | null;
    for (let i = start; i < end; i++) {
      while (next && Number(next.dataset.index) < i) next = next.nextElementSibling as HTMLElement | null;
      if (mounted.has(i)) continue;
      const group = matches[i];
      const row = document.createElement("div");
      row.setAttribute("role", "listitem");
      row.setAttribute("aria-setsize", String(matches.length));
      row.setAttribute("aria-posinset", String(i + 1));
      row.dataset.index = String(i);
      row.style.top = i * pitch + "px";
      row.innerHTML = option(group.id, group.name);
      const button = row.firstElementChild as HTMLButtonElement;
      mark(button, selected.has(group.id));
      button.onclick = () => {
        const checked = selected.has(group.id);
        for (const id of group.ids) {
          if (checked) selected.delete(id);
          else selected.add(id);
        }
        filter.sourceIds = [...selected];
        refreshChecks();
        change();
      };
      content.insertBefore(row, next);
      mounted.set(i, button);
      icons.observe(button);
    }
  }
  list.onscroll = draw;

  function applySearch(scroll = 0) {
    const term = normalize(search.value);
    matches = term ? ordered.filter((group) => {
      let text = searchable.get(group);
      if (text === undefined) {
        text = normalize([group.name, ...group.ids].join("\n"));
        searchable.set(group, text);
      }
      return text.includes(term);
    }) : ordered;
    clear.classList.toggle("hidden", !search.value);
    list.classList.toggle("hidden", !matches.length);
    empty.classList.toggle("hidden", !!matches.length);
    empty.textContent = tr(groups.length ? "没有匹配的来源" : "当前分类没有已知的来源 App");
    icons.disconnect();
    mounted.clear();
    content.replaceChildren();
    content.style.height = Math.max(0, matches.length * pitch - 2) + "px";
    list.scrollTop = scroll;
    draw();
  }
  function update(next: SourceGroup[]) {
    const active = content.contains(document.activeElement) ? (document.activeElement as HTMLElement).dataset.option : null;
    groups = next;
    // Keep checked apps together on open, but never move a row under the
    // pointer between consecutive clicks.
    selected = new Set(filter.sourceIds);
    ordered = selected.size
      ? [...groups].sort((a, b) => Number(selected.has(b.id)) - Number(selected.has(a.id)))
      : groups;
    applySearch(list.scrollTop);
    refreshChecks();
    if (active) {
      const index = matches.findIndex((group) => group.id === active);
      if (index >= 0) focusRow(index);
      else search.focus({ preventScroll: true });
    }
  }
  function focusRow(index: number) {
    const y = index * pitch;
    if (y < list.scrollTop) list.scrollTop = y;
    else if (y + pitch - 2 > list.scrollTop + list.clientHeight) list.scrollTop = y + pitch - 2 - list.clientHeight;
    draw();
    mounted.get(index)?.focus({ preventScroll: true });
  }

  // The shared popover keyboard handler sees only mounted buttons. Resolve
  // the full logical order here, including the fixed controls above the list.
  root.onkeydown = (event) => {
    if (matches.length <= 200 || event.defaultPrevented || event.isComposing || event.keyCode === 229) return;
    const target = event.target as HTMLElement;
    const { key } = event;
    if (target === search || !["ArrowUp", "ArrowDown", "Home", "End", "Tab"].includes(key)) return;
    const fixed = [...root.querySelectorAll<HTMLButtonElement>("button:not(.hidden)")].filter((b) => !list.contains(b));
    const current = content.contains(target)
      ? fixed.length + Number(target.parentElement!.dataset.index)
      : fixed.indexOf(target as HTMLButtonElement);
    if (current < 0) return;
    const size = fixed.length + matches.length;
    const previous = key === "ArrowUp" || (key === "Tab" && event.shiftKey);
    const index = key === "Home" ? 0 : key === "End" ? size - 1 : current + (previous ? -1 : 1);
    if (key === "Tab" && (index < fixed.length || index >= size)) return;
    event.preventDefault();
    const next = (index + size) % size;
    if (next < fixed.length) fixed[next].focus();
    else focusRow(next - fixed.length);
  };
  all.onclick = () => {
    filter.sourceIds = [];
    filter.includeUnknown = false;
    search.value = "";
    applySearch();
    refreshChecks();
    change();
  };
  unknown.onclick = () => {
    filter.includeUnknown = !filter.includeUnknown;
    refreshChecks();
    change();
  };
  root.querySelector<HTMLButtonElement>(".source-done")!.onclick = close;
  search.oninput = () => applySearch();
  clear.onclick = () => {
    search.value = "";
    applySearch();
    search.focus();
  };
  search.onkeydown = (event) => {
    if (event.isComposing || event.keyCode === 229) return;
    if (matches.length && event.key === "ArrowDown") {
      event.preventDefault();
      focusRow(0);
    } else if (event.key === "Enter") {
      event.preventDefault();
      if (!event.repeat && search.value.trim() && matches.length) {
        list.scrollTop = 0;
        draw();
        mounted.get(0)?.click();
      }
    }
  };
  update(groups);
  search.focus({ preventScroll: true });
  return { update, destroy: () => icons.disconnect() };
}

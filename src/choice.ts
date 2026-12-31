import { esc, icon } from "./ui";
import "./choice.css";

// Position the outer shell so its arrow stays on the trigger, even at a window
// edge. Only the inner list scrolls, leaving the arrow and shadow unclipped.
export function placePopover(panel: HTMLElement, anchor: HTMLElement | MouseEvent) {
  const edge = 8;
  const point = anchor instanceof MouseEvent;
  const rect = point
    ? new DOMRect(anchor.clientX, Math.max(edge, Math.min(anchor.clientY, innerHeight - edge)))
    : anchor.getBoundingClientRect();
  const gap = point ? 0 : 9;
  const x = rect.left + rect.width / 2;
  const above = rect.top - gap - edge;
  const below = innerHeight - rect.bottom - gap - edge;
  panel.style.removeProperty("--panel-space");
  panel.style.left = "0";
  const opensUp = panel.offsetHeight > below && above > below;
  const space = Math.max(0, (opensUp ? above : below) - 2);
  panel.style.setProperty("--panel-space", `${Math.floor(space)}px`);
  const width = panel.offsetWidth;
  const left = Math.max(edge, Math.min(x - (point ? 0 : width / 2), innerWidth - width - edge));
  const top = opensUp ? rect.top - gap - panel.offsetHeight : rect.bottom + gap;
  panel.style.left = `${Math.round(left)}px`;
  panel.style.top = `${Math.round(top)}px`;
  if (!point) {
    panel.dataset.side = opensUp ? "above" : "below";
    panel.style.setProperty("--panel-tip", `${Math.round(Math.max(17, Math.min(x - left, width - 17)))}px`);
  } else {
    delete panel.dataset.side;
  }
}

let opened: { trigger: HTMLButtonElement; panel: HTMLElement; items: HTMLElement[]; anchor: DOMRect } | undefined;

function closeChoice() {
  if (!opened) return;
  const { trigger, panel, items } = opened;
  opened = undefined;
  items.length = 0;
  trigger.setAttribute("aria-expanded", "false");
  trigger.removeAttribute("aria-controls");
  trigger.removeAttribute("aria-activedescendant");
  panel.remove();
}

function outside(event: Event) {
  if (!opened) return;
  const target = event.target as Node;
  const control = opened.trigger.closest("label") ?? opened.trigger;
  if (control.contains(target) || opened.panel.contains(target)) return;
  if (event.type === "scroll") {
    // A scroll into view can be dispatched after the click that opened
    // the list. Only dismiss if the control has actually moved since then.
    const now = opened.trigger.getBoundingClientRect();
    if (now.x === opened.anchor.x && now.y === opened.anchor.y) return;
  }
  closeChoice();
}

document.addEventListener("pointerdown", outside, true);
document.addEventListener("focusin", outside);
document.addEventListener("scroll", outside, true);
document.addEventListener("close", outside, true);
window.addEventListener("resize", closeChoice);
window.addEventListener("blur", closeChoice);

function enhance(select: HTMLSelectElement) {
  const label = select.closest("label");
  const more = select.id === "category-more";
  const title = select.getAttribute("aria-label") ?? label?.firstChild?.textContent?.trim() ?? "";
  const trigger = document.createElement("button");
  trigger.type = "button";
  trigger.id = `${select.id}-trigger`;
  trigger.className = "choice-trigger";
  trigger.setAttribute("role", "combobox");
  trigger.setAttribute("aria-label", title);
  trigger.setAttribute("aria-haspopup", "listbox");
  trigger.setAttribute("aria-expanded", "false");

  // Keep form values, validation and change listeners on the original control.
  select.hidden = true;
  select.setAttribute("aria-hidden","true");
  select.tabIndex = -1;
  if (more) trigger.classList.add("category-more");
  if (more && label) label.replaceWith(select, trigger);
  else {
    if (label) {
      label.htmlFor = trigger.id;
      label.addEventListener("mousedown", (event) => event.preventDefault());
    }
    select.before(trigger);
  }
  function sync() {
    const option = select.selectedOptions[0];
    const value = option?.label ?? "";
    const glyph = !more && option?.dataset.icon;
    trigger.disabled = select.disabled || !select.options.length;
    trigger.title = more ? title : value;
    trigger.innerHTML = `${glyph ? icon(glyph) : ""}<span>${esc(more ? "更多" : value)}</span>${icon("chevron")}`;
  }
  sync();
  select.addEventListener("change", sync);
  select.addEventListener("sync-caption", sync);

  const items: HTMLElement[] = [];
  let active = 0;
  let prefix = "";
  let lastKey = 0;

  function highlight(index: number, scroll = true) {
    if (!opened || !items.length) return;
    items[active]?.classList.remove("highlighted");
    active = (index + items.length) % items.length;
    const item = items[active];
    item.classList.add("highlighted");
    trigger.setAttribute("aria-activedescendant", item.id);
    if (!scroll) return;
    // Scrolling the option into view must not move the parent settings form.
    const list = item.parentElement!;
    const top = item.offsetTop - 6;
    const bottom = item.offsetTop + item.offsetHeight + 6;
    if (top < list.scrollTop) list.scrollTop = top;
    else if (bottom > list.scrollTop + list.clientHeight) list.scrollTop = bottom - list.clientHeight;
  }

  function choose(item: HTMLElement) {
    closeChoice();
    trigger.focus({ preventScroll: true });
    const index = Number(item.dataset.index);
    if (select.selectedIndex === index) return;
    select.selectedIndex = index;
    select.dispatchEvent(new Event("input", { bubbles: true }));
    select.dispatchEvent(new Event("change", { bubbles: true }));
  }

  function show() {
    closeChoice();
    trigger.focus({ preventScroll: true });
    const panel = document.createElement("div");
    panel.className = "panel-popover choice-popover";
    const list = document.createElement("div");
    list.className = "panel-popover-body choice-list";
    list.id = `${select.id}-list`;
    list.setAttribute("role", "listbox");
    list.setAttribute("aria-label", title);
    panel.onmousedown = (event) => event.preventDefault();
    for (const option of select.options) {
      if (option.hidden || (more && !option.value)) continue;
      const item = document.createElement("div");
      item.id = `${list.id}-${option.index}`;
      item.className = "choice-option";
      item.dataset.index = String(option.index);
      item.setAttribute("role", "option");
      item.setAttribute("aria-selected", String(option.selected));
      const glyph = option.dataset.icon;
      item.innerHTML = `${glyph ? icon(glyph) : ""}<span>${esc(option.label)}</span>${more ? "" : icon("check")}`;
      if (option.disabled) item.setAttribute("aria-disabled", "true");
      else {
        const index = items.length;
        items.push(item);
        item.onpointermove = () => { if (index !== active) highlight(index, false); };
        item.onclick = () => choose(item);
      }
      list.append(item);
    }
    if (!items.length) return;
    panel.append(list);
    // A modal dialog makes everything outside its own subtree inert.
    (trigger.closest("dialog") ?? document.body).append(panel);
    trigger.setAttribute("aria-expanded", "true");
    trigger.setAttribute("aria-controls", list.id);
    opened = { trigger, panel, items, anchor: trigger.getBoundingClientRect() };
    placePopover(panel, trigger);
    prefix = "";
    highlight(Math.max(0, items.findIndex((item) => item.getAttribute("aria-selected") === "true")));
  }

  trigger.onclick = () => opened?.trigger === trigger ? closeChoice() : show();
  trigger.onkeydown = (event) => {
    if (event.isComposing || event.metaKey || event.ctrlKey) return;
    const expanded = opened?.trigger === trigger;
    const key = event.key;
    if (key === "Tab") { if (expanded) closeChoice(); return; }
    if (expanded && (key === "ArrowLeft" || key === "ArrowRight")) return event.stopPropagation();
    if (!expanded && key === "Escape") return;
    const typeAhead = key.length === 1 && key !== " " && !event.altKey;
    if (!typeAhead && !["ArrowDown", "ArrowUp", "Home", "End", "Escape", "Enter", " "].includes(key)) return;
    event.preventDefault();
    event.stopPropagation();
    if (key === "Escape" || (expanded && event.altKey && key === "ArrowUp")) return closeChoice();
    if (!expanded) show();
    if (opened?.trigger !== trigger) return;
    if (key === "Home") highlight(0);
    else if (key === "End") highlight(items.length - 1);
    else if (typeAhead) {
      const char = key.toLocaleLowerCase();
      prefix = event.timeStamp - lastKey < 600 && prefix !== char ? prefix + char : char;
      lastKey = event.timeStamp;
      const start = prefix.length > 1 ? active : active + 1;
      for (let i = 0; i < items.length; i++) {
        const index = (start + i) % items.length;
        const label = select.options[Number(items[index].dataset.index)].label;
        if (label.toLocaleLowerCase().startsWith(prefix)) {
          highlight(index);
          break;
        }
      }
    } else if (expanded) {
      if (key === "ArrowDown") highlight(active + 1);
      else if (key === "ArrowUp") highlight(active - 1);
      else if (!event.repeat) choose(items[active]);
    }
  };
}

export function enhanceChoices(root: ParentNode) {
  if (opened && !opened.trigger.isConnected) closeChoice();
  for (const select of root.querySelectorAll<HTMLSelectElement>("select:not([hidden]):not([multiple])")) enhance(select);
}

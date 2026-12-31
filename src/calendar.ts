import { systemLocale } from "./i18n";
import { button, icon } from "./ui";
import "./calendar.css";

export const dateOptions = [["","不限日期"],["today","今天"],["yesterday","昨天"],["7","最近 7 天"],["30","最近 30 天"]];

type DateRange = { from: string; until: string };
const titles = { from: "开始日期", until: "结束日期" };
const weekdays = [..."日一二三四五六"];
const fullDate = new Intl.DateTimeFormat("zh-CN", { dateStyle: "full" });

function firstWeekday() {
  if (!Intl.Locale) return 1;
  const locale = new Intl.Locale(systemLocale) as Intl.Locale & {
    getWeekInfo?(): { firstDay: number };
    weekInfo?: { firstDay: number };
  };
  return (locale.getWeekInfo?.().firstDay ?? locale.weekInfo?.firstDay ?? 1) % 7;
}

// Keep calendar arithmetic in local time. UTC serialization can shift the selected day.
function localDay(year: number, month: number, day: number) {
  const value = new Date();
  value.setHours(12, 0, 0, 0);
  value.setFullYear(year, month, day);
  return value;
}

function dayKey(date: Date) {
  const two = (n: number) => String(n).padStart(2, "0");
  return `${String(date.getFullYear()).padStart(4, "0")}-${two(date.getMonth()+1)}-${two(date.getDate())}`;
}

function shiftMonths(date: Date, step: number) {
  const year = date.getFullYear(), month = date.getMonth() + step;
  const last = localDay(year, month + 1, 0).getDate();
  return localDay(year, month, Math.min(date.getDate(), last));
}

function arrow(action: string, label: string) {
  return `<button type="button" class="calendar-arrow" data-nav="${action}" aria-label="${label}">${icon("chevron")}</button>`;
}

export function mountDateFilter(root: HTMLElement, selected: string, dates: DateRange,
  onPick: (key: string, range?: DateRange) => void, keyboard: boolean) {
  const range = selected === "custom" ? { ...dates } : { from: "", until: "" };
  const first = firstWeekday();
  let editing: keyof DateRange | null = null;
  let cursor = new Date();
  let months = false;

  function focus(selector: string) {
    root.querySelector<HTMLButtonElement>(selector)?.focus({ preventScroll: true });
  }

  function field(edge: keyof DateRange) {
    const value = range[edge] ? new Date(`${range[edge]}T12:00:00`) : null;
    const label = value ? value.toLocaleDateString("zh-CN") : "选择日期";
    return `<button type="button" class="date-field" data-edge="${edge}" aria-label="${titles[edge]}，${value ? fullDate.format(value) : label}">
      <span>${titles[edge]}</span><span class="${value ? "has-date" : ""}">${label}${icon("calendar")}</span></button>`;
  }

  function showRange() {
    const options = dateOptions.map(([key, label]) => `<button type="button" class="filter-option ${key === selected ? "chosen" : ""}"
      data-option="${key}" aria-pressed="${key === selected}"><span>${label}</span><span class="filter-check">${icon("check")}</span></button>`);
    const ready = range.from && range.until;
    root.innerHTML = `<div class="filter-title"><span>${icon("calendar")}</span>日期范围</div>
      <div class="filter-options date-presets">${options.join("")}</div>
      <div class="date-range"><strong>自定义范围</strong>
        <div class="date-fields">${field("from")}${field("until")}</div>
        ${!ready ? "" : range.from > range.until
          ? '<p role="alert">结束日期须等于或晚于开始日期。</p>'
          : button("apply-dates", "应用日期范围", undefined, "accent")}
      </div>`;
    if (editing) focus(`[data-edge="${editing}"]`);
    else if (keyboard) focus(selected === "custom" ? "[data-edge=from]" : ".chosen");
    editing = null;
  }

  function monthGrid(year: number, month: number) {
    return Array.from({ length: 12 }, (_, i) => `<button type="button" data-month="${i}"
      aria-label="${year}年${i+1}月" aria-pressed="${month === i}" tabindex="${month === i ? 0 : -1}">${i+1}月</button>`).join("");
  }

  function dayGrid(year: number, month: number, active: string) {
    const offset = (localDay(year, month, 1).getDay() - first + 7) % 7;
    const total = localDay(year, month+1, 0).getDate();
    const today = dayKey(new Date());
    const headers = weekdays.map((_, i) => `<span aria-hidden="true">${weekdays[(i+first)%7]}</span>`);
    const days = Array.from({ length: total }, (_, i) => {
      const day = localDay(year, month, i+1);
      const key = dayKey(day);
      return `<button type="button" data-day="${key}" tabindex="${i+1 === cursor.getDate() ? 0 : -1}"
        aria-label="${fullDate.format(day)}" aria-pressed="${key === active}" ${key === today ? 'aria-current="date"' : ""}>${i+1}</button>`;
    });
    return headers.join("") + '<span aria-hidden="true"></span>'.repeat(offset) + days.join("");
  }

  function showCalendar(next: Date, target = '[tabindex="0"]') {
    if (next.getFullYear() < 1 || next.getFullYear() > 9999 || !editing) return;
    cursor = next;
    const year = cursor.getFullYear(), month = cursor.getMonth();
    const title = `${year}年${months ? "" : (month+1) + "月"}`;
    root.innerHTML = `<div class="calendar-picker">
      <div class="calendar-top">${arrow("back", "返回日期范围")}${titles[editing]}</div>
      <div class="calendar-nav">
        ${arrow("prev", months ? "上一年" : "上个月")}
        <button type="button" data-nav="toggle" aria-pressed="${months}" title="切换月份或选日">
          <span aria-live="polite">${title}</span>${icon("chevron")}
        </button>
        ${arrow("next", months ? "下一年" : "下个月")}
      </div>
      <div class="calendar-grid ${months ? "months" : "days"}" role="group" aria-label="${title}">
        ${months ? monthGrid(year, month) : dayGrid(year, month, range[editing])}
      </div>
    </div>`;
    focus(target);
  }

  root.onclick = (event) => {
    const item = (event.target as Element).closest("button");
    if (!item) return;
    // Rendering another level replaces the click target before outside-click handling.
    event.stopPropagation();
    const { option, edge, day, month, nav } = item.dataset;
    if (option !== undefined) onPick(option);
    else if (item.id === "apply-dates") onPick("custom", range);
    else if (edge === "from" || edge === "until") {
      editing = edge;
      months = false;
      const reference = range[edge] || range.from || range.until;
      showCalendar(reference ? new Date(`${reference}T12:00:00`) : new Date());
    } else if (day && editing) {
      range[editing] = day;
      showRange();
    } else if (month !== undefined) {
      months = false;
      showCalendar(shiftMonths(cursor, Number(month)-cursor.getMonth()));
    } else if (nav === "back") showRange();
    else if (nav === "toggle") {
      months = !months;
      showCalendar(cursor);
    } else if (nav === "prev" || nav === "next") {
      showCalendar(shiftMonths(cursor, (nav === "prev" ? -1 : 1) * (months ? 12 : 1)), `[data-nav="${nav}"]`);
    }
  };

  root.onkeydown = (event) => {
    if (event.isComposing || event.metaKey || event.ctrlKey || event.altKey) return;
    const { key } = event;
    if (editing && key === "Escape") {
      if (months) { months = false; showCalendar(cursor); }
      else showRange();
    } else if (editing && (key === "PageUp" || key === "PageDown")) {
      showCalendar(shiftMonths(cursor, (key === "PageUp" ? -1 : 1) * (months || event.shiftKey ? 12 : 1)));
    } else if ((event.target as Element).closest(".calendar-grid")) {
      const columns = months ? 3 : 7;
      const position = months ? cursor.getMonth() % 3 : (cursor.getDay()-first+7) % 7;
      const steps: Record<string, number> = {
        ArrowLeft: -1, ArrowRight: 1, ArrowUp: -columns, ArrowDown: columns,
        Home: -position, End: columns-position-1,
      };
      if (typeof steps[key] !== "number") return;
      showCalendar(months ? shiftMonths(cursor, steps[key]) :
        localDay(cursor.getFullYear(), cursor.getMonth(), cursor.getDate()+steps[key]));
    } else return;
    event.preventDefault();
    event.stopPropagation();
  };

  showRange();
}

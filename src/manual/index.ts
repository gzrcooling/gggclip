import { chinese, tr } from "../i18n";
import { esc, icon } from "../ui";
import { mountDemo } from "../guide-player";
import { demoTopics, type DemoOptions } from "../guide-scenes";
import { historyManual } from "./history";
import { previewManual } from "./preview";
import { settingsManual } from "./settings";
import { servicesManual } from "./services";
import type { Section } from "./format";
import "./manual.css";

const t = (zh: string, en: string) => chinese ? zh : en;
const sections = [
  { name: t("主面板", "History"), items: historyManual },
  { name: t("设置与卡片", "Settings"), items: settingsManual },
  { name: t("预览与编辑", "Preview"), items: previewManual },
  { name: t("共享与模型", "Sharing & AI"), items: servicesManual },
];
const groups = sections.flatMap(section => section.items);
const byControl = new Map(groups.flatMap(group =>
  group.items.flatMap(item => item.controls.map(id => [id, { group, item }] as const))));
const title = t("功能与选项", "Features and options");
const normalize = (s: string) => s.normalize("NFKC").toLowerCase().replace(/\s+/g, "");

export function explainFields(parent: HTMLElement) {
  for (const field of parent.querySelectorAll<HTMLElement>("input, select, button, textarea")) {
    const info = byControl.get(field.id.replace(/-trigger$/, ""));
    if (!info) continue;
    field.setAttribute("aria-description", info.item.detail);
  }
}

export function openManual(initial?: string, options?: () => DemoOptions) {
  if (document.getElementById("feature-manual")) return;
  const dialog = document.createElement("dialog");
  dialog.id = "feature-manual";
  dialog.setAttribute("aria-label", title);
  const prompt = t("搜索功能、设置项或快捷键", "Search features or options");
  dialog.innerHTML = `
    <header>
      <strong>${title}</strong>
      <label>${icon("search")}<input type="search" id="manual-query" placeholder="${prompt}" aria-label="${prompt}" autocomplete="off"></label>
      <button type="button" id="manual-close" aria-label="${tr("关闭")}">${icon("x")}</button>
    </header>
    <nav aria-label="${title}">${sections.map(part => `<button type="button">${part.name}</button>`).join("")}</nav>
    <small role="status"></small>
    <main tabindex="0"></main>`;
  const q = dialog.querySelector("input")!;
  const body = dialog.querySelector("main")!;
  const status = dialog.querySelector("small")!;
  const nav = dialog.querySelectorAll("nav button");
  const target = initial ? byControl.get(initial)?.group ?? groups.find(g => g.topic === initial) : undefined;
  let active = target ? sections.findIndex(part => part.items.includes(target)) : 0;
  let stop: (() => void) | undefined;
  function render(open?: Section) {
    stop?.();
    const terms = q.value.trim().split(/\s+/).map(normalize).filter(Boolean);
    const search = !!terms.length;
    nav.forEach((button, i) => button.setAttribute("aria-pressed", String(!search && active === i)));
    const visible = (search ? groups : sections[active].items).map(group => {
      const heading = normalize(group.keywords);
      const matches = group.items.map(item => {
        if (!search) return { item, score: 0 };
        const name = normalize(item.keywords);
        const detail = normalize(item.detail);
        let score = 0;
        for (const term of terms) {
          if (name.includes(term)) score += 3;
          else if (heading.includes(term)) score += 1;
          else if (!detail.includes(term)) return { item, score: -1 };
        }
        if (normalize(item.name) === terms.join("")) score += 5;
        return { item, score };
      }).filter(match => match.score >= 0).sort((a, b) => b.score - a.score);
      return { group, items: matches.map(m => m.item), score: matches[0]?.score ?? -1 };
    }).filter(r => r.items.length).sort((a, b) => b.score - a.score);
    let total = 0;
    body.innerHTML = visible.map(({group, items}, i) => {
      total += items.length;
      return `<details data-index="${i}" ${search || open === group || (!open && !i) ? "open" : ""}>
        <summary>${icon("chevron")}<strong>${esc(group.title)}</strong><small>${items.length}</small></summary>
        <button type="button" class="manual-watch" aria-expanded="false">${icon("play")}${t("观看演示", "Watch demo")} · ${demoTopics[group.topic][1]}</button>
        <div class="manual-demo"></div>
        <dl>${items.map(item => `<dt>${esc(item.name)}</dt><dd>${esc(item.detail)}</dd>`).join("")}</dl>
      </details>`;
    }).join("");
    status.textContent = search
      ? t(`在全部功能中找到 ${total} 项`, `${total} results across all features`) : "";
    if (!total) body.textContent = t("试试更短的关键词，如「粘贴」「保留」或「识别」。", "Try a shorter term such as paste, history or OCR.");
    body.scrollTop = 0;
    for (const el of body.querySelectorAll("details")) {
      const { group } = visible[Number(el.dataset.index)];
      if (group === open) body.scrollTop = el.offsetTop - 10;
      const watch = el.querySelector("button")!;
      const holder = el.querySelector<HTMLElement>(".manual-demo")!;
      const label = watch.innerHTML;
      el.ontoggle = () => { if (!el.open && holder.firstChild) stop?.(); };
      watch.onclick = () => {
        const alreadyPlaying = !!holder.firstChild;
        stop?.();
        if (alreadyPlaying) return;
        const dispose = mountDemo(holder, [group.topic], options);
        watch.innerHTML = icon("x") + t("收起演示", "Close demo");
        watch.setAttribute("aria-expanded", "true");
        body.scrollTop = watch.offsetTop - 4;
        stop = () => {
          dispose();
          watch.innerHTML = label;
          watch.setAttribute("aria-expanded", "false");
          stop = undefined;
        };
      };
    }
  }
  nav.forEach((button, i) => {
    button.addEventListener("click", () => {
      active = i;
      q.value = "";
      render();
    });
  });
  q.oninput = () => render();
  dialog.onkeydown = event => {
    if (event.isComposing) return;
    if (event.key === "Escape") {
      event.stopPropagation();
      event.preventDefault();
      if (q.value) {
        q.value = "";
        render();
      } else dialog.close();
    } else if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "f") {
      event.preventDefault();
      q.focus();
      q.select();
    }
  };
  dialog.querySelector<HTMLButtonElement>("#manual-close")!.onclick = () => dialog.close();
  dialog.onclose = () => {
    stop?.();
    dialog.remove();
    document.dispatchEvent(new Event("manual-visibility"));
  };
  document.body.append(dialog);
  dialog.showModal();
  render(target);
  document.dispatchEvent(new Event("manual-visibility"));
}

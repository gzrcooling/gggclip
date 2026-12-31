import { systemLocale } from "./i18n";
import chart from "lucide/icons/chart-column.svg?raw";
import music from "lucide/icons/music.svg?raw";
import terminal from "lucide/icons/terminal.svg?raw";
import envelope from "lucide/icons/mail.svg?raw";
import shield from "lucide/icons/shield.svg?raw";
import lock from "lucide/icons/lock.svg?raw";
import command from "lucide/icons/command.svg?raw";
import scan from "lucide/icons/scan-text.svg?raw";
import server from "lucide/icons/server.svg?raw";
import privacy from "lucide/icons/shield-lock.svg?raw";
import progress from "lucide/icons/file-search.svg?raw";
import help from "lucide/icons/circle-question-mark.svg?raw";
import checklist from "lucide/icons/list-todo.svg?raw";
import closeCircle from "lucide/icons/circle-x.svg?raw";
import documentIcon from "lucide/icons/file-text.svg?raw";
import app from "lucide/icons/app-window.svg?raw";
import calendar from "lucide/icons/calendar.svg?raw";
import chevron from "lucide/icons/chevron-down.svg?raw";
import grid from "lucide/icons/layout-grid.svg?raw";
import network from "lucide/icons/globe.svg?raw";
import pause from "lucide/icons/circle-pause.svg?raw";
import play from "lucide/icons/circle-play.svg?raw";
import append from "lucide/icons/list-plus.svg?raw";
import archive from "lucide/icons/archive.svg?raw";
import arrowDown from "lucide/icons/arrow-down.svg?raw";
import arrowUpRight from "lucide/icons/arrow-up-right.svg?raw";
import bookmark from "lucide/icons/bookmark.svg?raw";
import briefcase from "lucide/icons/briefcase.svg?raw";
import check from "lucide/icons/check.svg?raw";
import clipboard from "lucide/icons/clipboard.svg?raw";
import clock from "lucide/icons/clock.svg?raw";
import code from "lucide/icons/code.svg?raw";
import copy from "lucide/icons/copy.svg?raw";
import ellipsis from "lucide/icons/ellipsis.svg?raw";
import eye from "lucide/icons/eye.svg?raw";
import file from "lucide/icons/file.svg?raw";
import folder from "lucide/icons/folder.svg?raw";
import heart from "lucide/icons/heart.svg?raw";
import history from "lucide/icons/history.svg?raw";
import image from "lucide/icons/image.svg?raw";
import link from "lucide/icons/link.svg?raw";
import palette from "lucide/icons/palette.svg?raw";
import desktop from "lucide/icons/picture-in-picture-2.svg?raw";
import recall from "lucide/icons/layers-2.svg?raw";
import pin from "lucide/icons/pin.svg?raw";
import plus from "lucide/icons/plus.svg?raw";
import search from "lucide/icons/search.svg?raw";
import settings from "lucide/icons/settings.svg?raw";
import share from "lucide/icons/share-2.svg?raw";
import sparkles from "lucide/icons/sparkles.svg?raw";
import star from "lucide/icons/star.svg?raw";
import text from "lucide/icons/align-left.svg?raw";
import trash from "lucide/icons/trash-2.svg?raw";
import x from "lucide/icons/x.svg?raw";
import type { Kind } from "./types";

const icons: Record<string, string> = {
  lock,
  shield,
  envelope,
  terminal,
  photo: image,
  paintpalette: palette,
  "doc.text": documentIcon,
  "chart.bar": chart,
  "music.note": music,
  command,
  scan,
  server,
  privacy,
  progress,
  help,
  checklist,
  closeCircle,
  document: documentIcon,
  app,
  calendar,
  chevron,
  grid,
  network,
  pause,
  play,
  append,
  archive,
  arrowDown,
  arrowUpRight,
  bookmark,
  briefcase,
  check,
  clipboard,
  clock,
  code,
  copy,
  ellipsis,
  eye,
  file,
  folder,
  heart,
  history,
  image,
  link,
  palette,
  pin,
  desktop,
  recall,
  plus,
  search,
  settings,
  share,
  sparkles,
  star,
  text,
  trash,
  x,
};

export const icon = (name: string) => (icons[name] ?? folder).replace("<svg", '<svg aria-hidden="true"');
export const esc = (value: unknown) =>
  String(value ?? "").replace(
    /[&<>"']/g,
    (char) =>
      ({
        "&": "&amp;",
        "<": "&lt;",
        ">": "&gt;",
        '"': "&quot;",
        "'": "&#39;",
      })[char]!
  );
export const kinds: Record<Kind, { name: string; icon: string }> = {
  text: { name: "文本", icon: "document" },
  html: { name: "富文本", icon: "code" },
  link: { name: "链接", icon: "link" },
  color: { name: "颜色", icon: "palette" },
  image: { name: "图片", icon: "image" },
  file: { name: "文件", icon: "file" },
};

export const byId = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
export const button = (id: string, label: string, glyph?: string, appearance = "") =>
  `<button type="button" id="${id}" class="button ${appearance}">${glyph ? icon(glyph) : ""}${esc(label)}</button>`;
export const iconButton = (id: string, label: string, glyph: string, appearance = "") =>
  `<button type="button" id="${id}" class="icon-button ${appearance}" aria-label="${esc(label)}" title="${esc(label)}">${icon(glyph)}</button>`;
export const option = (value: string | number, label: string, selected: string | number = "", glyph?: string) =>
  `<option${glyph ? ` data-icon="${esc(glyph)}"` : ""} value="${esc(value)}"${selected === value ? " selected" : ""}>${esc(label)}</option>`;
export const color = (value: string) =>
  /^#[\da-f]{3,8}$/i.test(value) || /^rgba\(\d+, \d+, \d+, [\d.]+\)$/.test(value) ? value : "#59836e";
export const date = (value: number) =>
  new Intl.DateTimeFormat(systemLocale, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  }).format(value);

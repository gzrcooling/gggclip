import type { Category } from "./types";

export const symbols: Record<string, string> = {
  folder: "文件夹",
  lock: "锁",
  shield: "安全",
  checklist: "清单",
  calendar: "日历",
  link: "链接",
  terminal: "终端",
  photo: "照片",
  envelope: "邮件",
  briefcase: "工作",
  paintpalette: "调色板",
  star: "星标",
  "doc.text": "文档",
  "chart.bar": "图表",
  "music.note": "音乐",
};
const rules: Record<string, RegExp> = {
  lock: /密码|口令|密钥|凭据|账号|\b(passwords?|credentials?|secrets)\b/,
  shield: /防火墙|安全|防护|\b(firewall|security|privacy|vpn)\b/,
  checklist: /禅道|任务|待办|工单|\b(todo|tasks|jira|zentao|checklist)\b/,
  calendar: /日程|日历|会议|\b(calendar|schedule|meetings)\b/,
  link: /链接|网址|书签|\b(links?|url|bookmarks)\b/,
  terminal: /开发|代码|命令|脚本|\b(code|dev|scripts|shell|terminal)\b/,
  photo: /图片|照片|截图|\b(images|photos|screenshots)\b/,
  envelope: /邮件|邮箱|\b(mail|email|gmail)\b/,
  paintpalette: /设计|配色|灵感|\b(design|colors|inspiration)\b/,
  "chart.bar": /报表|数据|账单|统计|\b(stats|reports|data|finance)\b/,
  "music.note": /音乐|音频|\b(music|audio|sounds)\b/,
  briefcase: /工作|项目|客户|\b(work|projects?|clients)\b/,
  star: /收藏|常用|重要|\b(favorites|important|starred)\b/,
  "doc.text": /笔记|文档|文字|资料|\b(notes|documents|snippets|text)\b/,
};
export function localSymbol(name: string) {
  const folded = name
    .normalize("NFKD")
    .replace(/\p{M}/gu, "")
    .replace(/[0-9_]/g, " ")
    .toLowerCase();
  return Object.keys(rules).find((symbol) => rules[symbol].test(folded));
}
export function categorySymbol({ icon, name }: Category) {
  if (icon !== "auto" && !icon.startsWith("suggested:")) return icon;
  return localSymbol(name) || icon.split(":")[1] || "folder";
}

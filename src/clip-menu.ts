import { confirm } from "@tauri-apps/plugin-dialog";
import { chinese, tr } from "./i18n";
import { invoke } from "@tauri-apps/api/core";
import { categorySymbol } from "./categories";
import { shareMenu } from "./sharing";
import type { Category, Clip, Snapshot } from "./types";

export type MenuLeaf = [string, string, (() => unknown) | null];
export type MenuAction = [string, string, MenuLeaf[2] | MenuLeaf[]];

interface Actions {
  preview: () => unknown;
  paste: () => unknown;
  copy: () => unknown;
  save: (category: Category) => unknown;
  desktop: MenuAction[];
  pin: () => unknown;
  rename: () => unknown;
  edit: () => unknown;
  remove: () => unknown;
  notify: (message: string, error?: boolean) => void;
}

// Both the history popover and the native desktop menu use the same
// clip-specific actions. A desktop pin outlives the current history filter.
export function clipMenu(
  clip: Clip,
  { categories, settings, appendId }: Pick<Snapshot, "categories" | "settings" | "appendId">,
  actions: Actions
): MenuAction[] {
  const { id, kind } = clip;
  const items: MenuAction[] = [["预览", "eye", actions.preview]];
  if (kind === "link") items.push(["在浏览器中打开", "arrowUpRight", () => invoke("open_clip", { id, reveal: false })]);
  items.push(["粘贴", "clipboard", actions.paste], ["复制", "copy", actions.copy]);
  if (kind === "file" || (kind === "link" && clip.sharePath))
    items.push(["定位原文件", "folder", () => invoke("open_clip", { id, reveal: true })]);
  if (kind === "file") items.push(...shareMenu(clip, settings, actions.notify));
  const targets = categories.filter((c) => c.id > 0);
  if (targets.length)
    items.push([
      "保存到分类",
      "folder",
      targets.map((c) => [c.name, categorySymbol(c), c.id === clip.category ? null : () => actions.save(c)]),
    ]);
  items.push(
    ...actions.desktop,
    [clip.pinned ? "取消置顶" : "置顶", "pin", actions.pin],
    ["重命名…", "text", actions.rename]
  );
  if (kind !== "image" && kind !== "file") items.push(["编辑纯文本…", "text", appendId === id ? null : actions.edit]);
  items.push(["删除", "trash", actions.remove]);
  return items;
}

// Keep the exact ordered IDs from the context click. Neither switching the
// highlighted row nor refreshing the virtual list should retarget a menu.
export function selectionMenu(
  ids: number[],
  categories: Category[],
  actions: Pick<Actions, "paste" | "desktop" | "notify"> & { clear: () => unknown }
): MenuAction[] {
  const count = ids.length;
  const update = (action: string, category?: number) => invoke<number>("selection_action", { ids, action, category });
  const save = async (c: Category) => {
    const saved = await update("category", c.id);
    actions.notify(chinese ? `「${c.name}」新增 ${saved} 条，已跳过 ${count - saved} 条` : `Added ${saved} to “${c.name}”, skipped ${count - saved}`);
  };
  const items: MenuAction[] = [
    [chinese ? `已选 ${count} 条` : `${count} selected`, "check", null],
    ["粘贴", "clipboard", actions.paste],
    ["合并复制", "copy", async () => actions.notify(await invoke<string>("copy_selection", { ids }))],
  ];
  const targets = categories.filter((c) => c.id > 0);
  if (targets.length) items.push([
    "保存到分类", "folder", targets.map((c) => [c.name, categorySymbol(c), () => save(c)]),
  ]);
  items.push(
    ...actions.desktop,
    ["置顶", "pin", () => update("pin")],
    ["取消置顶", "pin", () => update("unpin")],
    ["取消多选", "x", actions.clear],
    ["删除所选片段…", "trash", async () => {
      const message = chinese
        ? `删除所选的 ${count} 条片段？包括其他分类或当前筛选范围外的选中项。此操作无法撤销。`
        : `Delete all ${count} selected clips, including those outside this category or filter? This cannot be undone.`;
      if (await confirm(message, { title: "GGGclip", kind: "warning", okLabel: tr("删除"), cancelLabel: tr("取消") })) {
        await update("delete");
      }
    }],
  );
  return items;
}

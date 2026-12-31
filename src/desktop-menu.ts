import { invoke } from "@tauri-apps/api/core";
import { LogicalPosition } from "@tauri-apps/api/dpi";
import { Menu, type MenuItemOptions } from "@tauri-apps/api/menu";
import { clipMenu, selectionMenu, type MenuAction, type MenuLeaf } from "./clip-menu";
import { chinese, tr } from "./i18n";
import type { Clip, Settings, Snapshot } from "./types";

// Native menus can extend beyond the 124px pin. Keep the current menu alive
// even on platforms where popup resolves before the user picks an item.
let menu: Menu | undefined;
window.addEventListener("pagehide", () => void menu?.close().catch(() => {}), { once: true });

export async function showPinMenu(
  event: MouseEvent,
  { clip, settings }: { clip: Clip; settings: Settings },
  paste: () => Promise<void>,
  notify: (text: string, error?: boolean) => void,
  group?: { ids: number[]; clear: () => Promise<void> }
) {
  const { id } = clip;
  const context = await invoke<Pick<Snapshot, "categories" | "appendId">>("desktop_pin_context");
  const recallAll: MenuAction = ["全部回收", "layers", () => invoke("recall_desktop_pins")];
  const actions = group
    ? selectionMenu(group.ids, context.categories, {
        paste,
        desktop: [["回收所选卡片", "desktop", () => invoke("recall_selected_pins", { ids: group.ids })], recallAll],
        clear: group.clear,
        notify,
      })
    : clipMenu(
        clip,
        { ...context, settings },
        {
          preview: () => invoke("open_auxiliary", { pane: "preview", item: id }),
          paste,
          copy: async () => notify(await invoke<string>("clip_copy", { id, paste: false })),
          save: async ({ id: category, name }) => {
            const saved = await invoke<number | null>("clip_action", { id, action: "category", category });
            notify(
              chinese
                ? saved === null
                  ? `「${name}」中已有此片段`
                  : `已保存到「${name}」`
                : saved === null
                  ? `Already in “${name}”`
                  : `Saved to “${name}”`
            );
          },
          desktop: [["回收这张卡片", "desktop", () => invoke("close_desktop_pin")], recallAll],
          pin: () => invoke("clip_action", { id, action: "pin" }),
          rename: () => invoke("desktop_pin_editor", { action: "rename" }),
          edit: () => invoke("desktop_pin_editor", { action: "edit" }),
          remove: () => invoke("clip_action", { id, action: "delete" }),
          notify,
        }
      );

  function leaf(text: string, run: MenuLeaf[2]): MenuItemOptions {
    return {
      text: text.replaceAll("&", "&&"),
      enabled: !!run,
      action: run
        ? () =>
            void Promise.resolve()
              .then(run)
              .catch((err) => notify(String(err), true))
        : undefined,
    };
  }
  const items = actions.map(([title, , action]) =>
    Array.isArray(action)
      ? {
          text: tr(title),
          items: action.map(([label, , run]) => leaf(title === "保存到分类" ? label : tr(label), run)),
        }
      : leaf(tr(title), action)
  );
  await menu?.close();
  menu = await Menu.new({ items });
  await menu.popup(new LogicalPosition(event.clientX, event.clientY));
}

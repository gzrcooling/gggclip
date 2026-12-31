import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { byId } from "./ui";
import { tr } from "./i18n";
import type { Settings, Snapshot } from "./types";

type Kind = "keyboard" | "mouse";
type Stroke = { kind: Kind; value: string; session?: number };
type Session = { kind: Kind; id: number; controller: AbortController; ready: Promise<boolean> };

const symbols: Record<string, string> = {
  Super: "⌘",
  Command: "⌘",
  Shift: "⇧",
  Ctrl: "⌃",
  Control: "⌃",
  Alt: "⌥",
  Space: "空格",
  Enter: "↩",
  ArrowLeft: "←",
  ArrowRight: "→",
  ArrowUp: "↑",
  ArrowDown: "↓",
  Tab: "⇥",
  Backspace: "⌫",
  Delete: "⌦",
  Comma: ",",
  Period: ".",
  Slash: "/",
  Semicolon: ";",
  Minus: "-",
  Equal: "=",
  BracketLeft: "[",
  BracketRight: "]",
  Quote: "'",
  Backquote: "`",
  Backslash: "\\",
};
const buttons = ["左键", "右键", "中键", "侧键 1", "侧键 2"];

function label(value: string, mac: boolean) {
  if (!value) return tr("未设置");
  return value
    .split("+")
    .map((part) => {
      if (part.startsWith("Mouse")) {
        const button = Number(part.slice(5));
        return tr(buttons[button] ?? `鼠标键 ${button + 1}`);
      }
      return mac && symbols[part] ? tr(symbols[part]) : part.replace(/^(Key|Digit)/, "");
    })
    .join(mac ? "" : "+");
}

export function bindShortcut(
  mac: boolean,
  getSnapshot: () => Snapshot,
  save: (patch: Partial<Settings>) => Promise<void>,
  toast: (message: string, error?: boolean) => void
) {
  const wayland = getSnapshot().wayland;
  const kinds: Kind[] = ["keyboard", "mouse"];
  const controls = (name: string) => ({
    field: byId<HTMLInputElement>("pref-" + name),
    record: byId<HTMLButtonElement>("record-" + name),
    clear: byId<HTMLButtonElement>("pref-clear-" + name),
    label: byId(name + "-label"),
    warning: byId(name + "-warning"),
  });
  const rows = { keyboard: controls("shortcut"), mouse: controls("mouse") };
  const note = byId("shortcut-note");
  const presets = [
    byId<HTMLButtonElement>("mouse-middle"),
    byId<HTMLButtonElement>("mouse-side-1"),
    byId<HTMLButtonElement>("mouse-side-2"),
  ];
  // Keep the familiar preset visible, but reserve its unmodified click
  // for pinning and recalling cards. Recorded chords are checked natively.
  presets[0].title = tr("中键已用于钉住和回收卡片");
  presets[0].setAttribute("aria-describedby", note.id);
  let session: Session | undefined;
  let nextID = 0;
  let busy = false;
  let problem = "";
  let state = getSnapshot();

  function render() {
    for (const kind of kinds) {
      const row = rows[kind];
      const mouse = kind === "mouse";
      const recording = session?.kind === kind;
      const value = mouse ? state.settings.mouseShortcut : state.settings.shortcut;
      const warning = mouse
        ? state.mouseShortcutError || (state.mouseRegistered === false && value ? "鼠标快捷键未注册" : "")
        : state.shortcutError;
      row.field.value = value ?? "";
      row.label.textContent = label(value, mac);
      row.label.classList.toggle("muted", !value);
      row.warning.classList.toggle("hidden", !warning || recording);
      row.warning.title = tr(warning || "");
      row.warning.setAttribute("aria-label", row.warning.title);
      row.clear.disabled = busy;
      row.clear.classList.toggle("hidden", !value);
      row.record.disabled = wayland || busy;
      row.record.setAttribute("aria-pressed", String(recording));
      row.record.textContent = tr(recording ? (mouse ? "点击鼠标…" : "按下组合键…") : "录制快捷键");
    }
    presets.forEach((button, index) => {
      button.disabled = index === 0 || wayland || busy;
      button.setAttribute("aria-pressed", String(index !== 0 && state.settings.mouseShortcut === `Mouse${index + 2}`));
    });
    const needsAccess = mac && !state.accessibility && state.settings.mouseShortcut;
    const warning = state.mouseShortcutError || state.shortcutError ||
      (needsAccess ? "请在辅助功能中允许 GGGclip 使用鼠标快捷键" : "");
    note.classList.toggle("shortcut-error", Boolean(problem || (!session && !wayland && warning)));
    let hint = mac
      ? "中键已用于钉住和回收卡片。使用侧键或组合键唤出窗口需开启辅助功能权限。"
      : "中键已用于钉住和回收卡片。可用侧键或组合键唤出窗口。";
    if (wayland) hint = "Wayland 会话使用桌面快捷键或应用入口打开历史";
    else if (session?.kind === "keyboard")
      hint = mac ? "按住 ⌘、⌃ 或 ⌥ 再按一个键，Esc 取消" : "按住 Ctrl、Alt 或系统键再按一个键，Esc 取消";
    else if (session?.kind === "mouse") hint = "按下侧键，或按住修饰键再点击中键。Esc 取消";
    else if (warning) hint = warning;
    note.textContent = tr(problem || hint);
  }

  function showError(error: unknown) {
    problem = String(error).replace(/^Error:\s*/, "");
    toast(tr(problem), true);
  }
  // Keep the old binding suspended until registration and persistence have
  // finished. Restoring it first can block recording a replacement shortcut.
  async function finish(kind?: Kind, value?: string) {
    if (busy) return;
    const current = session;
    if (!current && !kind) return;
    busy = true;
    session = undefined;
    current?.controller.abort();
    problem = "";
    render();
    try {
      if (current) await current.ready;
      if (kind && value !== undefined) {
        if (value) await invoke("check_shortcut", { kind, value });
        await save(kind === "keyboard" ? { shortcut: value } : { mouseShortcut: value });
        state = getSnapshot();
      }
    } catch (error) {
      showError(error);
    } finally {
      if (current) {
        try {
          await invoke("set_recording", { active: false, kind: current.kind });
        } catch (error) {
          if (!problem) showError(error);
        }
      }
      try {
        state = await invoke<Snapshot>("snapshot");
      } catch {
        /* Keep the last confirmed values. */
      }
      busy = false;
      render();
    }
  }
  const listening = mac
    ? listen<Stroke>(
        "shortcut-recorded",
        ({ payload }) => {
          if (
            !session ||
            payload.kind !== session.kind ||
            (payload.session !== undefined && payload.session !== session.id)
          )
            return;
          if (payload.value) void finish(session.kind, payload.value);
          else void finish();
        },
        { target: { kind: "WebviewWindow", label: "settings" } }
      )
    : Promise.resolve();
  async function start(kind: Kind) {
    if (wayland || busy) return;
    if (session) {
      const same = session.kind === kind;
      await finish();
      if (same) return;
    }
    problem = "";
    rows[kind].record.focus({ preventScroll: true });
    const id = ++nextID;
    const controller = new AbortController();
    const ready = listening.then(() => invoke<boolean>("set_recording", { active: true, kind, session: id }));
    const current = (session = { kind, id, controller, ready });
    const options = { capture: true, signal: controller.signal };
    const cancel = () => {
      if (session === current) void finish();
    };
    window.addEventListener("blur", cancel, { signal: controller.signal });
    document.addEventListener(
      "visibilitychange",
      () => {
        if (document.hidden) cancel();
      },
      { signal: controller.signal }
    );
    document.addEventListener(
      "pointerdown",
      (e) => {
        if (e.button !== 0 || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || held) return;
        if (!(e.target as HTMLElement).closest(".shortcut-row,.mouse-presets")) cancel();
      },
      options
    );
    render();
    let native = false;
    let held = "";
    let pending: { button: number; value: string } | undefined;
    let candidate = "";
    const modifiers = (e: KeyboardEvent | MouseEvent) =>
      [e.ctrlKey ? "Control" : "", e.altKey ? "Alt" : "", e.shiftKey ? "Shift" : "", e.metaKey ? "Command" : ""].filter(
        Boolean
      );
    const consume = (e: Event) => {
      e.preventDefault();
      e.stopImmediatePropagation();
    };
    document.addEventListener(
      "keydown",
      (event) => {
        consume(event);
        if (event.key === "Escape") return cancel();
        if (native || event.repeat || /^(Shift|Control|Alt|Meta)/.test(event.code)) return;
        if (kind === "mouse") {
          if (/^(Key[A-Z]|Digit\d)$/.test(event.code)) held = event.code;
          return;
        }
        if (!event.ctrlKey && !event.altKey && !event.metaKey) {
          rows.keyboard.record.textContent = tr("需要修饰键");
          return;
        }
        if (
          !/^(Key[A-Z]|Digit\d|F([1-9]|1\d|2[0-4])|Space|Arrow(Left|Right|Up|Down)|Enter|Tab|Backspace|Delete|Home|End|Page(Down|Up)|Minus|Equal|Bracket(Left|Right)|Semicolon|Quote|Backquote|Comma|Period|Slash|Backslash)$/.test(
            event.code
          )
        )
          return;
        held = event.code;
        candidate = [...modifiers(event), held].join("+");
        // Some WebViews do not report a key-up for Command combinations.
        if (mac) void finish("keyboard", candidate);
      },
      options
    );
    document.addEventListener(
      "keyup",
      (event) => {
        consume(event);
        if (candidate && (held === event.code || ["Control", "Alt", "Meta"].includes(event.key)))
          void finish("keyboard", candidate);
        if (event.code === held) held = "";
      },
      options
    );
    if (kind === "mouse") {
      document.addEventListener("contextmenu", consume, options);
      document.addEventListener("auxclick", consume, options);
      document.addEventListener(
        "mousedown",
        (event) => {
          if (native || pending) return;
          const button = [0, 2, 1][event.button] ?? event.button;
          const mods = modifiers(event);
          if (button < 2 && !mods.length && !held) return;
          consume(event);
          pending = { button: event.button, value: [...mods, ...(held ? [held] : []), `Mouse${button}`].join("+") };
        },
        options
      );
      document.addEventListener(
        "mouseup",
        (event) => {
          if (!pending || pending.button !== event.button) return;
          consume(event);
          // Suppress the click following this mouse-up, including a browser
          // back/forward action on buttons 4 and 5.
          const swallow = (e: MouseEvent) => {
            if (e.button === event.button) consume(e);
          };
          for (const type of ["click", "auxclick", "contextmenu"] as const) {
            window.addEventListener(type, swallow, true);
            setTimeout(() => window.removeEventListener(type, swallow, true), 100);
          }
          void finish("mouse", pending.value);
        },
        options
      );
    }
    try {
      native = await ready;
    } catch {
      cancel();
    }
  }
  for (const kind of kinds) {
    rows[kind].record.onclick = () => void start(kind);
    rows[kind].clear.onclick = () => void finish(kind, "");
  }
  presets.forEach((button, index) => (button.onclick = () => void finish("mouse", `Mouse${index + 2}`)));
  render();
  return (snapshot: Snapshot) => {
    if (!session && !busy) {
      state = snapshot;
      render();
    }
  };
}

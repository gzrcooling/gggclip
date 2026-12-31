// Shared by the recorder, the settings writer and startup. Runtime OS
// registration is still authoritative for shortcuts owned by other apps.
use super::*;
use tauri_plugin_global_shortcut::{Code, Modifiers};

const OVERLAP: &str = "此组合会同时触发键盘和鼠标快捷键";
const SYSTEM: &str = "此组合是系统常用快捷键，请换一个组合";

fn reserved(key: Shortcut, mac: bool, windows: bool) -> Option<&'static str> {
    use Code::*;
    let primary = if mac {
        Modifiers::SUPER
    } else {
        Modifiers::CONTROL
    };
    if key.mods == primary {
        match key.key {
            KeyA => return Some("此组合已用于全选"),
            KeyC => return Some("此组合已用于复制"),
            KeyV => return Some("此组合已用于粘贴"),
            KeyX => return Some("此组合已用于剪切"),
            KeyZ | KeyY => return Some("此组合已用于撤销或重做"),
            KeyF => return Some("此组合已用于搜索"),
            KeyS => return Some("此组合已用于保存"),
            KeyW => return Some("此组合已用于关闭窗口"),
            Enter | NumpadEnter => return Some("此组合已用于打开链接"),
            Comma => return Some("此组合已用于打开设置"),
            KeyQ if mac => return Some("此组合已用于退出应用"),
            Tab | Space | KeyH | KeyM if mac => return Some(SYSTEM),
            Escape if windows => return Some(SYSTEM),
            _ => {}
        }
    }
    if key.mods == (primary | Modifiers::SHIFT) && key.key == KeyZ {
        return Some("此组合已用于撤销或重做");
    }
    if mac && key.mods == (Modifiers::SUPER | Modifiers::ALT) && key.key == Escape {
        return Some(SYSTEM);
    }
    if !mac && key.mods == Modifiers::ALT && matches!(key.key, Tab | F4) {
        return Some(SYSTEM);
    }
    if windows
        && ((key.mods == Modifiers::SUPER
            && matches!(key.key, KeyV | KeyL | KeyR | KeyE | KeyD | Tab))
            || (key.mods == (Modifiers::CONTROL | Modifiers::ALT) && key.key == Delete))
    {
        return Some(SYSTEM);
    }
    None
}

pub(super) fn check_key(key: Shortcut) -> Result<()> {
    if let Some(reason) = reserved(key, cfg!(target_os = "macos"), cfg!(target_os = "windows")) {
        anyhow::bail!(reason);
    }
    Ok(())
}

pub(crate) fn validate_mouse(keyboard: &str, mouse: &str) -> Result<()> {
    if mouse.is_empty() {
        return Ok(());
    }
    if let Some(reason) = crate::mouse::shortcut_conflict(mouse)? {
        anyhow::bail!(reason);
    }
    if let Some(prefix) = crate::mouse::keyboard_prefix(mouse) {
        check_key(prefix)?;
        ensure!(
            parse_keyboard(keyboard).ok().flatten() != Some(prefix),
            OVERLAP
        );
    }
    crate::mouse::validate(mouse)
}

pub(super) fn validate(
    keyboard: &str,
    mouse: &str,
    change_key: bool,
    change_mouse: bool,
) -> Result<()> {
    // Only check the edited slots. Users with an old conflicting binding
    // must still be able to change unrelated preferences or clear one slot.
    if change_key && let Some(key) = parse_keyboard(keyboard)? {
        check_key(key)?;
        ensure!(crate::mouse::keyboard_prefix(mouse) != Some(key), OVERLAP);
    }
    if change_mouse {
        validate_mouse(keyboard, mouse)?;
    }
    Ok(())
}

#[tauri::command]
pub(super) fn check_shortcut(
    window: WebviewWindow,
    state: Desktop<'_>,
    kind: String,
    value: String,
) -> CommandResult<()> {
    if window.label() != "settings" {
        return Err("请在设置中录制快捷键".into());
    }
    let prefs = state.preferences.read().unwrap();
    let saved = &prefs.settings;
    match kind.as_str() {
        "keyboard" => validate(&value, &saved.mouse_shortcut, true, false),
        "mouse" => validate(&saved.shortcut, &value, false, true),
        _ => return Err("未知快捷键类型".into()),
    }
    .map_err(ui_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_reservations_are_platform_specific_and_exact() {
        for (mac, win, primary) in [
            (true, false, "Command"),
            (false, false, "Control"),
            (false, true, "Ctrl"),
        ] {
            for base in [
                "Enter",
                "NumpadEnter",
                "Comma",
                "KeyC",
                "KeyX",
                "KeyA",
                "KeyS",
                "KeyF",
                "KeyV",
                "KeyZ",
                "KeyW",
            ] {
                assert!(reserved(format!("{primary}+{base}").parse().unwrap(), mac, win).is_some());
            }
            let default = format!("{primary}+Shift+KeyV").parse().unwrap();
            assert_eq!(reserved(default, mac, win), None);
            assert_eq!(
                reserved("Super+KeyL".parse().unwrap(), mac, win),
                win.then_some(SYSTEM)
            );
            assert_eq!(
                reserved("Alt+Tab".parse().unwrap(), mac, win),
                (!mac).then_some(SYSTEM)
            );
        }
    }

    #[test]
    fn check_both_recording_orders_and_allow_clearing_legacy_conflicts() {
        let keyboard = "Ctrl+Shift+KeyK";
        let mouse = "Shift+Control+KeyK+Mouse3";
        for (a, b) in [(true, false), (false, true), (true, true)] {
            assert_eq!(
                validate(keyboard, mouse, a, b).unwrap_err().to_string(),
                OVERLAP
            );
        }
        assert!(validate(keyboard, "Mouse2", false, true).is_err());
        assert!(validate(keyboard, "KeyK+Mouse2", false, true).is_err());
        assert!(validate(keyboard, "Mouse2", true, false).is_ok());
        assert!(validate("", "Mouse2", true, false).is_ok());
        assert!(validate(keyboard, "", false, true).is_ok());
        assert!(validate(keyboard, "Mouse2", false, false).is_ok());
        if !platform::wayland() {
            for ok in ["Mouse3", "Mouse4", "Shift+Mouse2", "Control+KeyK+Mouse3"] {
                assert!(validate(keyboard, ok, true, true).is_ok());
            }
        }
    }
}

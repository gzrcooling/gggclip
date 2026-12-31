//! The process stem stays the identity for icons, filters and append sessions.
//! Only a newly captured foreground process may trigger a version resource
//! read. Names from history and backups are never interpreted as paths.
use std::{collections::VecDeque, sync::Mutex};

const MAX_NAMES: usize = 160;
static NAMES: Mutex<VecDeque<(String, Option<String>)>> = Mutex::new(VecDeque::new());

// System executables often store the translated name in a separate language
// pack. These names also work for records captured by older versions.
fn alias(key: &str) -> Option<&'static str> {
    Some(match key.strip_suffix(".exe").unwrap_or(key) {
        "explorer" | "cabinetwclass" | "progman" => "文件资源管理器",
        "notepad" => "记事本",
        "write" | "wordpad" => "写字板",
        "mspaint" => "画图",
        "calc" | "calculatorapp" | "calculator" => "计算器",
        "snippingtool" | "screensketch" => "截图工具",
        "microsoft.photos" | "photos" => "照片",
        "systemsettings" => "设置",
        "taskmgr" => "任务管理器",
        "cmd" => "命令提示符",
        "windowsterminal" => "Windows 终端",
        "regedit" => "注册表编辑器",
        "mstsc" => "远程桌面连接",
        "searchhost" | "searchapp" => "Windows 搜索",
        "textinputhost" => "Windows 输入体验",
        "chrome" => "谷歌浏览器",
        "msedge" => "微软 Edge 浏览器",
        "firefox" => "火狐浏览器",
        "wechat" | "weixin" => "微信",
        "wxwork" => "企业微信",
        "dingtalk" => "钉钉",
        "feishu" => "飞书",
        "baidunetdisk" => "百度网盘",
        "wps" => "WPS 文字",
        "et" => "WPS 表格",
        "wpp" => "WPS 演示",
        "winword" => "微软 Word",
        "excel" => "微软 Excel",
        "powerpnt" => "微软 PowerPoint",
        _ => return None,
    })
}

fn lookup(key: &str) -> Option<Option<String>> {
    if let Some(label) = alias(key) {
        return Some(Some(label.into()));
    }
    NAMES
        .lock()
        .ok()?
        .iter()
        .find(|(id, _)| id == key)
        .map(|(_, label)| label.clone())
}

pub(super) fn captured(id: &str, read: impl FnOnce() -> Option<String>) -> String {
    let key = id.to_ascii_lowercase();
    if let Some(name) = lookup(&key) {
        return name.unwrap_or_else(|| id.to_owned());
    }
    // Cache misses as well. Do not hold a mutex across a file read.
    let name = read();
    if let Ok(mut names) = NAMES.lock() {
        if names.len() >= MAX_NAMES {
            names.pop_back();
        }
        names.push_front((key, name.clone()));
    }
    name.unwrap_or_else(|| id.to_owned())
}

pub(crate) fn display(id: &str, stored: String) -> String {
    if id.len() > 256 || stored.chars().any(|c| matches!(c, '\u{3400}'..='\u{9fff}')) {
        return stored;
    }
    lookup(&id.to_ascii_lowercase()).flatten().unwrap_or(stored)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_for_existing_windows_history_keep_unknown_and_localized_labels() {
        for (key, expected) in [
            ("NotePad", "记事本"),
            ("explorer.EXE", "文件资源管理器"),
            ("Weixin", "微信"),
            ("SnippingTool", "截图工具"),
        ] {
            assert_eq!(display(key, key.into()), expected);
            assert_eq!(captured(key, || panic!("known source")), expected);
        }
        assert_eq!(display("notepad", "自定义名称".into()), "自定义名称");
        assert_eq!(display("app.editor", "Editor".into()), "Editor");
        assert_eq!(
            display(r"\\remote\notepad.exe", "Imported".into()),
            "Imported"
        );
    }

    #[test]
    fn observed_descriptions_also_apply_to_older_items_without_more_file_reads() {
        assert_eq!(
            captured("DemoEditor", || Some("示例编辑器".into())),
            "示例编辑器"
        );
        assert_eq!(display("DEMOEDITOR", "DemoEditor".into()), "示例编辑器");
        assert_eq!(captured("demoeditor", || panic!()), "示例编辑器");
        assert_eq!(captured("NoTranslation", || None), "NoTranslation");
        assert_eq!(captured("NoTranslation", || panic!()), "NoTranslation");
    }
}

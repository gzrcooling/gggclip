// Login is a property of this installation. Never enable it from a backup
// or mirror it to SQLite, where it could drift from the OS registration.
use super::*;
use auto_launch::{AutoLaunch, AutoLaunchBuilder};
use std::ffi::OsStr;

const ARG: &str = "--autostart";
const CHANGE_ERROR: &str = "无法更改开机启动设置，请检查系统登录项权限";
const READ_ERROR: &str = "无法读取开机启动状态";

pub(super) fn at_login(args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> bool {
    args.into_iter().any(|arg| arg.as_ref() == ARG)
}

// Remember the last executable, not a second copy of the OS switch. An
// explicitly disabled login item stays off across app upgrades and moves.
const LAST_PATH: &str = "autostart_path";

fn initialize_once(store: &Store, item: &AutoLaunch) -> Result<()> {
    let path = item.get_app_path();
    match store.local_value(LAST_PATH)? {
        None => {
            if !update(item, None)? {
                update(item, Some(true))?;
            }
        }
        Some(old) => {
            // Do not redirect a working registration to another copy. If the
            // previous binary disappeared, repair only an existing, enabled item.
            if old == path || Path::new(&old).try_exists()? {
                return Ok(());
            }
            if update(item, None)? {
                update(item, Some(true))?;
            }
        }
    }
    store.set_local_value(LAST_PATH, Some(path))
}

pub(super) fn initialize(app: &AppHandle, store: &Store) -> Result<()> {
    if !tauri::is_dev() && !cfg!(debug_assertions) {
        initialize_once(store, &login_item(app)?)?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn temporary_bundle(path: &Path) -> bool {
    path.iter().any(|part| part == "AppTranslocation")
        || (path.starts_with("/Volumes")
            && path
                .ancestors()
                .nth(4)
                .is_some_and(|root| root.join("Applications").is_symlink()))
}

fn registration(executable: &Path, identifier: &str) -> Result<AutoLaunch> {
    let mut builder = AutoLaunchBuilder::new();
    builder
        .set_app_name("GGGclip")
        .set_app_path(executable.to_str().context("Invalid application path")?)
        .set_args(&[ARG])
        .set_windows_enable_mode(auto_launch::WindowsEnableMode::CurrentUser)
        .set_macos_launch_mode(auto_launch::MacOSLaunchMode::LaunchAgent)
        .set_bundle_identifiers(&[identifier]);
    Ok(builder.build()?)
}

fn login_item(app: &AppHandle) -> Result<AutoLaunch> {
    #[cfg(target_os = "linux")]
    if let Some(path) = app.env().appimage {
        // The AppImage mount disappears as soon as the process exits.
        return registration(Path::new(&path), &app.config().identifier);
    }
    let exe = std::env::current_exe()?;
    #[cfg(target_os = "macos")]
    ensure!(
        !temporary_bundle(&exe),
        "请先将 GGGclip 拖到「应用程序」并从那里打开，再设置开机启动"
    );
    registration(&exe, &app.config().identifier)
}

// auto-launch 0.6 uses ~/.config unconditionally. Desktop environments
// instead read XDG_CONFIG_HOME and may disable entries without removing them.
#[cfg(target_os = "linux")]
fn update(item: &AutoLaunch, enabled: Option<bool>) -> Result<bool> {
    use gtk::glib::{self, KeyFile, KeyFileFlags};
    const GROUP: &str = "Desktop Entry";
    let dir = glib::user_config_dir().join("autostart");
    let path = dir.join("GGGclip.desktop");
    if enabled == Some(true) {
        let entry = KeyFile::new();
        entry.set_string(GROUP, "Type", "Application");
        entry.set_string(GROUP, "Name", item.get_app_name());
        // Quote Exec separately from the key-file escaping handled by GLib.
        let mut exe = String::new();
        for c in item.get_app_path().chars() {
            match c {
                '\\' | '"' | '$' | '`' => exe.push('\\'),
                '%' => exe.push('%'),
                _ => {}
            }
            exe.push(c);
        }
        entry.set_string(GROUP, "Exec", &format!(r#""{exe}" {ARG}"#));
        entry.set_boolean(GROUP, "Terminal", false);
        entry.set_boolean(GROUP, "StartupNotify", false);
        std::fs::create_dir_all(dir).context(CHANGE_ERROR)?;
        entry.save_to_file(&path).context(CHANGE_ERROR)?;
    } else if enabled == Some(false) && path.try_exists().context(READ_ERROR)? {
        std::fs::remove_file(&path).context(CHANGE_ERROR)?;
    }
    let actual = if path.try_exists().context(READ_ERROR)? {
        let entry = KeyFile::new();
        entry
            .load_from_file(path, KeyFileFlags::NONE)
            .context(READ_ERROR)?;
        !entry.boolean(GROUP, "Hidden").unwrap_or(false)
            && entry
                .boolean(GROUP, "X-GNOME-Autostart-enabled")
                .unwrap_or(true)
    } else {
        false
    };
    ensure!(enabled.is_none_or(|wanted| wanted == actual), CHANGE_ERROR);
    Ok(actual)
}

#[cfg(not(target_os = "linux"))]
fn update(item: &AutoLaunch, enabled: Option<bool>) -> Result<bool> {
    match enabled {
        Some(true) => item.enable().context(CHANGE_ERROR)?,
        Some(false) => item.disable().context(CHANGE_ERROR)?,
        None => (),
    }
    let actual = item.is_enabled().context(READ_ERROR)?;
    ensure!(enabled.is_none_or(|wanted| wanted == actual), CHANGE_ERROR);
    Ok(actual)
}

async fn access(window: WebviewWindow, enabled: Option<bool>) -> CommandResult<bool> {
    if window.label() != "settings" {
        return Err("此操作仅适用于设置窗口".into());
    }
    let app = window.app_handle().clone();
    blocking(move || {
        if enabled == Some(true) && restart_required() {
            anyhow::bail!("请退出旧进程并重新启动 GGGclip");
        }
        let item = login_item(&app)?;
        if enabled.is_some() {
            let state = app.state::<Arc<AppState>>();
            let _change = state.settings_change.lock().unwrap();
            // Record a manual choice even if initial registration had failed.
            state
                .store
                .lock()
                .unwrap()
                .set_local_value(LAST_PATH, Some(item.get_app_path()))?;
            update(&item, enabled)
        } else {
            update(&item, None)
        }
    })
    .await
}

#[tauri::command]
pub(super) async fn autostart_enabled(window: WebviewWindow) -> CommandResult<bool> {
    access(window, None).await
}

#[tauri::command]
pub(super) async fn set_autostart(window: WebviewWindow, enabled: bool) -> CommandResult<bool> {
    access(window, Some(enabled)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_arguments_and_effective_config_prevent_a_window_flash() {
        assert!(at_login(["GGGclip", "--autostart"]));
        assert!(at_login([OsStr::new("--autostart")]));
        assert!(!at_login([
            "GGGclip",
            "/tmp/--autostart",
            "--autostart=false"
        ]));
        let context = app_context();
        let main = context
            .config()
            .app
            .windows
            .iter()
            .find(|w| w.label == "main")
            .unwrap();
        assert!(!main.visible && !main.focus);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn avoid_translocated_login_items() {
        assert!(temporary_bundle(Path::new(
            "/private/var/folders/a/AppTranslocation/b/d/GGGclip.app/Contents/MacOS/gggclip"
        )));
        assert!(!temporary_bundle(Path::new(
            "/Applications/GGGclip.app/Contents/MacOS/gggclip"
        )));
    }

    // Use a fresh process so no concurrent test observes a different HOME.
    #[cfg(unix)]
    #[test]
    fn login_registration_round_trip() -> Result<()> {
        const CHILD: &str = "GGGCLIP_TEST_AUTOSTART_HOME";
        if let Some(profile) = std::env::var_os(CHILD) {
            let home = PathBuf::from(profile);
            assert_eq!(std::env::var_os("HOME").as_deref(), Some(home.as_os_str()));
            assert!(home.join("isolated-test").is_file());
            #[cfg(target_os = "macos")]
            let file = home.join("Library/LaunchAgents/GGGclip.plist");
            #[cfg(target_os = "linux")]
            let file = home.join("custom-config/autostart/GGGclip.desktop");
            let exe = home.join("test app");
            std::fs::write(&exe, "")?;
            let item = registration(&exe, "invalid.test.gggclip")?;
            assert!(!update(&item, None)?);
            assert!(!file.exists());
            let store = Store::open(&home.join("test.sqlite3"))?;
            initialize_once(&store, &item)?;
            assert_eq!(store.local_value(LAST_PATH)?.as_deref(), exe.to_str());
            assert!(update(&item, None)?);
            let contents = std::fs::read_to_string(&file)?;
            assert!(contents.contains(ARG));
            assert!(contents.contains("test app"));
            #[cfg(target_os = "macos")]
            assert!(contents.contains("invalid.test.gggclip") && contents.contains("RunAtLoad"));
            #[cfg(target_os = "linux")]
            {
                for disabled in ["Hidden=true", "X-GNOME-Autostart-enabled=false"] {
                    std::fs::write(&file, format!("{contents}\n{disabled}\n"))?;
                    assert!(!update(&item, None)?);
                    initialize_once(&store, &item)?;
                    assert!(!update(&item, None)?);
                    assert!(update(&item, Some(true))?);
                }
            }
            let moved = home.join("moved app");
            std::fs::rename(&exe, &moved)?;
            let moved_item = registration(&moved, "invalid.test.gggclip")?;
            initialize_once(&store, &moved_item)?;
            assert!(std::fs::read_to_string(&file)?.contains("moved app"));
            assert!(!update(&moved_item, Some(false))?);
            assert!(!file.exists());
            std::fs::rename(&moved, &exe)?;
            drop(store);
            let reopened = Store::open(&home.join("test.sqlite3"))?;
            initialize_once(&reopened, &item)?;
            assert!(!update(&item, None)?);
            assert!(update(&item, Some(true))?);
            assert!(!update(&item, Some(false))?);
            return Ok(());
        }
        let dir = tempfile::tempdir()?;
        std::fs::create_dir(dir.path().join("Library"))?;
        std::fs::write(dir.path().join("isolated-test"), "")?;
        let status = std::process::Command::new(std::env::current_exe()?)
            .arg("--exact")
            .arg(
                module_path!().split_once("::").unwrap().1.to_owned()
                    + "::login_registration_round_trip",
            )
            .arg("--nocapture")
            .env("HOME", dir.path())
            .env("XDG_CONFIG_HOME", dir.path().join("custom-config"))
            .env(CHILD, dir.path())
            .status()?;
        assert!(status.success());
        Ok(())
    }
}

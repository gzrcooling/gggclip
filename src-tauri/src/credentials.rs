//! The API key never belongs to the serializable Settings. A single lock
//! publishes the runtime preferences and their matching credential together.
use crate::{
    commands::AppState,
    model::{ModelSettings, Settings, local_model},
};
use keyring::{Entry, Error};
use sha2::{Digest, Sha256};
use std::sync::Arc;

const SERVICE: &str = "com.ggzrcooling.gggclipboard.model";
const ACCESS_ERROR: &str = "无法访问系统凭据库，请确认凭据库已解锁并允许 GGGclip 访问";
const INVALID_URL: &str = "请填写有效的 HTTP 或 HTTPS 模型服务地址，不能含凭据、查询参数或片段";
const INVALID_KEY: &str = "API 密钥格式无效";

pub type Credential = Result<Arc<str>, &'static str>;

#[derive(Clone)]
pub struct Preferences {
    pub settings: Settings,
    pub credential: Credential,
}

impl Preferences {
    pub fn load(settings: Settings) -> Self {
        Self::load_with(settings, |model| resolve(model, None, false))
    }

    fn load_with(settings: Settings, read: impl FnOnce(&ModelSettings) -> Credential) -> Self {
        // A fresh install has a default loopback URL. A custom service may
        // already have a key even when the model name hasn't been filled in.
        let model = &settings.model;
        let credential = if model.model.trim().is_empty()
            && (model.url == ModelSettings::default().url || model.service_url().is_err())
        {
            Ok(Arc::default())
        } else {
            read(model)
        };
        Self {
            settings,
            credential,
        }
    }

    pub fn model(&self) -> Result<(ModelSettings, Arc<str>), &'static str> {
        let config = &self.settings.model;
        match &self.credential {
            Ok(key) => Ok((config.clone(), key.clone())),
            // Only a direct loopback service can be used anonymously while the
            // vault is locked. Retain the error for the settings screen.
            Err(_) if config.service_url().is_ok_and(|url| local_model(&url)) => {
                Ok((config.clone(), Arc::default()))
            }
            Err(error) => Err(error),
        }
    }

    fn has_key(&self) -> bool {
        self.credential.as_ref().is_ok_and(|key| !key.is_empty())
    }

    // A locked or unavailable store must never displace a working key. No
    // vault access is needed at all for an already usable credential.
    pub fn reload(&mut self, interactive: bool) -> anyhow::Result<bool> {
        self.reload_with(|model| resolve(model, None, interactive))
    }

    fn reload_with(
        &mut self,
        read: impl FnOnce(&ModelSettings) -> Credential,
    ) -> anyhow::Result<bool> {
        if !self.has_key() {
            let key = read(&self.settings.model).map_err(anyhow::Error::msg)?;
            self.credential = Ok(key);
        }
        Ok(self.has_key())
    }

    pub fn save(
        &self,
        settings: &Settings,
        key: Option<&str>,
        persist: impl Fn(&Settings) -> anyhow::Result<()>,
    ) -> anyhow::Result<Self> {
        self.save_with(settings, key, persist, resolve)
    }

    fn save_with(
        &self,
        settings: &Settings,
        key: Option<&str>,
        persist: impl Fn(&Settings) -> anyhow::Result<()>,
        vault: impl FnOnce(&ModelSettings, Option<&str>, bool) -> Credential,
    ) -> anyhow::Result<Self> {
        // Save the non-secret settings first, so a failed SQLite write cannot
        // replace or remove a working credential. Restore them on a vault error.
        persist(settings)?;
        let credential = if let Some(key) = key {
            match vault(&settings.model, Some(key), true) {
                Ok(value) => Ok(value),
                Err(message) => {
                    persist(&self.settings)?;
                    anyhow::bail!(message);
                }
            }
        } else if self.settings.model.url == settings.model.url
            && (self.has_key()
                || !self.settings.model.model.trim().is_empty()
                || settings.model.model.trim().is_empty())
        {
            self.credential.clone()
        } else {
            vault(&settings.model, None, false)
        };
        Ok(Self {
            settings: settings.clone(),
            credential,
        })
    }
}

/// Retry only the saved service. The caller receives presence, never the key.
/// The settings writer serializes recovery with save, clear and index retries.
pub fn recover(state: &AppState, interactive: bool) -> anyhow::Result<bool> {
    let _writer = state.settings_change.lock().unwrap();
    let mut next = state.preferences.read().unwrap().clone();
    recover_locked(state, &mut next, interactive)
}

fn recover_locked(
    state: &AppState,
    next: &mut Preferences,
    interactive: bool,
) -> anyhow::Result<bool> {
    if next.has_key() {
        return Ok(true);
    }
    let available = next.reload(interactive)?;
    let mut current = state.preferences.write().unwrap();
    if current.credential != next.credential {
        current.credential = next.credential.clone();
        state.intelligence.invalidate();
    }
    Ok(available)
}

// A fixed-length account also keeps URLs with case-sensitive paths distinct
// on systems where the credential identifier is case-insensitive.
fn account(model: &ModelSettings) -> Result<String, &'static str> {
    let url = model.service_url().map_err(|_| INVALID_URL)?;
    Ok(format!("{:x}", Sha256::digest(url.as_str().as_bytes())))
}

// 0.1.2 preserved trailing slashes only on a URL that already ended in
// /chat/completions/. Use only that exact, explicitly configured URL. Never
// try other hosts, ports, API prefixes, or guessed variants of a base URL.
fn legacy_account(model: &ModelSettings) -> Option<String> {
    let raw = url::Url::parse(model.url.trim()).ok()?;
    let canonical = model.service_url().ok()?;
    if !raw.path().ends_with('/') || raw.as_str().trim_end_matches('/') != canonical.as_str() {
        return None;
    }
    Some(format!("{:x}", Sha256::digest(raw.as_str().as_bytes())))
}

fn access_model(
    model: &ModelSettings,
    key: Option<&str>,
    mut perform: impl FnMut(&str, Option<&str>) -> Credential,
) -> Credential {
    let current = account(model)?;
    if key == Some("") {
        // A successful clear must never expose a stale predecessor. Clear and
        // verify that item first, keeping the current key if removal fails.
        if let Some(legacy) = legacy_account(model) {
            perform(&legacy, key)?;
        }
    }
    let result = perform(&current, key)?;
    // Only NoEntry yields an empty read. Never fall back after an access
    // denial, an invalid credential, or an explicit clear.
    if key.is_none()
        && result.is_empty()
        && let Some(legacy) = legacy_account(model)
    {
        return perform(&legacy, None);
    }
    Ok(result)
}

fn resolve(model: &ModelSettings, key: Option<&str>, interactive: bool) -> Credential {
    if model.url.trim().is_empty() && key.is_none() {
        return Ok(Arc::default());
    }
    let read = || {
        access_model(model, key, |account, key| {
            let entry = Entry::new(SERVICE, account).map_err(|_| ACCESS_ERROR)?;
            access(&entry, key)
        })
    };
    #[cfg(target_os = "macos")]
    return keychain_access(interactive, read);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = interactive;
        read()
    }
}

// File-based Keychain interaction applies to the process, not the thread.
// Serialize all vault operations, including user-initiated tests and saves.
#[cfg(target_os = "macos")]
fn keychain_access(interactive: bool, read: impl FnOnce() -> Credential) -> Credential {
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        fn SecKeychainGetUserInteractionAllowed(previous: *mut u8) -> i32;
        fn SecKeychainSetUserInteractionAllowed(allowed: u8) -> i32;
    }
    struct Restore(u8);
    impl Drop for Restore {
        fn drop(&mut self) {
            // SAFETY: This value came from the matching getter under SERIAL.
            unsafe {
                SecKeychainSetUserInteractionAllowed(self.0);
            }
        }
    }
    let _access = SERIAL.lock().map_err(|_| ACCESS_ERROR)?;
    if interactive {
        return read();
    }
    let mut previous = 0;
    // SAFETY: Apple's Boolean is a byte. The output pointer lives for this call.
    if unsafe {
        SecKeychainGetUserInteractionAllowed(&mut previous) != 0
            || SecKeychainSetUserInteractionAllowed(0) != 0
    } {
        return Err(ACCESS_ERROR);
    }
    let _restore = Restore(previous);
    read()
}

/// An explicit connection test can unlock a locked vault, but an unsaved
/// draft or an older test must never replace the active key.
pub fn accept_test_key(state: &AppState, model: &ModelSettings, key: Arc<str>) {
    if key.is_empty() {
        return;
    }
    let _writer = state.settings_change.lock().unwrap();
    let mut next = state.preferences.read().unwrap().clone();
    if !next.has_key() && next.settings.model == *model {
        // The user may have cleared or replaced the key during the network
        // request. Confirm the current vault entry instead of reviving old data.
        let _ = recover_locked(state, &mut next, false);
    }
}

/// Check the draft configuration without publishing it to the indexer or
/// writing to the credential store. Only the synthetic test uses this key.
pub fn connection_test_key(model: &ModelSettings, key: Option<&str>) -> anyhow::Result<Arc<str>> {
    model.service_url()?;
    anyhow::ensure!(
        !model.model.trim().is_empty()
            && model.model.len() <= 256
            && !model.model.contains(char::is_control),
        "请填写有效的模型名称"
    );
    match key {
        None => resolve(model, None, true).or_else(|error| {
            if model.service_url().is_ok_and(|url| local_model(&url)) {
                Ok(Arc::default())
            } else {
                Err(anyhow::Error::msg(error))
            }
        }),
        Some("") => Ok(Arc::default()),
        Some(key) => {
            validate(key).map_err(anyhow::Error::msg)?;
            Ok(key.into())
        }
    }
}

fn validate(key: &str) -> Result<(), &'static str> {
    if key.len() > 4096 || !key.bytes().all(|byte| byte.is_ascii_graphic()) || key.is_empty() {
        return Err(INVALID_KEY);
    }
    Ok(())
}

fn access(entry: &Entry, key: Option<&str>) -> Credential {
    // Do not format platform errors. Some include credential attributes.
    match key {
        None => match entry.get_password() {
            Ok(key) => {
                validate(&key)?;
                Ok(key.into())
            }
            Err(Error::NoEntry) => Ok(Arc::default()),
            Err(_) => Err(ACCESS_ERROR),
        },
        Some("") => match entry.delete_credential() {
            // The macOS backend discards the status returned by
            // SecKeychainItemDelete. Confirm removal before reporting success.
            Ok(()) | Err(Error::NoEntry) if matches!(entry.get_password(), Err(Error::NoEntry)) => {
                Ok(Arc::default())
            }
            _ => Err("无法从系统凭据库删除 API 密钥，请确认已解锁并允许访问"),
        },
        Some(key) => {
            validate(key)?;
            entry.set_password(key).map_err(|error| match error {
                Error::TooLong(..) => "API 密钥超过系统凭据库的长度限制",
                _ => "无法将 API 密钥保存到系统凭据库，请确认已解锁并允许访问",
            })?;
            match entry.get_password() {
                Ok(saved) if saved == key => Ok(saved.into()),
                _ => Err("无法确认系统凭据库已保存 API 密钥，请解锁后重试"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyring::mock::MockCredential;

    fn model(url: &str) -> ModelSettings {
        ModelSettings {
            model: "test-model".into(),
            url: url.into(),
            ..ModelSettings::default()
        }
    }

    fn random_service() -> String {
        format!("https://{}.invalid:9443/api/V1", uuid::Uuid::new_v4())
    }

    fn mock_entry() -> Entry {
        Entry::new_with_credential(Box::<MockCredential>::default())
    }

    #[test]
    fn saving_a_key_before_naming_the_model_survives_restart_and_blank_input() {
        let entry = mock_entry();
        let unused = Preferences::load_with(Settings::default(), |_| panic!("fresh install"));
        let mut settings = Settings::default();
        settings.model.url = random_service();
        let saved = unused
            .save_with(
                &settings,
                Some("synthetic-key"),
                |_| Ok(()),
                |model, key, interactive| {
                    assert_eq!(model.url, settings.model.url);
                    assert!(interactive);
                    access(&entry, key)
                },
            )
            .unwrap();
        assert!(saved.has_key());
        let restarted = Preferences::load_with(saved.settings, |_| access(&entry, None));
        assert!(restarted.has_key());
        settings.model.model = "synthetic-model".into();
        let named = restarted
            .save_with(
                &settings,
                None,
                |_| Ok(()),
                |_, _, _| panic!("omitting a key must leave it intact"),
            )
            .unwrap();
        assert_eq!(named.credential.as_deref(), Ok("synthetic-key"));
        settings.model.url = random_service();
        let changed = named
            .save_with(
                &settings,
                None,
                |_| Ok(()),
                |model, key, interactive| {
                    assert_eq!(model.url, settings.model.url);
                    assert_eq!(key, None);
                    assert!(!interactive);
                    Ok(Arc::default())
                },
            )
            .unwrap();
        assert!(!changed.has_key());
        assert_eq!(access(&entry, None).as_deref(), Ok("synthetic-key"));
    }

    #[test]
    fn recovery_reads_only_missing_credentials_and_never_replaces_a_good_cache() {
        let mut preferences = Preferences {
            settings: Settings {
                model: model(&random_service()),
                ..Default::default()
            },
            credential: Err(ACCESS_ERROR),
        };
        assert!(preferences.reload_with(|_| Err(ACCESS_ERROR)).is_err());
        assert_eq!(preferences.credential, Err(ACCESS_ERROR));
        assert!(!preferences.reload_with(|_| Ok(Arc::default())).unwrap());
        assert!(preferences.reload_with(|_| Err(ACCESS_ERROR)).is_err());
        assert_eq!(preferences.credential.as_deref(), Ok(""));
        assert!(
            preferences
                .reload_with(|_| Ok("synthetic-key".into()))
                .unwrap()
        );
        assert!(
            preferences
                .reload_with(|_| panic!("cached credential"))
                .unwrap()
        );
        assert_eq!(preferences.credential.as_deref(), Ok("synthetic-key"));
    }

    #[test]
    fn only_the_explicit_legacy_endpoint_can_fall_back_after_no_entry() {
        let base = random_service();
        for suffix in [
            "",
            "/",
            "/chat/completions",
            "/chat/completions/chat/completions/",
        ] {
            let service = model(&format!("{base}{suffix}"));
            let mut reads = 0;
            access_model(&service, None, |id, key| {
                assert_eq!(id, account(&service).unwrap());
                assert_eq!(key, None);
                reads += 1;
                Ok(Arc::default())
            })
            .unwrap();
            assert_eq!(reads, 1);
        }
        let service = model(&format!("{base}/chat/completions/"));
        let current = account(&service).unwrap();
        let raw = format!("{:x}", Sha256::digest(service.url.as_bytes()));
        assert_ne!(current, raw);
        assert_eq!(legacy_account(&service), Some(raw.clone()));
        let mut names = Vec::new();
        let result = access_model(&service, None, |id, _| {
            names.push(id.to_owned());
            Err(ACCESS_ERROR)
        });
        assert_eq!(result, Err(ACCESS_ERROR));
        assert_eq!(names, std::slice::from_ref(&current));
        names.clear();
        let result = access_model(&service, None, |id, _| {
            names.push(id.to_owned());
            if id == raw {
                Ok("legacy".into())
            } else {
                Ok(Arc::default())
            }
        });
        assert_eq!(names, [current, raw]);
        assert_eq!(result.as_deref(), Ok("legacy"));
    }

    #[test]
    fn clearing_a_service_cannot_revive_its_legacy_credential() {
        let service = model(&format!("{}/chat/completions/", random_service()));
        let current = mock_entry();
        let old = mock_entry();
        let use_entry = |id: &str, key: Option<&str>| {
            if id == account(&service).unwrap() {
                access(&current, key)
            } else {
                assert_eq!(Some(id), legacy_account(&service).as_deref());
                access(&old, key)
            }
        };
        access(&old, Some("old")).unwrap();
        assert_eq!(
            access_model(&service, None, use_entry).as_deref(),
            Ok("old")
        );
        access_model(&service, Some("new"), use_entry).unwrap();
        assert_eq!(
            access_model(&service, None, use_entry).as_deref(),
            Ok("new")
        );
        old.get_credential()
            .downcast_ref::<MockCredential>()
            .unwrap()
            .set_error(Error::Invalid("synthetic".into(), "masked".into()));
        assert!(access_model(&service, Some(""), use_entry).is_err());
        assert_eq!(access(&current, None).as_deref(), Ok("new"));
        for _ in 0..2 {
            access_model(&service, Some(""), use_entry).unwrap();
            assert!(matches!(current.get_password(), Err(Error::NoEntry)));
            assert!(matches!(old.get_password(), Err(Error::NoEntry)));
            assert_eq!(access_model(&service, None, use_entry).as_deref(), Ok(""));
        }
    }

    #[test]
    fn successful_platform_write_or_delete_requires_a_matching_readback() {
        struct StaleEntry;
        impl keyring::credential::CredentialApi for StaleEntry {
            fn set_secret(&self, _: &[u8]) -> keyring::Result<()> {
                Ok(())
            }
            fn get_secret(&self) -> keyring::Result<Vec<u8>> {
                Ok(b"stale-key".to_vec())
            }
            fn delete_credential(&self) -> keyring::Result<()> {
                Ok(())
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
        let entry = Entry::new_with_credential(Box::new(StaleEntry));
        for key in ["new-key", ""] {
            let error = access(&entry, Some(key)).unwrap_err();
            assert!(!error.contains("stale-key") && !error.contains("new-key"));
        }
    }

    #[test]
    fn dormant_service_does_not_read_or_validate_a_credential() {
        let settings = Settings {
            model: ModelSettings {
                url: "not-configured".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let dormant = Preferences::load(settings);
        assert!(dormant.credential.unwrap().is_empty());
    }

    #[test]
    fn accounts_follow_the_exact_request_address() {
        let id = account(&model("https://Example.org:443/v1/")).unwrap();
        assert_eq!(
            id,
            account(&model("https://example.org/v1/chat/completions")).unwrap()
        );
        assert_eq!(
            id,
            account(&model("https://example.org/v1/chat/completions/")).unwrap()
        );
        for url in [
            "http://example.org/v1",
            "https://example.org/V1",
            "https://example.org:444/v1",
            "https://other.example.org/v1",
            "https://example.org/v2",
        ] {
            assert_ne!(id, account(&model(url)).unwrap());
        }
        for url in [
            "ftp://example.org/v1",
            "http://example.org:0/v1",
            "http://user:password@example.org",
            "http://example.org/v1?token=test",
            "https://user:password@example.org",
            "https://example.org/v1?token=test",
            "https://example.org/#fragment",
        ] {
            assert!(account(&model(url)).is_err());
        }
    }

    #[test]
    fn omitted_key_reads_and_empty_key_clears_idempotently() {
        let entry = Entry::new_with_credential(Box::<MockCredential>::default());
        assert!(access(&entry, None).unwrap().is_empty());
        access(&entry, Some("test-only")).unwrap();
        assert_eq!(&*access(&entry, None).unwrap(), "test-only");
        assert!(access(&entry, Some("a\nb")).is_err());
        assert_eq!(&*access(&entry, None).unwrap(), "test-only");
        access(&entry, Some("replacement")).unwrap();
        assert_eq!(&*access(&entry, None).unwrap(), "replacement");
        access(&entry, Some("")).unwrap();
        access(&entry, Some("")).unwrap();
        assert!(matches!(entry.get_password(), Err(Error::NoEntry)));
    }

    #[test]
    fn locked_vault_stops_requests_and_redacts_platform_errors() {
        let entry = Entry::new_with_credential(Box::<MockCredential>::default());
        let mock = entry
            .get_credential()
            .downcast_ref::<MockCredential>()
            .unwrap();
        for action in [None, Some(""), Some("test-only")] {
            mock.set_error(Error::Invalid("test".into(), "secret-text".into()));
            let preferences = Preferences {
                settings: Settings {
                    model: model("https://example.invalid/v1"),
                    ..Default::default()
                },
                credential: access(&entry, action),
            };
            let error = preferences.model().unwrap_err();
            assert!(!error.contains("secret-text"));
        }
    }

    #[test]
    fn synthetic_test_uses_transient_input_without_approving_clipboard_access() {
        let mut draft = model("https://example.invalid/v1");
        draft.model = "test".into();
        assert!(draft.endpoint().is_err());
        assert_eq!(
            &*connection_test_key(&draft, Some("temporary")).unwrap(),
            "temporary"
        );
        assert!(connection_test_key(&draft, Some("")).unwrap().is_empty());
        assert!(connection_test_key(&draft, Some("a\nb")).is_err());
        assert!(draft.endpoint().is_err());
        draft.url = "http://remote.invalid:8080/v1".into();
        assert_eq!(
            &*connection_test_key(&draft, Some("temporary")).unwrap(),
            "temporary"
        );
        assert!(draft.endpoint().is_err());
        draft.cloud_consent = true;
        assert_eq!(
            draft.endpoint().unwrap().as_str(),
            "http://remote.invalid:8080/v1/chat/completions"
        );
    }

    #[test]
    fn only_local_service_can_continue_when_locked() {
        let mut preferences = Preferences {
            settings: Settings::default(),
            credential: Err(ACCESS_ERROR),
        };
        assert!(preferences.model().unwrap().1.is_empty());
        assert!(preferences.credential.is_err());
        for address in ["https://example.invalid/v1", "http://192.168.0.2:8080/v1"] {
            preferences.settings.model = model(address);
            assert!(preferences.model().is_err());
        }
    }

    #[test]
    fn failed_write_restores_previous_settings() {
        let previous = Preferences {
            settings: Settings::default(),
            credential: Ok("test-only".into()),
        };
        let next = Settings {
            model: model(""),
            ..Settings::default()
        };
        let persisted = std::cell::RefCell::new(Settings::default());
        let result = previous.save(&next, Some("changed"), |value| {
            persisted.replace(value.clone());
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(persisted.borrow().model, previous.settings.model);
        assert_eq!(&*previous.model().unwrap().1, "test-only");
    }

    #[test]
    #[ignore = "requires an unlocked system credential store"]
    fn native_credential_roundtrip() {
        struct Cleanup(Entry);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = self.0.delete_credential();
            }
        }
        let id = uuid::Uuid::new_v4();
        let a = Settings {
            model: model(&format!("https://{id}.invalid/v1")),
            ..Settings::default()
        };
        let b = Settings {
            model: model(&format!("https://{id}.invalid/v2")),
            ..Settings::default()
        };
        let entry = Entry::new(SERVICE, &account(&a.model).unwrap()).unwrap();
        assert!(matches!(entry.get_password(), Err(Error::NoEntry)));
        let _cleanup = Cleanup(entry);
        let dir = tempfile::tempdir().unwrap();
        let store = crate::store::Store::open(&dir.path().join("test.sqlite3")).unwrap();
        let persist = |value: &Settings| store.save_settings(value);
        let key = "gggclip-isolated-test-only";
        let initial = Preferences::load(a.clone());
        initial.save(&a, Some(key), persist).unwrap();
        let loaded = Preferences::load(store.settings().unwrap());
        assert_eq!(&*loaded.model().unwrap().1, key);
        let mut draft = a.model.clone();
        draft.cloud_consent = true;
        draft.model = "test".into();
        assert_eq!(
            &*connection_test_key(&draft, Some("temporary")).unwrap(),
            "temporary"
        );
        assert!(connection_test_key(&draft, Some("")).unwrap().is_empty());
        assert_eq!(&*connection_test_key(&draft, None).unwrap(), key);
        draft.url = b.model.url.clone();
        assert!(connection_test_key(&draft, None).unwrap().is_empty());
        assert!(
            !serde_json::to_string(&loaded.settings)
                .unwrap()
                .contains(key)
        );
        let backup = dir.path().join("test.gggclipbackup");
        store.export(&backup).unwrap();
        assert!(
            !std::fs::read(backup)
                .unwrap()
                .windows(key.len())
                .any(|part| part == key.as_bytes())
        );
        let changed = loaded.save(&b, None, persist).unwrap();
        assert!(changed.model().unwrap().1.is_empty());
        let restored = changed.save(&a, None, persist).unwrap();
        assert_eq!(&*restored.model().unwrap().1, key);
        restored.save(&a, Some(""), persist).unwrap();
        assert!(matches!(_cleanup.0.get_password(), Err(Error::NoEntry)));
    }
}

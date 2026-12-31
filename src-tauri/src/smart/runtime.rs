use super::api::{self, Operation};
use crate::{
    commands::AppState,
    model::{ModelSettings, local_model},
};
use anyhow::{Result, anyhow, ensure};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub struct Runtime {
    active: Mutex<Generation>,
    pub(super) model_wake: Notify,
    pub(super) image_wake: Notify,
    pub(super) progress_wake: Notify,
}

#[derive(Default)]
struct Generation {
    config: CancellationToken,
    search: CancellationToken,
    translation: CancellationToken,
    cache: HashMap<String, (Vec<String>, Option<Instant>)>,
}

impl Runtime {
    // Called while the preferences writer is publishing a new configuration.
    // A -> B -> A and a rebuild on the same service must invalidate old jobs.
    pub fn invalidate(&self) {
        let mut active = self.active.lock().unwrap();
        active.config.cancel();
        *active = Generation::default();
        self.model_wake.notify_one();
    }

    pub(super) fn cancel_search(&self) {
        self.active.lock().unwrap().search.cancel();
    }

    pub(super) fn generation(&self) -> CancellationToken {
        self.active.lock().unwrap().config.clone()
    }

    pub(super) fn cached(&self, query: &str) -> Option<Vec<String>> {
        let active = self.active.lock().unwrap();
        let (terms, retry_at) = active.cache.get(query)?;
        retry_at
            .is_none_or(|time| time > Instant::now())
            .then(|| terms.clone())
    }

    pub(super) fn remember(&self, session: &Session, query: &str, result: &Result<Vec<String>>) {
        let mut active = self.active.lock().unwrap();
        if session.cancel.is_cancelled() {
            return;
        }
        if active.cache.len() >= 64
            && let Some(first) = active.cache.keys().next().cloned()
        {
            active.cache.remove(&first);
        }
        let entry = match result {
            Ok(terms) => (terms.clone(), None),
            Err(_) => (vec![], Some(Instant::now() + Duration::from_secs(20))),
        };
        active.cache.insert(query.into(), entry);
    }
}

pub(super) struct Session {
    pub config: ModelSettings,
    key: Arc<str>,
    pub cancel: CancellationToken,
}

impl Session {
    pub(super) fn new(state: &AppState, op: Operation) -> Result<Self> {
        let preferences = state.preferences.read().unwrap();
        let (config, key) = preferences.model().map_err(anyhow::Error::msg)?;
        ensure!(config.enabled, "大模型已停用");
        let url = config.endpoint()?;
        if op == Operation::Expand {
            ensure!(local_model(&url) || config.allow_search, "未授权发送搜索词");
        }
        let mut active = state.intelligence.active.lock().unwrap();
        let cancel = active.config.child_token();
        match op {
            Operation::Expand => {
                active.search.cancel();
                active.search = cancel.clone();
            }
            Operation::Translate => {
                active.translation.cancel();
                active.translation = cancel.clone();
            }
            _ => {}
        }
        Ok(Self {
            config,
            key,
            cancel,
        })
    }

    pub(super) fn check(&self) -> Result<()> {
        ensure!(
            !self.cancel.is_cancelled(),
            "配置或请求已变化，已取消旧任务"
        );
        Ok(())
    }

    pub(super) async fn send<T: DeserializeOwned>(
        &self,
        state: &AppState,
        op: Operation,
        data: Value,
    ) -> Result<T> {
        self.check()?;
        let result = tokio::select! {
            biased;
            _ = self.cancel.cancelled() => return Err(anyhow!("配置或请求已变化，已取消旧任务")),
            result = api::request(&state.client,&self.config,&self.key,op,data) => result,
        };
        self.check()?;
        result
    }
}

pub fn retry(state: &AppState, rebuild: bool) -> Result<()> {
    let _writer = state.settings_change.lock().unwrap();
    let mut preferences = state.preferences.read().unwrap().clone();
    let config = &preferences.settings.model;
    ensure!(config.enabled, "请先启用模型索引");
    let url = config.endpoint()?;
    if let Err(error) = preferences.reload(true)
        && !local_model(&url)
    {
        return Err(error);
    }
    let (_, key) = preferences.model().map_err(anyhow::Error::msg)?;
    if matches!(
        url.host_str(),
        Some("api.deepseek.com" | "api.deepseek.com.")
    ) {
        ensure!(!key.is_empty(), "请先填写 DeepSeek API 密钥");
    }
    let mut current = state.preferences.write().unwrap();
    current.credential = preferences.credential;
    // An explicit retry also wakes a worker paused after a model error.
    state.intelligence.invalidate();
    if rebuild {
        state.store.lock().unwrap().reset_ai()?;
        state.intelligence.progress_wake.notify_one();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generation_invalidates_all_jobs_and_cached_terms() {
        let runtime = Runtime::default();
        let job = Session {
            config: ModelSettings::default(),
            key: Arc::default(),
            cancel: runtime.generation().child_token(),
        };
        runtime.remember(&job, "hello", &Ok(vec!["greeting".into()]));
        assert_eq!(runtime.cached("hello"), Some(vec!["greeting".into()]));
        runtime.remember(&job, "failed", &Err(anyhow!("synthetic")));
        assert_eq!(runtime.cached("failed"), Some(vec![]));
        runtime.invalidate();
        assert!(job.check().is_err());
        assert!(runtime.cached("hello").is_none());
        runtime.remember(&job, "hello", &Ok(vec!["stale".into()]));
        assert!(runtime.cached("hello").is_none());
        assert!(!runtime.generation().is_cancelled());
    }
}

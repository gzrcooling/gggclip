//! A path owns one activity and its download history. Each fresh link gets a
//! different capability, even when it replaces a paused link for the same path.
mod http;
mod network;
#[cfg(test)]
mod tests;

use crate::{
    model::{Settings, now},
    store::Store,
};
use anyhow::{Context, Result, ensure};
use network::Network;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    net::Ipv4Addr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

fn new_id() -> String {
    Uuid::new_v4().simple().to_string()
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    id: String,
    peer: String,
    started: i64,
    status: String,
    bytes: u64,
    #[serde(skip)]
    link: String,
    #[serde(skip)]
    ended: Option<i64>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    pub id: String,
    pub path: String,
    name: String,
    pub url: String,
    pub minutes: u32,
    created: i64,
    pub expires: i64,
    pub status: String,
    error: Option<String>,
    downloads: Vec<Download>,
    #[serde(default)]
    has_shared: bool,
    // Keep a stable SQLite key across retries. Older versions used the link id.
    #[serde(default)]
    row: String,
}

impl Share {
    fn ongoing(&self) -> bool {
        matches!(self.status.as_str(), "starting" | "active")
            || self.downloads.iter().any(|d| d.status == "sending")
    }

    fn clearable(&self) -> bool {
        !self.ongoing() && self.status != "paused"
    }

    fn snapshot(&self) -> Self {
        // A browser may abort a probe and immediately request the same file again.
        // Keep the probe internally: if the second request also fails it reappears.
        let mut output = self.clone();
        output.downloads.retain(|d| {
            d.status != "interrupted"
                || d.ended
                    .is_none_or(|end| end.saturating_sub(d.started) > 3000)
                || !self.downloads.iter().any(|next| {
                    matches!(next.status.as_str(), "sending" | "finished")
                        && next.link == d.link
                        && next.peer == d.peer
                        && next.started.abs_diff(d.started) <= 3000
                        && next.ended.is_none_or(|end| end >= d.started)
                })
        });
        output
    }
}

#[derive(Clone)]
struct SharedFile {
    file: Arc<Mutex<File>>,
    length: u64,
}
impl SharedFile {
    fn open(path: &Path) -> Result<Self> {
        const UNAVAILABLE: &str = "无法读取文件，请确认文件存在且有访问权限。";
        let metadata = path.metadata().context(UNAVAILABLE)?;
        ensure!(
            !metadata.is_dir(),
            "暂不支持共享文件夹，请先压缩为 ZIP 文件。"
        );
        ensure!(metadata.is_file(), "{UNAVAILABLE}");
        let file = File::open(path).context(UNAVAILABLE)?;
        let metadata = file.metadata().context(UNAVAILABLE)?;
        ensure!(metadata.is_file(), "{UNAVAILABLE}");
        Ok(Self {
            file: Arc::new(Mutex::new(file)),
            length: metadata.len(),
        })
    }
}

struct Live {
    source: SharedFile,
    network: Network,
    port: u16,
    cancelled: CancellationToken,
    timer: CancellationToken,
}

impl Drop for Live {
    fn drop(&mut self) {
        self.timer.cancel()
    }
}

struct Pending {
    path: String,
    port: u16,
    cancelled: CancellationToken,
}

#[derive(Default)]
struct Inner {
    records: HashMap<String, Share>,
    by_path: HashMap<String, String>,
    live: HashMap<String, Live>,
    // Downloads that have passed the expiry deadline still belong to the path.
    pending: HashMap<String, Pending>,
    servers: HashMap<u16, http::Server>,
    external: bool,
    revoke_external: CancellationToken,
    disabled: bool,
    port: Option<u16>,
    notify: Option<Arc<dyn Fn() + Sync + Send>>,
}

impl Inner {
    fn changed(&mut self) {
        let in_use: HashSet<_> = self
            .live
            .values()
            .map(|live| live.port)
            .chain(self.pending.values().map(|transfer| transfer.port))
            .collect();
        self.servers.retain(|port, _| in_use.contains(port));
        if let Some(notify) = self.notify.clone() {
            // The callback may query tray state. Never invoke it under this lock.
            spawn(async move { notify() });
        }
    }

    fn interrupt(&mut self, id: &str) {
        if let Some(live) = self.live.get(id) {
            live.cancelled.cancel();
        }
        if let Some(record) = self.records.get_mut(id) {
            for d in &mut record.downloads {
                if let Some(pending) = self.pending.remove(&d.id) {
                    pending.cancelled.cancel();
                    d.status = "interrupted".into();
                    d.ended = Some(now());
                }
            }
        }
    }
}

fn spawn(task: impl Future<Output = ()> + Send + 'static) {
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(task);
    } else {
        tauri::async_runtime::spawn(task);
    }
}

#[derive(Clone)]
pub struct Shares {
    inner: Arc<Mutex<Inner>>,
    store: Arc<Mutex<Store>>,
}

impl Shares {
    pub fn new(store: Arc<Mutex<Store>>) -> Result<Self> {
        let history = store.lock().unwrap().share_history().unwrap_or_else(|_| {
            eprintln!("无法读取文件共享历史，继续启动剪贴板");
            Vec::new()
        });
        let mut inner = Inner::default();
        let mut obsolete = HashMap::<String, Vec<String>>::new();
        for json in history {
            let Ok(mut record) = serde_json::from_str::<Share>(&json) else {
                eprintln!("已跳过无法解析的文件共享记录");
                continue;
            };
            if record.id.is_empty()
                || record.path.is_empty()
                || inner
                    .records
                    .get(&record.id)
                    .is_some_and(|old| old.path != record.path)
            {
                eprintln!("已跳过标识错误的文件共享记录");
                continue;
            }
            if record.row.is_empty() {
                record.row = record.id.clone();
            }
            record.has_shared |= !record.url.is_empty() || !record.downloads.is_empty();
            record.url.clear();
            if matches!(record.status.as_str(), "active" | "paused" | "starting") {
                record.status = "ended".into();
            }
            for d in &mut record.downloads {
                if d.status == "sending" {
                    d.status = "interrupted".into();
                }
            }
            if let Some(id) = inner.by_path.get(&record.path)
                && let Some(mut old) = inner.records.remove(id)
            {
                if old.created > record.created {
                    std::mem::swap(&mut old, &mut record);
                }
                obsolete
                    .entry(record.path.clone())
                    .or_default()
                    .push(old.row);
                record.has_shared |= old.has_shared;
                record.downloads.extend(old.downloads);
                let mut seen = HashSet::new();
                record.downloads.retain(|d| seen.insert(d.id.clone()));
                record.downloads.sort_by_key(|d| d.started);
            }
            inner.by_path.insert(record.path.clone(), record.id.clone());
            inner.records.insert(record.id.clone(), record);
        }
        let shares = Self {
            inner: Arc::new(Mutex::new(inner)),
            store,
        };
        let inner = shares.inner.lock().unwrap();
        for (path, rows) in obsolete {
            let record = &inner.records[&inner.by_path[&path]];
            if shares.save(record).is_ok() {
                for row in rows {
                    if row != record.row {
                        let _ = shares.store.lock().unwrap().remove_share(&row);
                    }
                }
            }
        }
        drop(inner);
        Ok(shares)
    }

    fn save(&self, share: &Share) -> Result<()> {
        let mut record = share.snapshot();
        // On-disk activity never contains a reusable capability URL.
        record.url.clear();
        self.store
            .lock()
            .unwrap()
            .save_share(&record.row, &serde_json::to_string(&record)?)
    }

    pub fn set_notifier(&self, notify: impl Fn() + Sync + Send + 'static) {
        self.inner.lock().unwrap().notify = Some(Arc::new(notify));
    }

    pub fn ongoing(&self) -> bool {
        let mut inner = self.inner.lock().unwrap();
        self.expire(&mut inner);
        inner.records.values().any(|s| !s.clearable())
    }

    pub fn list(&self) -> Vec<Share> {
        let mut inner = self.inner.lock().unwrap();
        self.expire(&mut inner);
        let mut records: Vec<_> = inner.records.values().map(Share::snapshot).collect();
        records
            .sort_by_cached_key(|r| (!r.ongoing(), std::cmp::Reverse(r.created), r.name.clone()));
        records
    }

    pub fn active_link(&self, id: &str) -> Result<Share> {
        let mut inner = self.inner.lock().unwrap();
        self.expire(&mut inner);
        inner
            .records
            .get(id)
            .filter(|r| r.status == "active" && inner.live.contains_key(id))
            .map(Share::snapshot)
            .context("分享链接已停止或到期")
    }

    fn expire(&self, inner: &mut Inner) {
        let time = now();
        let mut expired = false;
        for record in inner.records.values_mut() {
            if matches!(record.status.as_str(), "active" | "paused") && record.expires <= time {
                record.status = "expired".into();
                record.url.clear();
                // Do not cancel active transfers. Each holds the original descriptor.
                inner.live.remove(&record.id);
                let _ = self.save(record);
                expired = true;
            }
        }
        if expired {
            inner.changed();
        }
    }

    fn timer(&self, deadline: i64, stop: CancellationToken) {
        let shares = self.clone();
        spawn(async move {
            loop {
                let remaining = deadline.saturating_sub(now()).clamp(0, 60_000) as u64;
                tokio::select! {
                    _=stop.cancelled()=>break,
                    _=tokio::time::sleep(Duration::from_millis(remaining))=>{
                        if now()>=deadline {
                            shares.expire(&mut shares.inner.lock().unwrap());
                            break;
                        }
                    }
                }
            }
        })
    }

    pub fn create(&self, path: &Path, minutes: u32, settings: &Settings) -> Result<Share> {
        self.create_batch(&[path.to_owned()], minutes, settings)?
            .pop()
            .context("共享已取消")
    }

    pub fn create_batch(
        &self,
        paths: &[PathBuf],
        minutes: u32,
        settings: &Settings,
    ) -> Result<Vec<Share>> {
        self.create_at(paths, minutes, settings, network::current)
    }

    fn create_at(
        &self,
        paths: &[PathBuf],
        minutes: u32,
        settings: &Settings,
        network: impl Fn() -> Result<Network>,
    ) -> Result<Vec<Share>> {
        ensure!(settings.sharing, "文件共享已关闭");
        ensure!((1..=1440).contains(&minutes), "分享时长应为 1 至 1440 分钟");
        let mut seen = HashSet::new();
        let mut jobs = Vec::new();
        for path in paths {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .context("无效的文件名")?;
            let path = path.to_str().context("无效的文件路径")?;
            if seen.insert(path) {
                jobs.push((path, name));
            }
        }
        // Register the entire drop first. Stop All can invalidate even queued jobs.
        let queued = {
            let mut inner = self.inner.lock().unwrap();
            ensure!(!inner.disabled, "文件共享已关闭");
            self.expire(&mut inner);
            let mut queued = Vec::new();
            for (path, name) in jobs {
                if let Some(old) = inner.by_path.get(path)
                    && matches!(inner.records[old].status.as_str(), "active" | "starting")
                {
                    queued.push((old.clone(), path, false));
                    continue;
                }
                let id = new_id();
                let previous = inner
                    .by_path
                    .insert(path.into(), id.clone())
                    .and_then(|old| {
                        if let Some(live) = inner.live.remove(&old) {
                            live.cancelled.cancel();
                        }
                        inner.records.remove(&old)
                    });
                let mut record = Share {
                    id: id.clone(),
                    path: path.into(),
                    name: name.into(),
                    url: String::new(),
                    minutes,
                    created: now(),
                    expires: 0,
                    status: "starting".into(),
                    error: None,
                    downloads: Vec::new(),
                    has_shared: false,
                    row: id.clone(),
                };
                if let Some(old) = previous {
                    record.row = old.row;
                    record.has_shared = old.has_shared;
                    record.downloads = old.downloads;
                }
                inner.records.insert(id.clone(), record);
                queued.push((id, path, true));
            }
            inner.changed();
            queued
        };
        let mut records = Vec::new();
        let mut result = Ok(());
        for (id, path, start) in queued {
            if start {
                if self
                    .inner
                    .lock()
                    .unwrap()
                    .records
                    .get(&id)
                    .is_none_or(|r| r.status != "starting")
                {
                    continue;
                }
                let opened =
                    SharedFile::open(Path::new(path)).and_then(|file| Ok((file, network()?)));
                let mut inner = self.inner.lock().unwrap();
                if inner.disabled
                    || inner
                        .records
                        .get(&id)
                        .is_none_or(|r| r.status != "starting")
                {
                    continue;
                }
                let requested = inner.port.unwrap_or(settings.share_port);
                let started = opened.and_then(|(source, net)| {
                    let port = self.start_server(&mut inner, &net, requested)?;
                    Ok(Live {
                        source,
                        network: net,
                        port,
                        cancelled: CancellationToken::new(),
                        timer: CancellationToken::new(),
                    })
                });
                let mut record = inner.records.remove(&id).unwrap();
                match started {
                    Ok(live) => {
                        record.status = "active".into();
                        record.url =
                            format!("http://{}:{}/download/{id}/", live.network.ip, live.port);
                        record.expires = now() + i64::from(minutes) * 60_000;
                        record.has_shared = true;
                        self.timer(record.expires, live.timer.clone());
                        inner.live.insert(id.clone(), live);
                    }
                    Err(error) => {
                        record.status = "failed".into();
                        record.error = Some(error.to_string());
                    }
                }
                if let Err(error) = self.save(&record) {
                    inner.live.remove(&id);
                    record.url.clear();
                    record.status = "failed".into();
                    record.error = Some("保存共享记录失败".into());
                    result = Err(error);
                }
                inner.records.insert(id.clone(), record);
                inner.changed();
            }
            if let Some(record) = self.inner.lock().unwrap().records.get(&id) {
                records.push(record.snapshot());
            }
        }
        result?;
        Ok(records)
    }

    fn start_server(&self, inner: &mut Inner, network: &Network, requested: u16) -> Result<u16> {
        if requested != 0 && inner.servers.contains_key(&requested) {
            return Ok(requested);
        }
        let ip = if requested == 0 || network.ip.is_loopback() {
            network.ip
        } else {
            Ipv4Addr::UNSPECIFIED
        };
        let listener = network::bind(ip, requested)?;
        let port = listener.local_addr()?.port();
        let server = http::listen(
            self.clone(),
            listener,
            port,
            if requested == 0 { 8 } else { 32 },
        )?;
        inner.servers.insert(port, server);
        Ok(port)
    }

    pub fn apply(&self, settings: &Settings) {
        let mut inner = self.inner.lock().unwrap();
        inner.disabled = !settings.sharing;
        inner.port = Some(settings.share_port);
        if inner.external && !settings.share_external {
            inner.revoke_external.cancel();
            inner.revoke_external = CancellationToken::new();
        }
        inner.external = settings.share_external;
        if inner.disabled {
            let _ = self.end_all(&mut inner);
        }
    }

    pub fn pause(&self, id: &str) -> Result<()> {
        let mut inner = self.inner.lock().unwrap();
        self.expire(&mut inner);
        ensure!(
            inner.records.get(id).is_some_and(Share::ongoing),
            "共享已停止或到期"
        );
        inner.interrupt(id);
        let record = inner.records.get_mut(id).unwrap();
        match record.status.as_str() {
            "starting" => record.status = "ended".into(),
            "active" => record.status = "paused".into(),
            _ => {}
        }
        let result = self.save(record);
        inner.changed();
        result
    }

    pub fn resume(&self, id: &str) -> Result<Share> {
        self.resume_at(id, network::current()?)
    }

    fn resume_at(&self, id: &str, network: Network) -> Result<Share> {
        let mut inner = self.inner.lock().unwrap();
        self.expire(&mut inner);
        let record = inner.records.get(id).context("找不到共享记录")?;
        ensure!(
            matches!(record.status.as_str(), "paused" | "expired"),
            "只有暂停的共享可以恢复"
        );
        if inner
            .live
            .get(id)
            .is_none_or(|s| s.network.ip != network.ip)
        {
            let path = PathBuf::from(&record.path);
            let minutes = record.minutes;
            drop(inner);
            return self
                .create_at(&[path], minutes, &Settings::default(), || {
                    Ok(network.clone())
                })?
                .pop()
                .context("共享已取消");
        }
        let mut record = record.clone();
        record.status = "active".into();
        self.save(&record)?;
        let live = inner.live.get_mut(id).unwrap();
        live.network = network;
        live.cancelled = CancellationToken::new();
        inner.records.insert(id.into(), record.clone());
        inner.changed();
        Ok(record.snapshot())
    }

    fn remove_locked(&self, inner: &mut Inner, id: &str) -> Result<()> {
        inner.interrupt(id);
        inner.live.remove(id);
        let Some(record) = inner.records.get_mut(id) else {
            return Ok(());
        };
        record.status = "ended".into();
        record.url.clear();
        self.store.lock().unwrap().remove_share(&record.row)?;
        inner.by_path.remove(&record.path);
        inner.records.remove(id);
        Ok(())
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        let mut inner = self.inner.lock().unwrap();
        let result = self.remove_locked(&mut inner, id);
        inner.changed();
        result
    }

    pub fn network(&self) -> Result<String> {
        let net = network::current()?;
        Ok(format!("{} · {}", net.name, net.ip))
    }

    pub fn stop_all(&self) -> Result<()> {
        let mut inner = self.inner.lock().unwrap();
        self.expire(&mut inner);
        self.end_all(&mut inner)
    }

    fn end_all(&self, inner: &mut Inner) -> Result<()> {
        inner.servers.clear();
        let mut result = Ok(());
        let ids: Vec<_> = inner
            .records
            .values()
            .filter(|s| !s.clearable())
            .map(|s| s.id.clone())
            .collect();
        for id in ids {
            inner.interrupt(&id);
            let record = inner.records.get_mut(&id).unwrap();
            record.status = "ended".into();
            record.url.clear();
            result = result.and(self.save(record));
        }
        inner.live.clear();
        inner.changed();
        result
    }

    pub fn clear_finished(&self) -> Result<()> {
        let mut inner = self.inner.lock().unwrap();
        self.expire(&mut inner);
        let ids: Vec<_> = inner
            .records
            .values()
            .filter(|s| s.clearable())
            .map(|s| s.id.clone())
            .collect();
        let mut result = Ok(());
        for id in ids {
            result = result.and(self.remove_locked(&mut inner, &id));
        }
        inner.changed();
        result
    }

    pub fn using_port(&self, port: u16) -> bool {
        self.inner.lock().unwrap().servers.contains_key(&port)
    }

    pub fn check_port(&self, port: u16) -> Result<u16> {
        if self.using_port(port) {
            return Ok(port);
        }
        Ok(network::bind(Ipv4Addr::UNSPECIFIED, port)?
            .local_addr()?
            .port())
    }
}

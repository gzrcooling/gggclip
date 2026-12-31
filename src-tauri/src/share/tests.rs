use super::*;
use tempfile::TempDir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};

fn loopback() -> Result<Network> {
    Ok(Network {
        name: "test".into(),
        ip: Ipv4Addr::LOCALHOST,
        mask: Ipv4Addr::new(255, 0, 0, 0),
    })
}

fn fixture() -> Result<(TempDir, Shares, PathBuf)> {
    let dir = tempfile::tempdir()?;
    let store = Arc::new(Mutex::new(Store::open(&dir.path().join("db"))?));
    let shares = Shares::new(store)?;
    let path = dir.path().join("样本 & one.txt");
    std::fs::write(&path, b"abcdefgh")?;
    Ok((dir, shares, path))
}

fn start(shares: &Shares, path: &Path) -> Result<Share> {
    shares
        .create_at(&[path.into()], 15, &Settings::default(), loopback)?
        .pop()
        .context("missing share")
}

fn port(record: &Share) -> u16 {
    url::Url::parse(&record.url)
        .unwrap()
        .port_or_known_default()
        .unwrap()
}

fn route(record: &Share) -> String {
    format!("/file/{}/{}", record.id, http::encoded_name(&record.name))
}

async fn request(
    record: &Share,
    method: &str,
    path: &str,
    headers: &str,
) -> Result<(TcpStream, String)> {
    timeout(Duration::from_secs(4), async {
        let port = port(record);
        let mut socket = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
        let host = if headers.contains("Host:") {
            String::new()
        } else {
            format!("Host: 127.0.0.1:{port}\r\n")
        };
        socket
            .write_all(format!("{method} {path} HTTP/1.1\r\n{host}{headers}\r\n").as_bytes())
            .await?;
        let mut bytes = String::new();
        socket.read_to_string(&mut bytes).await?;
        Ok::<_, anyhow::Error>((socket, bytes))
    })
    .await?
}

async fn wait_for(shares: &Shares, status: &str) -> Result<()> {
    timeout(Duration::from_secs(3), async {
        loop {
            if shares
                .list()
                .iter()
                .flat_map(|s| s.downloads.iter())
                .any(|d| d.status == status)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await?;
    Ok(())
}

#[tokio::test]
async fn direct_requests_validate_route_host_headers_and_filename() -> Result<()> {
    let (_dir, shares, path) = fixture()?;
    let record = start(&shares, &path)?;
    let page = format!("/download/{}/", record.id);
    let (_, html) = request(&record, "GET", &page, "Accept-Language: en-US\r\n").await?;
    assert!(
        html.contains("Download File") && html.contains("&amp;") && html.contains(&route(&record))
    );
    let (_, head) = request(&record, "HEAD", &route(&record), "Range: bytes=3-\r\n").await?;
    assert!(head.starts_with("HTTP/1.1 200") && head.ends_with("\r\n\r\n"));
    assert!(
        head.contains("Content-Length: 8")
            && head.contains("filename*=UTF-8''")
            && head.contains("text/plain")
    );
    for headers in [
        "Host: other.example\r\n",
        "Forwarded: for=test\r\n",
        "X-Forwarded-For: test\r\n",
        "X-Real-IP: 127.0.0.1\r\n",
    ] {
        assert!(
            request(&record, "GET", &page, headers)
                .await?
                .1
                .starts_with("HTTP/1.1 404")
        );
    }
    assert!(
        request(&record, "GET", "/file/not-a-link/x", "")
            .await?
            .1
            .starts_with("HTTP/1.1 404")
    );
    assert!(
        request(&record, "POST", &page, "")
            .await?
            .1
            .starts_with("HTTP/1.1 405")
    );
    assert!(
        request(&record, "GET", &route(&record), "Range: bytes=12-\r\n")
            .await?
            .1
            .starts_with("HTTP/1.1 416")
    );
    assert!(shares.list()[0].downloads.is_empty());
    shares.stop_all()
}

#[tokio::test]
async fn sent_requires_peer_close_and_full_span() -> Result<()> {
    let (_dir, shares, path) = fixture()?;
    let record = start(&shares, &path)?;
    let (socket, data) = request(&record, "GET", &route(&record), "Range: bytes=0-\r\n").await?;
    assert!(data.starts_with("HTTP/1.1 206") && data.ends_with("abcdefgh"));
    assert_eq!(shares.list()[0].downloads[0].status, "sending");
    drop(socket);
    wait_for(&shares, "finished").await?;
    let (_, data) = request(&record, "GET", &route(&record), "Range: bytes=2-3\r\n").await?;
    assert!(data.ends_with("cd"));
    wait_for(&shares, "partial").await?;
    let (_, data) = request(
        &record,
        "GET",
        &route(&record),
        "Range: bytes=2-3\r\nIf-Range: xyz\r\n",
    )
    .await?;
    assert!(data.starts_with("HTTP/1.1 200") && data.ends_with("abcdefgh"));
    shares.stop_all()
}

#[tokio::test]
async fn revoked_external_access_interrupts_only_external_downloads() -> Result<()> {
    let (_dir, shares, path) = fixture()?;
    let record = start(&shares, &path)?;
    shares.apply(&Settings {
        share_external: true,
        ..Settings::default()
    });
    let (external, _) = request(&record, "GET", &route(&record), "Host: other.example\r\n").await?;
    let (local, _) = request(&record, "GET", &route(&record), "").await?;
    shares.apply(&Settings::default());
    timeout(Duration::from_secs(2), async {
        while shares.inner.lock().unwrap().pending.len() != 1 {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    let inner = shares.inner.lock().unwrap();
    assert_eq!(inner.records[&record.id].downloads[0].status, "interrupted");
    assert_eq!(inner.records[&record.id].downloads[1].status, "sending");
    drop(inner);
    drop((external, local));
    shares.stop_all()
}

#[tokio::test]
async fn expiration_blocks_new_links_but_preserves_stoppable_download() -> Result<()> {
    let (dir, shares, path) = fixture()?;
    let large = dir.path().join("large.txt");
    File::create(&large)?.set_len(32 * 1024 * 1024)?;
    let record = start(&shares, &large)?;
    let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, port(&record))).await?;
    client
        .write_all(
            format!(
                "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n",
                route(&record),
                port(&record)
            )
            .as_bytes(),
        )
        .await?;
    client.read_exact(&mut [0; 1024]).await?;
    shares
        .inner
        .lock()
        .unwrap()
        .records
        .get_mut(&record.id)
        .unwrap()
        .expires = now() - 1;
    assert!(shares.active_link(&record.id).is_err());
    shares.clear_finished()?;
    assert_eq!(shares.list()[0].status, "expired");
    assert!(shares.ongoing() && shares.using_port(port(&record)));
    client.read_exact(&mut [0; 1024]).await?;
    shares.pause(&record.id)?;
    assert!(!shares.ongoing() && !shares.using_port(port(&record)));
    assert_eq!(shares.list()[0].downloads[0].status, "interrupted");
    let other = start(&shares, &path)?;
    shares.clear_finished()?;
    assert_eq!(shares.list()[0].id, other.id);
    shares.stop_all()
}

#[tokio::test]
async fn re_share_during_drain_keeps_old_completion_in_path_history() -> Result<()> {
    let (_dir, shares, path) = fixture()?;
    let old = start(&shares, &path)?;
    let (socket, _) = request(&old, "GET", &route(&old), "").await?;
    shares
        .inner
        .lock()
        .unwrap()
        .records
        .get_mut(&old.id)
        .unwrap()
        .expires = now() - 1;
    let fresh = start(&shares, &path)?;
    assert_ne!(old.id, fresh.id);
    assert!(shares.using_port(port(&old)));
    drop(socket);
    wait_for(&shares, "finished").await?;
    assert_eq!(shares.list().len(), 1);
    assert!(!shares.using_port(port(&old)));
    shares.stop_all()
}

#[tokio::test]
async fn pause_resume_keeps_open_file_and_replacement_invalidates_old_link() -> Result<()> {
    let (dir, shares, path) = fixture()?;
    let first = start(&shares, &path)?;
    let batch = shares.create_at(
        &[path.clone(), path.clone()],
        30,
        &Settings::default(),
        loopback,
    )?;
    assert_eq!(batch.len(), 1);
    assert_eq!(first.id, batch[0].id);
    assert_eq!(first.minutes, batch[0].minutes);
    shares.pause(&first.id)?;
    std::fs::rename(&path, dir.path().join("moved.txt"))?;
    std::fs::write(&path, b"replacement")?;
    let resumed = shares.resume_at(&first.id, loopback()?)?;
    assert_eq!(resumed.url, first.url);
    assert!(
        request(&resumed, "GET", &route(&resumed), "")
            .await?
            .1
            .ends_with("abcdefgh")
    );
    shares.pause(&first.id)?;
    let next = start(&shares, &path)?;
    assert_ne!(first.id, next.id);
    assert!(shares.active_link(&first.id).is_err());
    assert!(
        request(&next, "GET", &route(&next), "")
            .await?
            .1
            .ends_with("replacement")
    );
    shares.stop_all()
}

#[tokio::test]
async fn failed_history_write_cannot_undo_pause_or_enable_resume() -> Result<()> {
    let (dir, shares, path) = fixture()?;
    let record = start(&shares, &path)?;
    let token = shares.inner.lock().unwrap().live[&record.id]
        .cancelled
        .clone();
    let db = rusqlite::Connection::open(dir.path().join("db"))?;
    db.execute_batch(
        "CREATE TRIGGER fail BEFORE INSERT ON shares BEGIN SELECT RAISE(ABORT, 'fail'); END;",
    )?;
    assert!(shares.pause(&record.id).is_err());
    assert!(token.is_cancelled());
    assert!(shares.resume_at(&record.id, loopback()?).is_err());
    assert!(shares.active_link(&record.id).is_err());
    assert!(shares.stop_all().is_err());
    assert!(!shares.ongoing());
    Ok(())
}

#[tokio::test]
async fn closing_during_batch_invalidates_current_and_queued_jobs() -> Result<()> {
    let (dir, shares, path) = fixture()?;
    let other = dir.path().join("other.txt");
    std::fs::write(&other, "test")?;
    let records = shares.create_at(&[path.clone(), other], 15, &Settings::default(), || {
        assert!(shares.list().iter().all(|s| s.status == "starting"));
        assert_eq!(start(&shares, &path)?.status, "starting");
        shares.apply(&Settings {
            sharing: false,
            ..Settings::default()
        });
        loopback()
    })?;
    assert!(records.is_empty());
    assert!(shares.list().iter().all(|s| s.status == "ended"));
    assert!(!shares.ongoing());
    assert!(start(&shares, &path).is_err());
    Ok(())
}

#[tokio::test]
async fn fixed_port_is_shared_until_last_link_ends_and_settings_only_affect_new_links() -> Result<()>
{
    let (dir, shares, path) = fixture()?;
    let other = dir.path().join("other");
    std::fs::write(&other, "two")?;
    let fixed = network::bind(Ipv4Addr::LOCALHOST, 0)?.local_addr()?.port();
    shares.apply(&Settings {
        share_port: fixed,
        ..Settings::default()
    });
    let a = start(&shares, &path)?;
    let b = start(&shares, &other)?;
    assert_eq!(port(&a), fixed);
    assert_eq!(port(&b), fixed);
    assert_eq!(shares.check_port(fixed)?, fixed);
    shares.apply(&Settings::default());
    shares.remove(&a.id)?;
    assert!(shares.using_port(fixed));
    let c = start(&shares, &path)?;
    assert_ne!(port(&c), fixed);
    assert!(
        request(&b, "GET", &route(&a), "")
            .await?
            .1
            .starts_with("HTTP/1.1 404")
    );
    shares.pause(&b.id)?;
    shares.stop_all()?;
    assert!(!shares.using_port(fixed) && !shares.ongoing());
    assert!(shares.list().iter().all(|r| r.status == "ended"));
    shares.stop_all()?;
    shares.clear_finished()?;
    assert!(shares.list().is_empty());
    Ok(())
}

#[tokio::test]
async fn timer_releases_idle_listener_without_a_list_request() -> Result<()> {
    let (_dir, shares, path) = fixture()?;
    let active = start(&shares, &path)?;
    let deadline = now() + 25;
    shares
        .inner
        .lock()
        .unwrap()
        .records
        .get_mut(&active.id)
        .unwrap()
        .expires = deadline;
    shares.timer(deadline, CancellationToken::new());
    timeout(Duration::from_secs(2), async {
        while shares.using_port(port(&active)) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    assert_eq!(shares.list()[0].status, "expired");
    Ok(())
}

#[tokio::test]
async fn restart_skips_corruption_merges_legacy_duplicates_and_ends_downloads() -> Result<()> {
    let (_dir, shares, path) = fixture()?;
    let active = start(&shares, &path)?;
    let (socket, _) = request(&active, "GET", &route(&active), "").await?;
    let mut legacy = active.clone();
    legacy.created -= 1000;
    legacy.id = "older".into();
    legacy.row.clear();
    shares
        .store
        .lock()
        .unwrap()
        .save_share(&legacy.id, &serde_json::to_string(&legacy)?)?;
    shares.store.lock().unwrap().save_share("broken", "{")?;
    let restored = Shares::new(shares.store.clone())?;
    let records = restored.list();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].status, "ended");
    assert_eq!(records[0].id, active.id);
    assert_eq!(records[0].downloads[0].status, "interrupted");
    assert!(records[0].url.is_empty());
    assert_eq!(shares.store.lock().unwrap().share_history()?.len(), 2);
    drop(socket);
    shares.stop_all()
}

#[tokio::test]
async fn retry_suppression_requires_same_peer_link_and_live_or_complete_retry() -> Result<()> {
    let (_dir, shares, path) = fixture()?;
    let mut record = start(&shares, &path)?;
    let d = Download {
        id: "probe".into(),
        peer: "test".into(),
        started: 100,
        status: "interrupted".into(),
        bytes: 0,
        link: record.id.clone(),
        ended: Some(200),
    };
    let mut retry = Download {
        id: "retry".into(),
        started: 3100,
        status: "sending".into(),
        ended: None,
        ..d.clone()
    };
    record.downloads = vec![d, retry.clone()];
    assert_eq!(record.snapshot().downloads.len(), 1);
    retry.status = "finished".into();
    record.downloads[1] = retry.clone();
    assert_eq!(record.snapshot().downloads.len(), 1);
    for mismatch in [
        Download {
            link: "other".into(),
            ..retry.clone()
        },
        Download {
            peer: "other".into(),
            ..retry.clone()
        },
        Download {
            started: 3101,
            ..retry.clone()
        },
        Download {
            status: "partial".into(),
            ..retry.clone()
        },
    ] {
        record.downloads[1] = mismatch;
        assert_eq!(record.snapshot().downloads.len(), 2);
    }
    shares.stop_all()
}

#[tokio::test]
async fn fixed_port_can_be_rebound_immediately_after_stop_or_pause() -> Result<()> {
    let (_dir, shares, path) = fixture()?;
    let fixed = network::bind(Ipv4Addr::LOCALHOST, 0)?.local_addr()?.port();
    shares.apply(&Settings {
        share_port: fixed,
        ..Settings::default()
    });
    let first = start(&shares, &path)?;
    shares.pause(&first.id)?;
    let second = start(&shares, &path)?;
    assert_eq!(second.status, "active");
    assert_ne!(first.id, second.id);
    shares.stop_all()?;
    let third = start(&shares, &path)?;
    assert_eq!(third.status, "active");
    assert_eq!(port(&third), fixed);
    shares.remove(&third.id)?;
    assert!(network::bind(Ipv4Addr::LOCALHOST, fixed).is_ok());
    Ok(())
}

#[tokio::test]
async fn resume_recreates_link_after_address_change_or_expiry() -> Result<()> {
    let (_dir, shares, path) = fixture()?;
    let first = start(&shares, &path)?;
    shares.pause(&first.id)?;
    shares
        .inner
        .lock()
        .unwrap()
        .live
        .get_mut(&first.id)
        .unwrap()
        .network
        .ip = Ipv4Addr::new(192, 0, 2, 4);
    let second = shares.resume_at(&first.id, loopback()?)?;
    assert_ne!(first.id, second.id);
    shares.pause(&second.id)?;
    shares
        .inner
        .lock()
        .unwrap()
        .records
        .get_mut(&second.id)
        .unwrap()
        .expires = now() - 1;
    let third = shares.resume_at(&second.id, loopback()?)?;
    assert_eq!(third.minutes, first.minutes);
    assert_ne!(second.id, third.id);
    assert_eq!(shares.list().len(), 1);
    shares.stop_all()
}

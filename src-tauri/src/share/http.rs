//! One bounded HTTP/1 request per connection. Owning the TCP stream lets us
//! distinguish a queued final write from a peer that drained and closed it.
use super::{Download, Pending, SharedFile, Shares, new_id, now, spawn};
use socket2::SockRef;
use std::{
    fmt::Write as _,
    io::{self, Read, Seek, SeekFrom},
    net::{Ipv4Addr, SocketAddr},
    ops::Range,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    time::timeout,
};
use tokio_util::sync::CancellationToken;

const HEADER_LIMIT: usize = 16 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(10);
const PEER_TIMEOUT: Duration = Duration::from_secs(15);
const STALL_TIMEOUT: Duration = Duration::from_secs(300);

// The registry owns each socket. Closing the last link drops the listener
// synchronously so an immediate retry can bind the same fixed port.
pub(super) struct Server {
    listener: Arc<Mutex<Option<TcpListener>>>,
    stop: CancellationToken,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.cancel();
        self.listener.lock().unwrap().take();
    }
}

pub(super) fn listen(
    shares: Shares,
    listener: std::net::TcpListener,
    port: u16,
    limit: usize,
) -> io::Result<Server> {
    let runtime = tokio::runtime::Handle::try_current()
        .unwrap_or_else(|_| tauri::async_runtime::handle().inner().clone());
    let _context = runtime.enter();
    let listener = Arc::new(Mutex::new(Some(TcpListener::from_std(listener)?)));
    let stop = CancellationToken::new();
    let server = Server {
        listener: listener.clone(),
        stop: stop.clone(),
    };
    spawn(async move {
        let permits = Arc::new(Semaphore::new(limit));
        loop {
            let accepted = tokio::select! {
                biased;
                _=stop.cancelled()=>break,
                result=std::future::poll_fn(|cx|{
                    let guard=listener.lock().unwrap();
                    match guard.as_ref() {
                        Some(socket)=>socket.poll_accept(cx),
                        None=>std::task::Poll::Pending,
                    }
                })=>result,
            };
            let Ok((socket, SocketAddr::V4(peer))) = accepted else {
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            };
            let Ok(permit) = permits.clone().try_acquire_owned() else {
                continue;
            };
            let peer = *peer.ip();
            {
                let inner = shares.inner.lock().unwrap();
                if !inner.live.values().any(|live| {
                    live.port == port
                        && !live.cancelled.is_cancelled()
                        && (inner.external || live.network.contains(peer))
                }) {
                    continue;
                }
            }
            let shares = shares.clone();
            let stop = stop.clone();
            spawn(async move {
                let _permit = permit;
                serve(shares, socket, port, peer, stop).await;
            });
        }
    });
    Ok(server)
}

struct Request {
    method: String,
    path: String,
    host: String,
    proxy: bool,
    range: Option<String>,
    chinese: bool,
}

impl Request {
    fn parse(data: &[u8]) -> Option<Self> {
        let mut fields = [httparse::EMPTY_HEADER; 128];
        let mut parsed = httparse::Request::new(&mut fields);
        if !parsed.parse(data).ok()?.is_complete() {
            return None;
        }
        let method = parsed.method?;
        let path = parsed.path?.split('?').next()?;
        let mut host = None;
        let mut proxy = false;
        let mut range = None;
        let mut conditional = false;
        let mut chinese = true;
        for field in parsed.headers.iter() {
            let name = field.name.to_ascii_lowercase();
            let value = String::from_utf8_lossy(field.value).trim().to_owned();
            match name.as_str() {
                "host" => {
                    if host.replace(value).is_some() {
                        return None;
                    }
                }
                "range" => {
                    if range.replace(value).is_some() {
                        return None;
                    }
                }
                "if-range" => conditional = true,
                "forwarded" | "x-real-ip" => proxy = true,
                "accept-language" => chinese = value.to_ascii_lowercase().starts_with("zh"),
                _ if name.starts_with("x-forwarded-") => proxy = true,
                _ => {}
            }
        }
        if conditional || method != "GET" {
            range = None;
        }
        Some(Self {
            method: method.into(),
            path: path.into(),
            host: host.unwrap_or_default(),
            proxy,
            range,
            chinese,
        })
    }
}

async fn read_request(socket: &mut TcpStream) -> Result<Request, &'static str> {
    let mut data = vec![0; HEADER_LIMIT];
    let mut offset = 0;
    while offset < data.len() {
        let n = socket
            .read(&mut data[offset..])
            .await
            .map_err(|_| "400 Bad Request")?;
        if n == 0 {
            return Err("400 Bad Request");
        }
        let start = offset.saturating_sub(3);
        offset += n;
        if data[start..offset].windows(4).any(|s| s == b"\r\n\r\n") {
            return Request::parse(&data[..offset]).ok_or("400 Bad Request");
        }
    }
    Err("431 Request Header Fields Too Large")
}

fn decimal(raw: &str) -> Option<u64> {
    if raw.is_empty() || !raw.bytes().all(|n| n.is_ascii_digit()) {
        return None;
    }
    Some(raw.parse().unwrap_or(u64::MAX))
}

// None means no applicable range. Err means a recognized but unsatisfiable one.
fn byte_range(value: Option<&str>, size: u64) -> Result<Option<Range<u64>>, ()> {
    let Some(raw) = value.filter(|v| {
        v.get(..6).is_some_and(|s| s.eq_ignore_ascii_case("bytes=")) && !v.contains(',')
    }) else {
        return Ok(None);
    };
    let (first, last) = raw[6..].split_once('-').ok_or(())?;
    let span = if first.is_empty() {
        size.saturating_sub(decimal(last).ok_or(())?)..size
    } else {
        let start = decimal(first).ok_or(())?;
        let end = if last.is_empty() {
            size
        } else {
            decimal(last).ok_or(())?.saturating_add(1).min(size)
        };
        start..end
    };
    if span.is_empty() {
        Err(())
    } else {
        Ok(Some(span))
    }
}

fn safe(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-')
}

pub(super) fn encoded_name(name: &str) -> String {
    let mut result = String::new();
    for byte in name.bytes() {
        if safe(byte) {
            result.push(char::from(byte));
        } else {
            let _ = write!(result, "%{byte:02X}");
        }
    }
    result
}

fn landing(name: &str, path: &str, chinese: bool) -> String {
    let name = name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let (lang, action) = if chinese {
        ("zh", "下载文件")
    } else {
        ("en", "Download File")
    };
    format!(
        r#"<!doctype html>
<html lang="{lang}"><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light dark"><title>{action} · GGGclip</title>
<style>
body {{ font:1rem system-ui; margin:12vh auto 0; padding:1.5rem; max-width:30rem; text-align:center; }}
h1 {{ font-size:1.35rem; overflow-wrap:anywhere; }}
a {{ display:inline-block; color:white; background:#2455ac; padding:.75rem 1.5rem; border-radius:.65rem; text-decoration:none; font-weight:600; }}
</style>
<main><h1>{name}</h1><a href="{path}">{action}</a></main></html>"#
    )
}

fn header(status: &str, length: u64, extra: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n{extra}\r\n"
    )
}

struct Transfer {
    id: String,
    source: SharedFile,
    span: Range<u64>,
    written: u64,
}

struct Response {
    initial: String,
    file: Option<Transfer>,
    cancelled: CancellationToken,
    revoked: CancellationToken,
}

impl Shares {
    fn prepare(&self, request: Request, port: u16, peer: Ipv4Addr) -> Result<Response, String> {
        let missing = || header("404 Not Found", 0, "");
        let mut inner = self.inner.lock().unwrap();
        self.expire(&mut inner);
        let id = request.path.split('/').nth(2).ok_or_else(missing)?;
        let live = inner
            .live
            .get(id)
            .filter(|live| live.port == port && !live.cancelled.is_cancelled())
            .ok_or_else(missing)?;
        let host = live.network.ip;
        let direct = live.network.contains(peer)
            && !request.proxy
            && (request.host == format!("{host}:{port}")
                || port == 80 && request.host == host.to_string());
        if request.host.is_empty() || !(direct || inner.external) {
            return Err(missing());
        }
        let record = &inner.records[id];
        let encoded = encoded_name(&record.name);
        let path = format!("/file/{id}/{encoded}");
        let page = request.path == format!("/download/{id}/");
        if !page && request.path != path {
            return Err(missing());
        }
        if !matches!(request.method.as_str(), "HEAD" | "GET") {
            return Err(header("405 Method Not Allowed", 0, "Allow: GET, HEAD\r\n"));
        }
        let get = request.method == "GET";
        let mut response = Response {
            initial: String::new(),
            file: None,
            cancelled: live.cancelled.clone(),
            revoked: if direct {
                CancellationToken::new()
            } else {
                inner.revoke_external.clone()
            },
        };
        if page {
            let body = landing(&record.name, &path, request.chinese);
            response.initial = header(
                "200 OK",
                body.len() as u64,
                "Content-Type: text/html; charset=utf-8\r\n",
            );
            if get {
                response.initial.push_str(&body);
            }
            return Ok(response);
        }
        let source = live.source.clone();
        let size = source.length;
        let fallback: String = record
            .name
            .chars()
            .map(|c| {
                if c.is_ascii() && safe(c as u8) {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let mime = mime_guess::from_path(&record.name).first_or_octet_stream();
        let mut extra = format!(
            "Content-Type: {mime}\r\nContent-Disposition: attachment; filename=\"{fallback}\"; filename*=UTF-8''{encoded}\r\nAccept-Ranges: bytes\r\n"
        );
        let (status, span) = match byte_range(request.range.as_deref(), size) {
            Ok(None) => ("200 OK", 0..size),
            Ok(Some(span)) => {
                let _ = write!(
                    extra,
                    "Content-Range: bytes {}-{}/{size}\r\n",
                    span.start,
                    span.end - 1
                );
                ("206 Partial Content", span)
            }
            Err(()) => {
                return Err(header(
                    "416 Range Not Satisfiable",
                    0,
                    &format!("Accept-Ranges: bytes\r\nContent-Range: bytes */{size}\r\n"),
                ));
            }
        };
        response.initial = header(status, span.end - span.start, &extra);
        if get {
            let download = new_id();
            let pending = Pending {
                path: record.path.clone(),
                port,
                cancelled: response.cancelled.clone(),
            };
            let record = inner.records.get_mut(id).unwrap();
            record.downloads.push(Download {
                id: download.clone(),
                peer: peer.to_string(),
                started: now(),
                status: "sending".into(),
                bytes: 0,
                link: id.into(),
                ended: None,
            });
            let _ = self.save(record);
            inner.pending.insert(download.clone(), pending);
            response.file = Some(Transfer {
                id: download,
                source,
                span,
                written: 0,
            });
            inner.changed();
        }
        Ok(response)
    }

    fn finish(&self, file: Transfer, complete: bool) {
        let mut inner = self.inner.lock().unwrap();
        let Some(pending) = inner.pending.remove(&file.id) else {
            return;
        };
        // The same path may already have a new link while an old transfer drains.
        if let Some(id) = inner.by_path.get(&pending.path).cloned()
            && let Some(record) = inner.records.get_mut(&id)
            && let Some(d) = record.downloads.iter_mut().find(|d| d.id == file.id)
        {
            d.status = if !complete {
                "interrupted"
            } else if file.span == (0..file.source.length) {
                "finished"
            } else {
                "partial"
            }
            .into();
            d.bytes = file.written;
            d.ended = Some(now());
            let _ = self.save(record);
        }
        inner.changed();
    }
}

async fn send(
    socket: &mut TcpStream,
    initial: &str,
    file: Option<&mut Transfer>,
) -> io::Result<()> {
    timeout(STALL_TIMEOUT, socket.write_all(initial.as_bytes())).await??;
    if let Some(file) = file {
        let mut offset = file.span.start;
        while offset < file.span.end {
            let size = (file.span.end - offset).min(64 * 1024) as usize;
            let handle = file.source.file.clone();
            let read = tokio::task::spawn_blocking(move || -> io::Result<Vec<u8>> {
                let mut handle = handle.lock().unwrap();
                handle.seek(SeekFrom::Start(offset))?;
                let mut bytes = vec![0; size];
                handle.read_exact(&mut bytes)?;
                Ok(bytes)
            });
            let bytes = timeout(STALL_TIMEOUT, read).await???;
            timeout(STALL_TIMEOUT, socket.write_all(&bytes)).await??;
            file.written += size as u64;
            offset += size as u64;
        }
    }
    socket.shutdown().await?;
    if timeout(PEER_TIMEOUT, socket.read(&mut [0])).await?? != 0 {
        return Err(io::Error::other("连接未正常结束"));
    }
    Ok(())
}

async fn serve(
    shares: Shares,
    mut socket: TcpStream,
    port: u16,
    peer: Ipv4Addr,
    stop: CancellationToken,
) {
    let request = tokio::select! {
        _=stop.cancelled()=>return,
        result=timeout(READ_TIMEOUT,read_request(&mut socket))=>match result {
            Ok(request)=>request,
            Err(_)=>return,
        }
    };
    let prepared = request
        .map_err(|status| header(status, 0, ""))
        .and_then(|r| shares.prepare(r, port, peer));
    let mut response = match prepared {
        Ok(response) => response,
        Err(message) => {
            let _ = timeout(READ_TIMEOUT, socket.write_all(message.as_bytes())).await;
            return;
        }
    };
    let completed = tokio::select! {
        biased;
        _=stop.cancelled()=>false,
        _=response.cancelled.cancelled()=>false,
        _=response.revoked.cancelled()=>false,
        result=send(&mut socket,&response.initial,response.file.as_mut())=>result.is_ok(),
    };
    if !completed {
        // Drop unsent kernel buffers as well when the user revokes this transfer.
        let _ = SockRef::from(&socket).set_linger(Some(Duration::ZERO));
    }
    drop(socket);
    if let Some(file) = response.file {
        shares.finish(file, completed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_and_request_headers() {
        assert_eq!(byte_range(Some("bytes=2-8"), 4), Ok(Some(2..4)));
        assert_eq!(byte_range(Some("BYTES=-2"), 4), Ok(Some(2..4)));
        assert_eq!(byte_range(Some("bytes=0-"), 4), Ok(Some(0..4)));
        assert_eq!(
            byte_range(Some("bytes=-9999999999999999999999999"), 4),
            Ok(Some(0..4))
        );
        for invalid in ["bytes=4-", "bytes=3-1", "bytes=-0", "bytes=+2-", "bytes=-"] {
            assert_eq!(byte_range(Some(invalid), 4), Err(()));
        }
        assert_eq!(byte_range(Some("bytes=0-"), 0), Err(()));
        assert_eq!(byte_range(Some("chunks=0-1"), 4), Ok(None));
        assert_eq!(byte_range(Some("bytes=0-1,2-3"), 4), Ok(None));
        for header in ["Host: x\r\nHost: y", "Range: bytes=0-\r\nRange: bytes=2-"] {
            assert!(
                Request::parse(format!("GET / HTTP/1.1\r\n{header}\r\n\r\n").as_bytes()).is_none()
            );
        }
        assert!(
            Request::parse(b"GET / HTTP/1.1\r\nRange: bytes=0-1\r\nIf-Range: whatever\r\n\r\n")
                .unwrap()
                .range
                .is_none()
        );
    }
}

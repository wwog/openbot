//! 受限网络代理：子进程只能连本机代理，代理按域名 allowlist 放行 CONNECT/HTTP。
//! 负责握手、域名匹配、上游连接和双向转发；不负责 TLS 解密，也不改请求内容。
//! allowlist 为空时不启动代理（调用方应使用全网络或完全断网）。

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

const MAX_HEADER_BYTES: usize = 64 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const TUNNEL_IDLE_TIMEOUT: Duration = Duration::from_secs(600);
const MAX_CONNECTIONS: usize = 32;

/// 一次 exec 会话里的代理；Drop 时取消监听并断开所有转发。
pub struct NetworkProxy {
    addr: SocketAddr,
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

impl NetworkProxy {
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
}

impl Drop for NetworkProxy {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.task.abort();
    }
}

/// 启动本地代理；allowlist 必须非空。
pub async fn start(allow: Vec<String>) -> io::Result<NetworkProxy> {
    let allow = Arc::new(AllowList::new(allow));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let cancel = CancellationToken::new();
    let task_cancel = cancel.clone();
    let semaphore = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let task = tokio::spawn(async move {
        loop {
            tokio::select! {
                () = task_cancel.cancelled() => break,
                accepted = listener.accept() => {
                    let Ok((stream, _)) = accepted else { break };
                    let allow = allow.clone();
                    let semaphore = semaphore.clone();
                    tokio::spawn(async move {
                        let Ok(_permit) = semaphore.acquire_owned().await else { return };
                        let _ = handle(stream, allow).await;
                    });
                }
            }
        }
    });
    Ok(NetworkProxy { addr, cancel, task })
}

#[derive(Debug, Clone)]
enum Entry {
    Exact(String),
    Suffix(String),
}

/// 域名 allowlist；`*.example.com` 匹配子域，普通条目精确匹配。
#[derive(Debug, Clone, Default)]
pub struct AllowList {
    entries: Vec<Entry>,
}

impl AllowList {
    #[must_use]
    pub fn new(allow: Vec<String>) -> Self {
        let entries = allow
            .into_iter()
            .map(|entry| entry.trim().trim_end_matches('.').to_ascii_lowercase())
            .filter(|entry| !entry.is_empty())
            .map(|entry| match entry.strip_prefix("*.") {
                Some(suffix) => Entry::Suffix(suffix.to_owned()),
                None => Entry::Exact(entry),
            })
            .collect();
        Self { entries }
    }

    #[must_use]
    pub fn allows(&self, host: &str, port: u16) -> bool {
        let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
        let host_port = format!("{host}:{port}");
        self.entries.iter().any(|entry| match entry {
            Entry::Exact(expected) => host == *expected || host_port == *expected,
            Entry::Suffix(suffix) => {
                host.len() > suffix.len()
                    && host.ends_with(suffix)
                    && host.as_bytes()[host.len() - suffix.len() - 1] == b'.'
            }
        })
    }
}

async fn handle(mut client: TcpStream, allow: Arc<AllowList>) -> io::Result<()> {
    let mut buffer = Vec::with_capacity(8 * 1024);
    let header_end = match tokio::time::timeout(
        Duration::from_secs(10),
        read_headers(&mut client, &mut buffer),
    )
    .await
    {
        Ok(Ok(end)) => end,
        _ => return reject(&mut client).await,
    };
    let header = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
    let extra = buffer[header_end..].to_vec();
    let mut lines = header.split("\r\n");
    let Some(request_line) = lines.next() else {
        return reject(&mut client).await;
    };
    let mut parts = request_line.split_whitespace();
    let (Some(method), Some(target), Some(version)) = (parts.next(), parts.next(), parts.next())
    else {
        return reject(&mut client).await;
    };

    if method.eq_ignore_ascii_case("CONNECT") {
        let Some((host, port)) = split_host_port(target, 443) else {
            return reject(&mut client).await;
        };
        if !allow.allows(&host, port) {
            return forbid(&mut client).await;
        }
        let mut upstream = match connect(&host, port).await {
            Ok(stream) => stream,
            Err(_) => return bad_gateway(&mut client).await,
        };
        client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await?;
        let _ = tokio::time::timeout(
            TUNNEL_IDLE_TIMEOUT,
            tokio::io::copy_bidirectional(&mut client, &mut upstream),
        )
        .await;
        return Ok(());
    }

    // 明文 HTTP：支持 absolute-form 和 origin-form。
    let (host, port, origin) = match parse_http_target(target) {
        Some(parsed) => parsed,
        None => {
            let Some(host) = host_header(&buffer[..header_end]) else {
                return reject(&mut client).await;
            };
            let Some((host, port)) = split_host_port(&host, 80) else {
                return reject(&mut client).await;
            };
            (host, port, target.to_owned())
        }
    };
    if !allow.allows(&host, port) {
        return forbid(&mut client).await;
    }
    let mut upstream = match connect(&host, port).await {
        Ok(stream) => stream,
        Err(_) => return bad_gateway(&mut client).await,
    };
    let mut request = format!("{method} {origin} {version}\r\n");
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let name = line.split(':').next().unwrap_or("").to_ascii_lowercase();
        if name == "proxy-connection" || name == "proxy-authorization" {
            continue;
        }
        request.push_str(line);
        request.push_str("\r\n");
    }
    request.push_str("\r\n");
    upstream.write_all(request.as_bytes()).await?;
    if !extra.is_empty() {
        upstream.write_all(&extra).await?;
    }
    let _ = tokio::time::timeout(
        TUNNEL_IDLE_TIMEOUT,
        tokio::io::copy_bidirectional(&mut client, &mut upstream),
    )
    .await;
    Ok(())
}

async fn read_headers(stream: &mut TcpStream, buffer: &mut Vec<u8>) -> io::Result<usize> {
    let mut chunk = [0_u8; 4096];
    loop {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "EOF"));
        }
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(index) = complete_request_len(buffer) {
            return Ok(index);
        }
        if buffer.len() > MAX_HEADER_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "header too large",
            ));
        }
    }
}

/// 用 httparse 判定请求头是否完整；同时拒绝非法 header 语法。
fn complete_request_len(buffer: &[u8]) -> Option<usize> {
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut request = httparse::Request::new(&mut headers);
    match request.parse(buffer) {
        Ok(httparse::Status::Complete(len)) => Some(len),
        _ => None,
    }
}

fn split_host_port(target: &str, default_port: u16) -> Option<(String, u16)> {
    if let Some(rest) = target.strip_prefix('[') {
        // IPv6 literal: [::1]:443
        let end = rest.find(']')?;
        let host = rest[..end].to_owned();
        let port = rest[end + 1..]
            .strip_prefix(':')
            .and_then(|port| port.parse().ok())
            .unwrap_or(default_port);
        return Some((host, port));
    }
    match target.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') => {
            Some((host.to_owned(), port.parse().unwrap_or(default_port)))
        }
        _ => Some((target.to_owned(), default_port)),
    }
}

fn parse_http_target(target: &str) -> Option<(String, u16, String)> {
    let rest = target
        .strip_prefix("http://")
        .or_else(|| target.strip_prefix("HTTP://"))?;
    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/"),
    };
    let (host, port) = split_host_port(authority, 80)?;
    Some((host, port, path.to_owned()))
}

fn host_header(buffer: &[u8]) -> Option<String> {
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut request = httparse::Request::new(&mut headers);
    let httparse::Status::Complete(_) = request.parse(buffer).ok()? else {
        return None;
    };
    request
        .headers
        .iter()
        .find(|header| header.name.eq_ignore_ascii_case("host"))
        .map(|header| String::from_utf8_lossy(header.value).trim().to_owned())
}

async fn connect(host: &str, port: u16) -> io::Result<TcpStream> {
    let addrs = tokio::net::lookup_host((host, port)).await?;
    let mut last_error = None;
    for addr in addrs {
        match tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(addr)).await {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(error)) => last_error = Some(error),
            Err(error) => {
                last_error = Some(io::Error::new(io::ErrorKind::TimedOut, error));
            }
        }
    }
    Err(last_error.unwrap_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no address")))
}

async fn reject(client: &mut TcpStream) -> io::Result<()> {
    respond(client, "400 Bad Request").await
}

async fn forbid(client: &mut TcpStream) -> io::Result<()> {
    respond(client, "403 Forbidden").await
}

async fn bad_gateway(client: &mut TcpStream) -> io::Result<()> {
    respond(client, "502 Bad Gateway").await
}

async fn respond(client: &mut TcpStream, status: &str) -> io::Result<()> {
    let response = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    client.write_all(response.as_bytes()).await
}

#[cfg(test)]
#[path = "net_proxy_test.rs"]
mod tests;

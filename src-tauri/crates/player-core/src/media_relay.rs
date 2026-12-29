//! Same-process HTTP bridge between Rust's pooled client and libmpv.
//!
//! The signed provider URL remains in an in-memory map. libmpv receives only a
//! loopback URL containing an unguessable, short-lived token and can use normal
//! HTTP byte ranges for demuxing and seeking.

use reqwest::{header, Client, Url};
use std::{
    collections::HashMap,
    net::SocketAddr,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{watch, Mutex, Semaphore},
    task::{JoinHandle, JoinSet},
};

const TOKEN_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const MAX_SOURCES: usize = 32;
const MAX_ACTIVE_CONNECTIONS: usize = 8;
const HEADER_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_REQUEST_HEADERS: usize = 16 * 1024;
const MAX_RANGE_SPAN: u64 = 32 * 1024 * 1024;

#[derive(Clone)]
struct Source {
    status: std::sync::Arc<std::sync::atomic::AtomicU16>,
    url: Url,
    user_agent: String,
    headers: Vec<String>,
    prefix: Option<Prefix>,
    expires: Instant,
}

const PREFIX_SIZE: usize = 256 * 1024;
#[derive(Clone)]
struct Prefix {
    bytes: std::sync::Arc<[u8]>,
    total: u64,
    mime: String,
}

impl Source {
    fn request(&self, client: &Client, head: bool) -> reqwest::RequestBuilder {
        let mut req = if head {
            client.head(self.url.clone())
        } else {
            client.get(self.url.clone())
        }
        .header(header::USER_AGENT, &self.user_agent);
        for h in &self.headers {
            if let Some((name, value)) = h.split_once(':') {
                req = req.header(name.trim(), value.trim());
            }
        }
        req
    }

    async fn prefix(&self, client: &Client, size: usize) -> Option<Prefix> {
        let mut res = self
            .request(client, false)
            .header(header::RANGE, format!("bytes=0-{}", size - 1))
            .send()
            .await
            .ok()?;
        if !valid_upstream_url(res.url())
            || res.status() != 206
            || res.content_length() != Some(size as u64)
        {
            return None;
        }
        let total = res
            .headers()
            .get(header::CONTENT_RANGE)?
            .to_str()
            .ok()?
            .strip_prefix(&format!("bytes 0-{}/", size - 1))?
            .parse::<u64>()
            .ok()?;
        if total <= size as u64 {
            return None;
        }
        let mime = res
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .filter(|s| s.len() <= 128)
            .unwrap_or("application/octet-stream")
            .to_owned();
        let mut data = Vec::with_capacity(size);
        while let Some(chunk) = res.chunk().await.ok()? {
            if data.len() + chunk.len() > size {
                return None;
            }
            data.extend_from_slice(&chunk);
        }
        (data.len() == size).then(|| Prefix {
            bytes: data.into(),
            total,
            mime,
        })
    }

    // Only the initial full/open-ended read can use the prefix. All seeks
    // retain normal range semantics, even while the initial read is active.
    async fn send_prefixed(
        &self,
        client: &Client,
        socket: &mut TcpStream,
        p: &Prefix,
        partial: bool,
    ) -> Result<(), String> {
        let total = p.total;
        let status = if partial {
            format!(
                "206 Partial Content\r\nContent-Range: bytes 0-{}/{total}",
                total - 1
            )
        } else {
            "200 OK".into()
        };
        let headers=format!("HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {total}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",p.mime);
        socket
            .write_all(headers.as_bytes())
            .await
            .map_err(|_| "local write")?;
        socket
            .write_all(&p.bytes)
            .await
            .map_err(|_| "local write")?;
        let offset = p.bytes.len() as u64;
        let mut response = self
            .request(client, false)
            .header(header::RANGE, format!("bytes={offset}-"))
            .send()
            .await
            .map_err(|_| "upstream unavailable")?;
        let expected = format!("bytes {offset}-{}/{total}", total - 1);
        let mut skip = match response.status().as_u16() {
            206 if response
                .headers()
                .get(header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                == Some(&expected) =>
            {
                0
            }
            200 if response.content_length() == Some(total) => offset as usize,
            _ => return Err("unexpected continuation".into()),
        };
        let mut left = total - offset;
        while left > 0 {
            let Some(chunk) = response.chunk().await.map_err(|_| "audio read")? else {
                break;
            };
            let n = skip.min(chunk.len());
            skip -= n;
            let data = &chunk[n..];
            if data.len() as u64 > left {
                return Err("invalid length".into());
            }
            socket.write_all(data).await.map_err(|_| "local write")?;
            left -= data.len() as u64;
        }
        Ok(())
    }
}

struct RunningServer {
    address: SocketAddr,
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

pub struct MediaRelay {
    client: Client,
    sources: std::sync::Arc<Mutex<HashMap<String, Source>>>,
    server: Mutex<Option<RunningServer>>,
    warm: Mutex<Option<Source>>,
}

#[derive(Debug, PartialEq, Eq)]
struct LocalRequest {
    method: String,
    token: String,
    range: Option<String>,
}

impl MediaRelay {
    pub fn new() -> Result<Self, String> {
        let client = Client::builder()
            .https_only(true)
            .connect_timeout(Duration::from_secs(8))
            .read_timeout(Duration::from_secs(20))
            .pool_idle_timeout(Duration::from_secs(90))
            .referer(false)
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() <= 2 && allowed_redirect(attempt.url()) {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }))
            .build()
            .map_err(|_| "Не удалось подготовить сетевой клиент аудиопотока")?;
        Ok(Self {
            client,
            sources: Default::default(),
            server: Mutex::new(None),
            warm: Default::default(),
        })
    }

    /// Store one checked remote stream and return an opaque local URL for mpv.
    pub async fn register(
        &self,
        url: &str,
        user_agent: &str,
        headers: &[String],
    ) -> Result<String, String> {
        let mut source = Self::checked(url, user_agent, headers)?;
        // Serialize registration and account reset, including the token insert.
        let mut current = self.server.lock().await;
        {
            let mut warm = self.warm.lock().await;
            if warm.as_ref().is_some_and(|w| {
                w.expires > Instant::now()
                    && w.url == source.url
                    && w.headers == source.headers
                    && w.user_agent == source.user_agent
            }) {
                source.prefix = warm.take().and_then(|w| w.prefix);
            }
        }
        let address = self.ensure_server_locked(&mut current).await?;
        let token = random_token()?;
        let mut sources = self.sources.lock().await;
        sources.retain(|_, source| source.expires > Instant::now());
        if sources.len() >= MAX_SOURCES {
            if let Some(oldest) = sources
                .iter()
                .min_by_key(|(_, source)| source.expires)
                .map(|(token, _)| token.clone())
            {
                sources.remove(&oldest);
            }
        }
        for old in sources.values_mut() {
            old.prefix = None;
        }
        sources.insert(token.clone(), source);
        Ok(format!("http://{address}/{token}"))
    }

    pub(crate) async fn failure(&self, local: &str) -> Option<&'static str> {
        let local = Url::parse(local).ok()?;
        if !valid_local_media_url(&local) {
            return None;
        }
        let sources = self.sources.lock().await;
        let status = sources
            .get(&local.path()[1..])?
            .status
            .load(std::sync::atomic::Ordering::Acquire);
        match status {
            1 => Some("media:network"),
            2 => Some("media:timeout"),
            300..=399 => Some("media:redirect"),
            400 => Some("media:400"),
            403 => Some("media:403"),
            429 => Some("native_extractor:rate_limited"),
            500..=599 => Some("media:5xx"),
            _ => None,
        }
    }

    fn checked(url: &str, user_agent: &str, headers: &[String]) -> Result<Source, String> {
        let url = Url::parse(url).map_err(|_| "Некорректный URL аудиопотока")?;
        if !crate::player::valid_media_url(url.as_str()) || url.as_str().len() > 16 * 1024 {
            return Err("Неожиданный источник аудиопотока".into());
        }
        if user_agent.is_empty() || user_agent.len() > 512 || user_agent.contains(['\r', '\n']) {
            return Err("Некорректные заголовки аудиопотока".into());
        }
        header::HeaderValue::from_str(user_agent)
            .map_err(|_| "Некорректные заголовки аудиопотока")?;
        if headers.len() > 16
            || headers
                .iter()
                .map(String::len)
                .fold(0usize, usize::saturating_add)
                > 16 * 1024
        {
            return Err("Слишком много заголовков аудиопотока".into());
        }
        let mut safe_headers = Vec::new();
        for header in headers {
            if header.len() > 4096 || header.contains(['\r', '\n']) {
                return Err("Некорректные заголовки аудиопотока".into());
            }
            let Some((name, value)) = header.split_once(':') else {
                return Err("Некорректные заголовки аудиопотока".into());
            };
            if !matches!(
                name.trim().to_ascii_lowercase().as_str(),
                "accept" | "accept-language" | "origin" | "referer"
            ) {
                return Err("Недопустимый заголовок аудиопотока".into());
            }
            header::HeaderName::from_bytes(name.trim().as_bytes())
                .map_err(|_| "Некорректные заголовки аудиопотока")?;
            header::HeaderValue::from_str(value.trim())
                .map_err(|_| "Некорректные заголовки аудиопотока")?;
            safe_headers.push(header.clone());
        }

        Ok(Source {
            url,
            user_agent: user_agent.into(),
            headers: safe_headers,
            expires: Instant::now() + TOKEN_TTL,
            status: Default::default(),
            prefix: None,
        })
    }

    pub(crate) async fn warm(
        &self,
        url: &str,
        ua: &str,
        headers: &[String],
        current: impl Fn() -> bool,
    ) {
        let Ok(mut source) = Self::checked(url, ua, headers) else {
            return;
        };
        if !current() {
            return;
        }
        let Ok(Some(prefix)) = tokio::time::timeout(
            Duration::from_secs(8),
            source.prefix(&self.client, PREFIX_SIZE),
        )
        .await
        else {
            return;
        };
        let mut slot = self.warm.lock().await;
        if current() {
            source.prefix = Some(prefix);
            source.expires = Instant::now() + Duration::from_secs(1200);
            *slot = Some(source);
        }
    }

    pub async fn clear(&self) {
        let mut current = self.server.lock().await;
        // A connected client owns a clone of its source. Removing the lookup
        // entry alone does not stop that request or release its connection.
        if let Some(mut server) = current.take() {
            let _ = server.stop.send(true);
            if tokio::time::timeout(Duration::from_secs(2), &mut server.task)
                .await
                .is_err()
            {
                server.task.abort();
                let _ = server.task.await;
            }
        }
        *self.warm.lock().await = None;
        self.sources.lock().await.clear();
    }

    pub async fn shutdown(&self) {
        self.clear().await;
    }

    #[cfg(test)]
    async fn ensure_server(&self) -> Result<SocketAddr, String> {
        let mut current = self.server.lock().await;
        self.ensure_server_locked(&mut current).await
    }

    async fn ensure_server_locked(
        &self,
        current: &mut Option<RunningServer>,
    ) -> Result<SocketAddr, String> {
        if let Some(server) = current.as_ref().filter(|server| !server.task.is_finished()) {
            return Ok(server.address);
        }
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|_| "Не удалось открыть локальный аудиопоток")?;
        let address = listener
            .local_addr()
            .map_err(|_| "Не удалось открыть локальный аудиопоток")?;
        let (stop, mut stopped) = watch::channel(false);
        let sources = self.sources.clone();
        let client = self.client.clone();
        let permits = std::sync::Arc::new(Semaphore::new(MAX_ACTIVE_CONNECTIONS));
        let task = tokio::spawn(async move {
            let mut connections = JoinSet::new();
            loop {
                tokio::select! {
                    changed = stopped.changed() => {
                        if changed.is_err() || *stopped.borrow() { break; }
                    }
                    accepted = listener.accept() => {
                        let Ok((socket, _)) = accepted else { continue };
                        let Ok(permit) = permits.clone().try_acquire_owned() else {
                            let mut socket = socket;
                            let _ = write_error(&mut socket, 503).await;
                            continue;
                        };
                        let sources = sources.clone();
                        let client = client.clone();
                        connections.spawn(async move {
                            let _permit = permit;
                            let _ = serve(socket, sources, client).await;
                        });
                    }
                    _ = connections.join_next(), if !connections.is_empty() => {}
                }
            }
            connections.abort_all();
            while connections.join_next().await.is_some() {}
        });
        *current = Some(RunningServer {
            address,
            stop,
            task,
        });
        Ok(address)
    }
}

fn random_token() -> Result<String, String> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|_| "Не удалось подготовить локальный аудиопоток")?;
    let mut token = String::with_capacity(random.len() * 2);
    for byte in random {
        use std::fmt::Write as _;
        let _ = write!(token, "{byte:02x}");
    }
    Ok(token)
}

fn parse_local_request(raw: &[u8]) -> Result<LocalRequest, u16> {
    let text = std::str::from_utf8(raw).map_err(|_| 400u16)?;
    let mut lines = text.split("\r\n");
    let mut first = lines.next().ok_or(400u16)?.split_ascii_whitespace();
    let method = first.next().ok_or(400u16)?;
    let target = first.next().ok_or(400u16)?;
    let version = first.next().ok_or(400u16)?;
    if first.next().is_some() || !matches!(version, "HTTP/1.0" | "HTTP/1.1") {
        return Err(400u16);
    }
    if !matches!(method, "GET" | "HEAD") {
        return Err(405u16);
    }
    let token = target.strip_prefix('/').ok_or(404u16)?;
    if token.len() != 32 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(404u16);
    }
    let mut range = None;
    for line in lines {
        if line.is_empty() {
            break;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(400u16);
        };
        if name.eq_ignore_ascii_case("range") {
            if range.is_some() || !valid_range(value.trim()) {
                return Err(416u16);
            }
            range = Some(value.trim().to_owned());
        }
    }
    Ok(LocalRequest {
        method: method.to_owned(),
        token: token.to_ascii_lowercase(),
        range,
    })
}

fn valid_range(value: &str) -> bool {
    let Some(value) = value.strip_prefix("bytes=") else {
        return false;
    };
    if value.contains(',') {
        return false;
    }
    let Some((start, end)) = value.split_once('-') else {
        return false;
    };
    if start.is_empty() {
        return end
            .parse::<u64>()
            .is_ok_and(|length| length > 0 && length <= MAX_RANGE_SPAN);
    }
    let Ok(start) = start.parse::<u64>() else {
        return false;
    };
    if end.is_empty() {
        return true;
    }
    end.parse::<u64>()
        .is_ok_and(|end| end >= start && end.saturating_sub(start) < MAX_RANGE_SPAN)
}

pub(crate) fn valid_local_media_url(url: &Url) -> bool {
    url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.port().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && url.path().strip_prefix('/').is_some_and(|token| {
            token.len() == 32 && token.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

async fn serve(
    mut socket: TcpStream,
    sources: std::sync::Arc<Mutex<HashMap<String, Source>>>,
    client: Client,
) -> Result<(), String> {
    let mut request = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    // One deadline for the complete header, independent of media playback.
    let deadline = tokio::time::Instant::now() + HEADER_TIMEOUT;
    loop {
        let count = match tokio::time::timeout_at(deadline, socket.read(&mut chunk)).await {
            Ok(result) => result.map_err(|_| "local read")?,
            Err(_) => return write_error(&mut socket, 408).await,
        };
        if count == 0 {
            return Ok(());
        }
        if request.len().saturating_add(count) > MAX_REQUEST_HEADERS {
            return write_error(&mut socket, 431).await;
        }
        request.extend_from_slice(&chunk[..count]);
        if request.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
    }
    let request = match parse_local_request(&request) {
        Ok(request) => request,
        Err(status) => return write_error(&mut socket, status).await,
    };
    let source = {
        let mut sources = sources.lock().await;
        sources.retain(|_, source| source.expires > Instant::now());
        sources.get(&request.token).cloned()
    };
    let Some(source) = source else {
        return write_error(&mut socket, 404).await;
    };

    if request.method == "GET" && matches!(request.range.as_deref(), None | Some("bytes=0-")) {
        if let Some(prefix) = &source.prefix {
            return source
                .send_prefixed(&client, &mut socket, prefix, request.range.is_some())
                .await;
        }
    }
    let mut upstream = source.request(&client, request.method == "HEAD");
    if let Some(range) = request.range.as_deref() {
        upstream = upstream.header(header::RANGE, range);
    }
    let mut response = match tokio::time::timeout(Duration::from_secs(12), upstream.send()).await {
        Ok(Ok(response)) => response,
        failure => {
            let code = match failure {
                Ok(Err(e)) if !e.is_timeout() => 1,
                _ => 2,
            };
            source
                .status
                .store(code, std::sync::atomic::Ordering::Release);
            return write_error(&mut socket, 502).await;
        }
    };
    if !valid_upstream_url(response.url()) {
        return write_error(&mut socket, 502).await;
    }
    let status = response.status();
    source
        .status
        .store(status.as_u16(), std::sync::atomic::Ordering::Release);
    if status.is_redirection() {
        return write_error(&mut socket, 502).await;
    }
    let reason = status.canonical_reason().unwrap_or("Upstream");
    socket
        .write_all(format!("HTTP/1.1 {} {}\r\n", status.as_u16(), reason).as_bytes())
        .await
        .map_err(|_| "local write")?;
    let has_body = status.is_success();
    for name in [
        header::CONTENT_LENGTH,
        header::CONTENT_TYPE,
        header::CONTENT_RANGE,
        header::ACCEPT_RANGES,
        header::ETAG,
        header::LAST_MODIFIED,
        header::CACHE_CONTROL,
    ] {
        if name == header::CONTENT_LENGTH && !has_body {
            continue;
        }
        if let Some(value) = response
            .headers()
            .get(&name)
            .and_then(|value| value.to_str().ok())
        {
            socket
                .write_all(format!("{}: {value}\r\n", name.as_str()).as_bytes())
                .await
                .map_err(|_| "local write")?;
        }
    }
    if !has_body {
        socket
            .write_all(b"Content-Length: 0\r\n")
            .await
            .map_err(|_| "local write")?;
    }
    socket
        .write_all(b"Connection: close\r\n\r\n")
        .await
        .map_err(|_| "local write")?;
    if request.method != "HEAD" && has_body {
        loop {
            let next = tokio::time::timeout(Duration::from_secs(20), response.chunk()).await;
            match next {
                Ok(Ok(Some(bytes))) => {
                    if socket.write_all(&bytes).await.is_err() {
                        break;
                    }
                }
                Ok(Ok(None)) | Ok(Err(_)) | Err(_) => break,
            }
        }
    }
    Ok(())
}

fn allowed_redirect(url: &Url) -> bool {
    url.as_str().len() <= 16384
        && crate::player::valid_media_url(url.as_str())
        && url.path() == "/videoplayback"
}

fn valid_upstream_url(url: &Url) -> bool {
    let secure_provider = url.scheme() == "https"
        && url
            .host_str()
            .is_some_and(|host| host.ends_with(".googlevideo.com"))
        && url.port_or_known_default() == Some(443);
    #[cfg(test)]
    let trusted_loopback_fixture =
        { url.scheme() == "http" && url.host_str() == Some("127.0.0.1") && url.port().is_some() };
    #[cfg(not(test))]
    let trusted_loopback_fixture = false;
    (secure_provider || trusted_loopback_fixture)
        && url.username().is_empty()
        && url.password().is_none()
}

async fn write_error(socket: &mut TcpStream, status: u16) -> Result<(), String> {
    let (reason, body) = match status {
        400 => ("Bad Request", "bad request"),
        404 => ("Not Found", "not found"),
        405 => ("Method Not Allowed", "method not allowed"),
        408 => ("Request Timeout", "request timeout"),
        416 => ("Range Not Satisfiable", "invalid range"),
        431 => ("Request Header Fields Too Large", "headers too large"),
        503 => ("Service Unavailable", "relay busy"),
        _ => ("Bad Gateway", "upstream unavailable"),
    };
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    socket
        .write_all(response.as_bytes())
        .await
        .map_err(|_| "local write".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_follow_media_redirects_to_trusted_https_hosts() {
        for (url, allowed) in [
            ("https://rr1.googlevideo.com/videoplayback?x=1", true),
            ("http://rr1.googlevideo.com/videoplayback", false),
            (
                "https://rr1.googlevideo.com.evil.example/videoplayback",
                false,
            ),
            ("https://rr1.googlevideo.com/other", false),
            ("https://127.0.0.1/videoplayback", false),
        ] {
            assert_eq!(allowed_redirect(&Url::parse(url).unwrap()), allowed);
        }
    }

    #[test]
    fn request_validation_accepts_single_bounded_ranges_and_opaque_tokens() {
        let request = parse_local_request(
            b"GET /0123456789abcdef0123456789abcdef HTTP/1.1\r\nRange: bytes=8-15\r\n\r\n",
        )
        .unwrap();
        assert_eq!(request.range.as_deref(), Some("bytes=8-15"));
        assert!(parse_local_request(
            b"GET /0123456789abcdef0123456789abcdef HTTP/1.1\r\nRange: bytes=0-1,4-5\r\n\r\n"
        )
        .is_err());
        assert!(
            parse_local_request(b"POST /0123456789abcdef0123456789abcdef HTTP/1.1\r\n\r\n")
                .is_err()
        );
        assert!(parse_local_request(b"GET /signed-url HTTP/1.1\r\n\r\n").is_err());
        assert!(!valid_range("bytes=0-999999999"));
    }

    #[tokio::test]
    async fn registration_keeps_signed_urls_private_and_limits_forwarded_headers() {
        let relay = MediaRelay::new().unwrap();
        assert!(relay
            .register("https://attacker.example/audio", "test-agent", &[])
            .await
            .is_err());
        assert!(relay
            .register(
                "https://rr1.googlevideo.com/videoplayback?expire=private-signature",
                "test-agent",
                &["Cookie: private=value".into()],
            )
            .await
            .is_err());
        let local = relay
            .register(
                "https://rr1.googlevideo.com/videoplayback?expire=private-signature",
                "test-agent",
                &["Referer: https://www.youtube.com/".into()],
            )
            .await
            .unwrap();
        let parsed = Url::parse(&local).unwrap();
        assert!(valid_local_media_url(&parsed));
        assert!(!local.contains("googlevideo"));
        assert!(!local.contains("private-signature"));
        relay.shutdown().await;
    }

    #[tokio::test]
    async fn server_rejects_connections_above_its_active_limit() {
        let relay = MediaRelay {
            client: client_for_test(),
            sources: Default::default(),
            server: Mutex::new(None),
            warm: Default::default(),
        };
        let address = relay.ensure_server().await.unwrap();
        let mut sockets = Vec::new();
        for _ in 0..MAX_ACTIVE_CONNECTIONS {
            sockets.push(TcpStream::connect(address).await.unwrap());
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
        let mut overflow = TcpStream::connect(address).await.unwrap();
        let mut response = vec![0u8; 128];
        let count = tokio::time::timeout(Duration::from_secs(1), overflow.read(&mut response))
            .await
            .unwrap()
            .unwrap();
        assert!(String::from_utf8_lossy(&response[..count]).starts_with("HTTP/1.1 503"));
        drop(sockets);
        relay.shutdown().await;
    }

    #[tokio::test]
    async fn incomplete_local_headers_expire_without_holding_a_slot() {
        let relay = MediaRelay::new().unwrap();
        let address = relay.ensure_server().await.unwrap();
        let mut stalled = TcpStream::connect(address).await.unwrap();
        stalled.write_all(b"GET /").await.unwrap();
        let mut reply = Vec::new();
        tokio::time::timeout(Duration::from_secs(4), stalled.read_to_end(&mut reply))
            .await
            .expect("unfinished header retained its slot")
            .unwrap();
        assert!(reply.starts_with(b"HTTP/1.1 408"));
        relay.shutdown().await;
    }

    #[tokio::test]
    async fn clear_interrupts_pending_upstream_and_next_session_can_play() {
        let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}/media", upstream.local_addr().unwrap())).unwrap();
        let relay = MediaRelay {
            client: client_for_test(),
            sources: Default::default(),
            server: Mutex::new(None),
            warm: Default::default(),
        };
        let token = "0123456789abcdef0123456789abcdef";
        for attempt in 0..3 {
            let addr = relay.ensure_server().await.unwrap();
            relay.sources.lock().await.insert(
                token.into(),
                Source {
                    url: url.clone(),
                    user_agent: "test".into(),
                    headers: vec![],
                    status: Default::default(),
                    prefix: None,
                    expires: Instant::now() + Duration::from_secs(30),
                },
            );
            let mut socket = TcpStream::connect(addr).await.unwrap();
            socket
                .write_all(format!("GET /{token} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes())
                .await
                .unwrap();
            let (mut origin, _) = tokio::time::timeout(Duration::from_secs(2), upstream.accept())
                .await
                .unwrap()
                .unwrap();
            let mut buf = [0; 1024];
            assert!(
                tokio::time::timeout(Duration::from_secs(1), origin.read(&mut buf))
                    .await
                    .unwrap()
                    .unwrap()
                    > 0
            );
            if attempt == 0 {
                // Reset the account while the origin has not sent any headers.
                relay.clear().await;
                assert_eq!(
                    tokio::time::timeout(Duration::from_secs(1), socket.read(&mut buf))
                        .await
                        .expect("stale connection remained open")
                        .unwrap(),
                    0
                );
            } else {
                if attempt == 2 {
                    origin
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                        )
                        .await
                        .unwrap();
                }
                drop(origin);
                let mut reply = Vec::new();
                tokio::time::timeout(Duration::from_secs(2), socket.read_to_end(&mut reply))
                    .await
                    .unwrap()
                    .unwrap();
                if attempt == 1 {
                    assert!(reply.starts_with(b"HTTP/1.1 502"));
                } else {
                    assert!(reply.ends_with(b"\r\n\r\nok"));
                }
            }
        }
        relay.shutdown().await;
    }

    #[tokio::test]
    async fn relay_forwards_range_and_streams_synthetic_response() {
        let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_address = upstream.local_addr().unwrap();
        let upstream_task = tokio::spawn(async move {
            let (mut socket, _) = upstream.accept().await.unwrap();
            let mut request = vec![0u8; 4096];
            let count = socket.read(&mut request).await.unwrap();
            let text = String::from_utf8_lossy(&request[..count]);
            assert!(text.to_ascii_lowercase().contains("range: bytes=2-5"));
            socket
                .write_all(
                    b"HTTP/1.1 206 Partial Content\r\nContent-Length: 4\r\nContent-Range: bytes 2-5/8\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\ncdef",
                )
                .await
                .unwrap();
        });
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let relay = MediaRelay {
            client,
            sources: Default::default(),
            server: Mutex::new(None),
            warm: Default::default(),
        };
        let address = relay.ensure_server().await.unwrap();
        let token = "0123456789abcdef0123456789abcdef".to_owned();
        relay.sources.lock().await.insert(
            token.clone(),
            Source {
                url: Url::parse(&format!("http://{upstream_address}/media")).unwrap(),
                user_agent: "synthetic-test".into(),
                headers: Vec::new(),
                status: Default::default(),
                prefix: None,
                expires: Instant::now() + Duration::from_secs(30),
            },
        );
        let mut response = client_for_test()
            .get(format!("http://{address}/{token}"))
            .header(header::RANGE, "bytes=2-5")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes 2-5/8");
        assert_eq!(response.chunk().await.unwrap().unwrap(), "cdef");
        assert!(response.chunk().await.unwrap().is_none());
        upstream_task.await.unwrap();
        relay.shutdown().await;
    }

    #[tokio::test]
    async fn embedded_mpv_opens_and_seeks_a_synthetic_http_audio_stream() {
        use std::f64::consts::TAU;
        let mut wav = Vec::new();
        // More than the combined 16 MiB forward and 8 MiB back buffers.
        let sample_rate = 48_000u32;
        let sample_count = sample_rate * 300;
        let data_length = sample_count * 2;
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_length).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_length.to_le_bytes());
        for index in 0..sample_count {
            let phase = f64::from(index) * 440.0 * TAU / f64::from(sample_rate);
            wav.extend_from_slice(&((phase.sin() * 5000.0) as i16).to_le_bytes());
        }
        let wav = std::sync::Arc::new(wav);

        let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_address = upstream.local_addr().unwrap();
        let (stop, mut stopped) = watch::channel(false);
        let body = wav.clone();
        let upstream_task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    changed = stopped.changed() => {
                        if changed.is_err() || *stopped.borrow() { break; }
                    }
                    accepted = upstream.accept() => {
                        let Ok((mut socket, _)) = accepted else { continue };
                        let body = body.clone();
                        tokio::spawn(async move {
                            let mut request = Vec::new();
                            let mut chunk = [0u8; 1024];
                            loop {
                                let Ok(count) = socket.read(&mut chunk).await else { return };
                                if count == 0 { return; }
                                request.extend_from_slice(&chunk[..count]);
                                if request.windows(4).any(|window| window == b"\r\n\r\n") { break; }
                                if request.len() > MAX_REQUEST_HEADERS { return; }
                            }
                            let request = String::from_utf8_lossy(&request);
                            let range = request.lines().find_map(|line| {
                                let (name, value) = line.split_once(':')?;
                                name.eq_ignore_ascii_case("range").then(|| value.trim().to_owned())
                            });
                            let (status, start, end) = if let Some(range) = range {
                                let Some((start, end)) = range.strip_prefix("bytes=").and_then(|range| range.split_once('-')) else { return };
                                let Ok(start) = start.parse::<usize>() else { return };
                                let end = if end.is_empty() { body.len() - 1 } else {
                                    let Ok(end) = end.parse::<usize>() else { return };
                                    end
                                };
                                if end < start || end >= body.len() { return; }
                                ("206 Partial Content", start, end)
                            } else {
                                ("200 OK", 0, body.len() - 1)
                            };
                            let length = end - start + 1;
                            let headers = if status.starts_with("206") {
                                format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nContent-Range: bytes {start}-{end}/{}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n", body.len())
                            } else {
                                format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n")
                            };
                            if socket.write_all(headers.as_bytes()).await.is_ok() {
                                let _ = socket.write_all(&body[start..=end]).await;
                            }
                        });
                    }
                }
            }
        });

        let relay = MediaRelay {
            client: client_for_test(),
            sources: Default::default(),
            server: Mutex::new(None),
            warm: Default::default(),
        };
        let address = relay.ensure_server().await.unwrap();
        let token = "0123456789abcdef0123456789abcdef".to_owned();
        let mut source = Source {
            url: Url::parse(&format!("http://{upstream_address}/audio.wav")).unwrap(),
            user_agent: "synthetic-test".into(),
            headers: Vec::new(),
            status: Default::default(),
            prefix: None,
            expires: Instant::now() + Duration::from_secs(30),
        };
        source.prefix = Some(
            source
                .prefix(&relay.client, 4096)
                .await
                .expect("warm synthetic audio"),
        );
        relay.sources.lock().await.insert(token.clone(), source);
        let bytes = client_for_test()
            .get(format!("http://{address}/{token}"))
            .header(header::RANGE, "bytes=0-")
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert_eq!(&bytes[..], &wav[..]);
        let relay_url = format!("http://{address}/{token}");
        tokio::task::spawn_blocking(move || {
            let engine = neisora_mpv_engine::Engine::new(&[
                ("ao", "null"), ("vo", "null"), ("cache", "yes"),
                ("demuxer-max-bytes", "16MiB"), ("demuxer-max-back-bytes", "8MiB"),
            ])
                .unwrap();
            engine
                .command(&["loadfile", &relay_url, "replace"])
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut loaded = false;
            let mut seen_events = Vec::new();
            while Instant::now() < deadline {
                let event = engine.wait_event(Duration::from_millis(100));
                if event == neisora_mpv_engine::Event::FileLoaded {
                    loaded = true;
                    break;
                }
                if !matches!(event, neisora_mpv_engine::Event::Other { id: 0, .. }) {
                    seen_events.push(format!("{event:?}"));
                }
            }
            assert!(loaded, "libmpv did not open relayed HTTP audio: {seen_events:?}");
            assert_eq!(engine.get_property("duration"), Ok(neisora_mpv_engine::Value::Double(300.0)));
            // Freeze the clock so a late poll cannot miss the target, and
            // ordinary playback cannot satisfy the assertion without a seek.
            engine.set_property_string("pause", "yes").unwrap();
            assert_eq!(engine.get_property("pause"), Ok(neisora_mpv_engine::Value::Bool(true)));
            for target in [295.0_f64, 1.0] {
                engine
                    .command(&["seek", &target.to_string(), "absolute", "exact"])
                    .unwrap();
                let deadline = Instant::now() + Duration::from_secs(2);
                let mut saw_seek = false;
                let mut position = None;
                while Instant::now() < deadline {
                    saw_seek |= matches!(
                        engine.wait_event(Duration::from_millis(20)),
                        neisora_mpv_engine::Event::Seek
                    );
                    if let Ok(neisora_mpv_engine::Value::Double(value)) = engine.get_property("time-pos") {
                        position = Some(value);
                        if saw_seek && (value - target).abs() <= 0.1 {
                            break;
                        }
                    }
                }
                assert!(saw_seek && position.is_some_and(|v| (v-target).abs() <= 0.1),
                    "exact relay seek to {target} failed: seek event={saw_seek}, time-pos={position:?}");
            }
        })
        .await
        .unwrap();
        let _ = stop.send(true);
        let _ = upstream_task.await;
        relay.shutdown().await;
    }

    #[tokio::test]
    async fn relay_failure_is_scoped_to_the_failed_stream() {
        let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = upstream.local_addr().unwrap();
        let task = tokio::spawn(async move {
            for code in [403, 429] {
                let (mut socket, _) = upstream.accept().await.unwrap();
                let mut buf = [0; 4096];
                assert!(socket.read(&mut buf).await.unwrap() > 0);
                socket.write_all(format!("HTTP/1.1 {code} Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
            }
        });
        let mut relay = MediaRelay::new().unwrap();
        relay.client = client_for_test();
        let address = relay.ensure_server().await.unwrap();
        let mut urls = vec![];
        for code in [403, 429] {
            let token = random_token().unwrap();
            relay.sources.lock().await.insert(
                token.clone(),
                Source {
                    url: Url::parse(&format!("http://{origin}/audio")).unwrap(),
                    user_agent: "test".into(),
                    headers: vec![],
                    prefix: None,
                    status: Default::default(),
                    expires: Instant::now() + Duration::from_secs(30),
                },
            );
            let url = format!("http://{address}/{token}");
            assert_eq!(
                client_for_test().get(&url).send().await.unwrap().status(),
                code
            );
            urls.push(url);
        }
        assert_eq!(relay.failure(&urls[0]).await, Some("media:403"));
        assert_eq!(
            relay.failure(&urls[1]).await,
            Some("native_extractor:rate_limited")
        );
        task.await.unwrap();
        relay.shutdown().await;
    }

    fn client_for_test() -> Client {
        Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap()
    }
}

use super::{ensure_bridge_token, parse_cc_payload, BrowserCcSnapshot, BODY_LIMIT};
use crate::app_launcher::native::{window_exe, window_title};
use serde_json::json;
use std::{
    fs::{self, OpenOptions},
    io::{Read, Seek, Write},
    net::{Ipv4Addr, TcpListener},
    path::Path,
    sync::{Arc, Mutex, Weak},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{BOOL, HWND, LPARAM},
        UI::WindowsAndMessaging::{
            EnumWindows, FindWindowW, GetForegroundWindow, IsIconic, IsWindowVisible,
        },
    },
};
use xz_core::{BrowserCcHistoryLine, RuntimeSnapshot};

#[path = "uia.rs"]
mod uia;

type RuntimeRef = Weak<Mutex<RuntimeSnapshot>>;
type Wake = Arc<dyn Fn() + Send + Sync>;

const POLL: Duration = Duration::from_millis(280);
const EXTENSION_GRACE: Duration = Duration::from_secs(12);
const EXPIRY: Duration = Duration::from_secs(15);
const HEADER_LIMIT: usize = 8192;

fn is_extension_channel(channel: &str) -> bool {
    matches!(channel, "extension" | "extension_timeline")
}

#[derive(Default)]
struct Activity {
    extension: Option<Instant>,
    received: Option<Instant>,
    pending: Option<BrowserCcHistoryLine>,
}

impl Activity {
    fn extension_recent(&self) -> bool {
        self.extension
            .is_some_and(|last| last.elapsed() < EXTENSION_GRACE)
    }
}

struct Feed {
    runtime: RuntimeRef,
    wake: Wake,
    activity: Mutex<Activity>,
}

pub(super) fn start(runtime: RuntimeRef, wake: Wake) {
    let feed = Arc::new(Feed {
        runtime,
        wake,
        activity: Mutex::default(),
    });
    let http = Arc::clone(&feed);
    let _ = thread::Builder::new()
        .name("xz-cc-http".into())
        .spawn(move || run_http(&http));
    let _ = thread::Builder::new()
        .name("xz-cc-uia".into())
        .spawn(move || run_uia(&feed));
}

pub(super) fn token_at(path: &Path) -> std::io::Result<String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.lock()?;
    let mut old = Vec::new();
    (&mut file).take(64).read_to_end(&mut old)?;
    if let Ok(token) = std::str::from_utf8(&old) {
        let token = token.trim();
        if token.len() == 32 && token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Ok(token.into());
        }
    }
    let mut bytes = [0; 16];
    crate::secrets::fill_random(&mut bytes).map_err(std::io::Error::other)?;
    let token: String = bytes
        .into_iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    file.rewind()?;
    file.write_all(token.as_bytes())?;
    file.set_len(token.len() as u64)?;
    file.sync_all()?;
    Ok(token)
}

impl Feed {
    fn publish(&self, caption: Option<BrowserCcSnapshot>) -> bool {
        let Some(runtime) = self.runtime.upgrade() else {
            return false;
        };
        let Ok(mut activity) = self.activity.lock() else {
            return false;
        };
        let Ok(mut state) = runtime.lock() else {
            return false;
        };
        let now = Instant::now();
        let config = &state.config.browser_cc;
        let current = &state.browser_cc;
        let mut next = match caption {
            Some(mut cc) if config.enabled => {
                if is_extension_channel(&cc.channel) {
                    if !cc.active && !is_extension_channel(&current.channel) {
                        return true;
                    }
                    activity.extension = cc.active.then_some(now);
                } else if activity.extension_recent()
                    || (cc.channel == "uia" && !config.enable_uia_fallback)
                    || (cc.channel == "live_captions" && !config.enable_live_captions_fallback)
                {
                    return false;
                }
                if cc.active {
                    activity.received = Some(now);
                }
                if cc.source == current.source {
                    cc.history.clone_from(&current.history);
                    // A short gap between cues must not lose the previous spoken line.
                    if current.active
                        && !current.text.is_empty()
                        && (!cc.active || current.text != cc.text)
                    {
                        activity.pending = Some(BrowserCcHistoryLine {
                            text: current.text.clone(),
                            secondary: current.secondary.clone(),
                            timestamp_ms: current.updated_ms,
                        });
                    }
                    if cc.active && !cc.text.is_empty() {
                        if let Some(line) = activity.pending.take().filter(|line| {
                            line.text != cc.text
                                && cc.history.last().is_none_or(|last| last.text != line.text)
                        }) {
                            cc.history.push(line);
                            cc.history.drain(..cc.history.len().saturating_sub(6));
                        }
                    }
                } else {
                    activity.pending = None;
                    cc.history.clear();
                }
                if !cc.active {
                    cc.text.clear();
                    cc.secondary.clear();
                }
                cc
            }
            Some(_) => return false,
            None => {
                let allowed = match current.channel.as_str() {
                    "uia" => config.enable_uia_fallback,
                    "live_captions" => config.enable_live_captions_fallback,
                    _ => true,
                };
                if config.enabled
                    && allowed
                    && activity
                        .received
                        .is_some_and(|last| last.elapsed() < EXPIRY)
                {
                    return true;
                }
                *activity = Activity::default();
                BrowserCcSnapshot::default()
            }
        };
        if next.active {
            let now_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |elapsed| {
                    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
                });
            // Refresh an unchanged caption's timestamp periodically for shared readers.
            next.updated_ms = state.browser_cc.updated_ms;
            if next == state.browser_cc && now_ms.saturating_sub(next.updated_ms) < 2000 {
                return true;
            }
            next.updated_ms = now_ms;
        } else if next == state.browser_cc {
            return true;
        }
        state.browser_cc = next.clone();
        drop(state);
        drop(activity);
        #[cfg(not(test))]
        let _ = xz_core::save_shared_browser_cc(&next);
        (self.wake)();
        true
    }
}

type VideoWindows = Vec<(HWND, &'static str)>;

fn visible(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() }
}

fn find_visible_video_windows() -> VideoWindows {
    unsafe extern "system" fn visit(hwnd: HWND, context: LPARAM) -> BOOL {
        // EnumWindows only borrows this vector during the synchronous call.
        let windows = unsafe { &mut *(context.0 as *mut VideoWindows) };
        if windows.first().is_none_or(|&(first, _)| first != hwnd) {
            windows.extend(video_window(hwnd));
        }
        BOOL::from(windows.len() < 4)
    }
    let mut windows = VideoWindows::with_capacity(4);
    windows.extend(video_window(unsafe { GetForegroundWindow() }));
    let _ = unsafe { EnumWindows(Some(visit), LPARAM((&raw mut windows) as isize)) };
    windows
}

fn video_window(hwnd: HWND) -> Option<(HWND, &'static str)> {
    if !visible(hwnd) {
        return None;
    }
    let title = window_title(hwnd).to_ascii_lowercase();
    let source = if title.contains("youtube") {
        "YouTube"
    } else if title.contains("哔哩哔哩") || title.contains("bilibili") {
        "Bilibili"
    } else {
        return None;
    };
    let exe = window_exe(hwnd)?.to_ascii_lowercase();
    matches!(
        exe.as_str(),
        "chrome.exe"
            | "msedge.exe"
            | "brave.exe"
            | "arc.exe"
            | "firefox.exe"
            | "vivaldi.exe"
            | "opera.exe"
    )
    .then_some((hwnd, source))
}

fn run_uia(feed: &Feed) {
    let apartment = crate::Apartment::enter().ok();
    let mut automation = None;
    let mut retry_at = Instant::now();
    let mut consecutive_misses: u32 = 0;
    let mut last_fg_sig: (isize, String) = (0, String::new());
    while let Some(runtime) = feed.runtime.upgrade() {
        let Ok(state) = runtime.lock() else { break };
        let config = state.config.browser_cc.clone();
        drop(state);
        drop(runtime);
        let _ = feed.publish(None);
        let mut sleep_for = POLL;
        if config.enabled
            && apartment.is_some()
            && (config.enable_uia_fallback || config.enable_live_captions_fallback)
            && feed
                .activity
                .lock()
                .is_ok_and(|activity| !activity.extension_recent())
        {
            if automation.is_none() && Instant::now() >= retry_at {
                automation = uia::Automation::new();
                retry_at = Instant::now() + Duration::from_secs(5);
            }
            let fg = unsafe { GetForegroundWindow() };
            let fg_sig = (fg.0 as isize, window_title(fg));
            if fg_sig != last_fg_sig {
                last_fg_sig = fg_sig;
                consecutive_misses = 0;
            }
            if let Some(api) = &automation {
                if let Some(cc) = native_caption(
                    api,
                    config.enable_uia_fallback,
                    config.enable_live_captions_fallback,
                ) {
                    consecutive_misses = 0;
                    feed.publish(Some(cc));
                } else {
                    consecutive_misses = consecutive_misses.saturating_add(1);
                    // Back off when no caption is found so full-document UIA fallback never
                    // hammers browser main threads at 3.5Hz while watching uncaptioned pages.
                    sleep_for = if consecutive_misses >= 6 {
                        Duration::from_millis(2000)
                    } else if consecutive_misses >= 3 {
                        Duration::from_millis(1000)
                    } else {
                        POLL
                    };
                }
            }
        } else {
            consecutive_misses = 0;
            sleep_for = Duration::from_millis(500);
        }
        thread::sleep(sleep_for);
    }
}

fn native_caption(api: &uia::Automation, browser: bool, live: bool) -> Option<BrowserCcSnapshot> {
    if browser {
        for (hwnd, source) in find_visible_video_windows() {
            if let Some((text, secondary)) = api.captions(hwnd, source).filter(|_| visible(hwnd)) {
                return Some(BrowserCcSnapshot {
                    active: true,
                    source: source.into(),
                    channel: "uia".into(),
                    text,
                    secondary,
                    ..Default::default()
                });
            }
        }
    }
    if !live {
        return None;
    }
    let hwnd = unsafe { FindWindowW(w!("LiveCaptionsDesktopWindow"), PCWSTR::null()) }.ok()?;
    if !visible(hwnd) {
        return None;
    }
    let (text, secondary) = api.live_captions(hwnd).filter(|_| visible(hwnd))?;
    Some(BrowserCcSnapshot {
        active: true,
        source: "Live Captions".into(),
        channel: "live_captions".into(),
        text,
        secondary,
        ..Default::default()
    })
}

fn run_http(feed: &Feed) {
    let mut listener: Option<TcpListener> = None;
    let mut token = String::new();
    let mut current_port = 0;
    let mut retry_at = Instant::now();
    while let Some(runtime) = feed.runtime.upgrade() {
        let Ok(state) = runtime.lock() else { break };
        let port = state
            .config
            .browser_cc
            .enabled
            .then_some(state.config.browser_cc.bridge_port);
        drop(state);
        drop(runtime);
        let Some(port) = port.filter(|port| *port != 0) else {
            listener = None;
            thread::sleep(POLL);
            continue;
        };
        if port != current_port {
            listener = None;
            current_port = port;
            retry_at = Instant::now();
        }
        if listener.is_none() && Instant::now() >= retry_at {
            if token.is_empty() {
                token = ensure_bridge_token();
            }
            if !token.is_empty() {
                listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
                    .ok()
                    .filter(|server| server.set_nonblocking(true).is_ok());
            }
            retry_at = Instant::now() + Duration::from_secs(if listener.is_some() { 1 } else { 5 });
        }
        if let Some(server) = &listener {
            match server.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
                    // 热感知 token 轮换（仅本地小文件检查），避免重建 token 后必须重启主岛
                    let live_token = ensure_bridge_token();
                    if !live_token.is_empty() && live_token != token {
                        token = live_token;
                    }
                    let (status, body, cors_origin) = handle_request_with_cors(
                        &mut stream,
                        &token,
                        port,
                        feed,
                        xz_core::cc_pair_window_remaining_secs,
                    );
                    let cors_header = match cors_origin {
                        Some(origin) => {
                            format!("Access-Control-Allow-Origin: {origin}\r\nVary: Origin\r\n")
                        }
                        None => String::new(),
                    };
                    let _ = write!(
                        stream,
                        concat!(
                            "HTTP/1.1 {}\r\n{}",
                            "Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n",
                            "Access-Control-Allow-Headers: Content-Type, X-XzIsland-Token\r\n",
                            "Access-Control-Allow-Private-Network: true\r\n",
                            "Cache-Control: no-store\r\nContent-Type: application/json; charset=utf-8\r\n",
                            "Content-Length: {}\r\nConnection: close\r\n\r\n{}"
                        ),
                        status,
                        cors_header,
                        body.len(),
                        body
                    );
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(120));
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::Interrupted
                            | std::io::ErrorKind::ConnectionReset
                            | std::io::ErrorKind::ConnectionAborted
                            | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    // 瞬态连接错误不销毁监听套接字，直接继续下一轮 accept
                    thread::sleep(Duration::from_millis(20));
                }
                Err(_) => listener = None,
            }
        } else {
            thread::sleep(Duration::from_millis(450));
        }
    }
}

fn is_allowed_extension_origin(origin: &str) -> bool {
    let lower = origin.to_ascii_lowercase();
    ["chrome-extension://", "edge-extension://"]
        .iter()
        .any(|prefix| {
            lower.strip_prefix(*prefix).is_some_and(|id| {
                !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        })
}

fn is_allowed_cors_origin(origin: &str) -> bool {
    if is_allowed_extension_origin(origin) {
        return true;
    }
    let lower = origin.to_ascii_lowercase();
    lower == "http://127.0.0.1"
        || lower.starts_with("http://127.0.0.1:")
        || lower == "http://localhost"
        || lower.starts_with("http://localhost:")
}

#[cfg(test)]
fn handle_request(
    input: impl Read,
    token: &str,
    port: u16,
    feed: &Feed,
    remaining: impl FnOnce() -> u64,
) -> (&'static str, String) {
    let (status, body, _) = handle_request_with_cors(input, token, port, feed, remaining);
    (status, body)
}

fn handle_request_with_cors(
    mut input: impl Read,
    token: &str,
    port: u16,
    feed: &Feed,
    remaining: impl FnOnce() -> u64,
) -> (&'static str, String, Option<String>) {
    let start = Instant::now();
    let mut read = |buffer: &mut [u8]| {
        if start.elapsed() >= Duration::from_secs(1) {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        input.read(buffer)
    };
    let mut headers = Vec::new();
    let mut buffer = [0; 1024];
    let header_end = loop {
        match read(&mut buffer) {
            Ok(0) | Err(_) => return ("400 Bad Request", String::new(), None),
            Ok(size) => headers.extend_from_slice(&buffer[..size]),
        }
        if let Some(end) = headers.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
            if end > HEADER_LIMIT {
                return ("431 Request Header Fields Too Large", String::new(), None);
            }
            break end;
        }
        if headers.len() > HEADER_LIMIT {
            return ("431 Request Header Fields Too Large", String::new(), None);
        }
    };
    let Ok(header) = std::str::from_utf8(&headers[..header_end]) else {
        return ("400 Bad Request", String::new(), None);
    };
    let mut lines = header.split("\r\n");
    let mut request = lines.next().unwrap_or_default().split_ascii_whitespace();
    let (Some(method), Some(path), Some("HTTP/1.1" | "HTTP/1.0"), None) = (
        request.next(),
        request.next(),
        request.next(),
        request.next(),
    ) else {
        return ("400 Bad Request", String::new(), None);
    };
    if !matches!(path, "/cc" | "/status" | "/pair") {
        return ("404 Not Found", String::new(), None);
    }
    let mut origin: Option<&str> = None;
    let (mut supplied, mut length) = (None, None);
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return ("400 Bad Request", String::new(), None);
        };
        if name.eq_ignore_ascii_case("X-XzIsland-Token") {
            if supplied.replace(value.trim()).is_some() {
                return ("403 Forbidden", String::new(), None);
            }
        } else if name.eq_ignore_ascii_case("Origin") {
            if origin.replace(value.trim()).is_some() {
                return (
                    "403 Forbidden",
                    json!({"error":"invalid_origin"}).to_string(),
                    None,
                );
            }
        } else if name.eq_ignore_ascii_case("Content-Length") {
            if length.replace(value.trim()).is_some() {
                return ("400 Bad Request", String::new(), None);
            }
        } else if name.eq_ignore_ascii_case("Transfer-Encoding") {
            return ("400 Bad Request", String::new(), None);
        }
    }
    let cors_origin = origin
        .filter(|o| is_allowed_cors_origin(o))
        .map(str::to_owned);
    if method == "OPTIONS" {
        return ("204 No Content", String::new(), cors_origin);
    }
    if !matches!(
        (method, path),
        ("POST", "/cc" | "/pair") | ("GET", "/status")
    ) {
        return ("405 Method Not Allowed", String::new(), cors_origin);
    }
    let paired = !token.is_empty() && supplied == Some(token);
    if path != "/cc" {
        if path == "/pair" {
            let valid = origin.is_some_and(is_allowed_extension_origin);
            if !valid {
                return (
                    "403 Forbidden",
                    json!({"error":"invalid_origin"}).to_string(),
                    cors_origin,
                );
            }
        }
        let secs = remaining();
        if path == "/pair" && secs == 0 {
            return (
                "403 Forbidden",
                json!({"error":"pairing_closed"}).to_string(),
                cors_origin,
            );
        }
        let Some(runtime) = feed.runtime.upgrade() else {
            return ("503 Service Unavailable", String::new(), cors_origin);
        };
        let Ok(state) = runtime.lock() else {
            return ("503 Service Unavailable", String::new(), cors_origin);
        };
        let config = &state.config.browser_cc;
        if !config.enabled || config.bridge_port != port || token.is_empty() {
            return ("503 Service Unavailable", String::new(), cors_origin);
        }
        let cc = &state.browser_cc;
        let body = if path == "/pair" {
            json!({"token": token, "port": port, "hide_page_captions": config.hide_page_captions})
        } else if paired {
            json!({"ok": true, "paired": true, "pairing_open": secs > 0, "pairing_remaining_sec": secs,
                "hide_page_captions": config.hide_page_captions, "active": cc.active,
                "source": cc.source, "channel": cc.channel})
        } else {
            json!({"ok": true, "paired": false, "pairing_open": secs > 0, "pairing_remaining_sec": secs})
        };
        return ("200 OK", body.to_string(), cors_origin);
    }
    if !paired {
        return ("403 Forbidden", String::new(), cors_origin);
    }
    let Some(length) = length.and_then(|value| value.parse::<usize>().ok()) else {
        return ("411 Length Required", String::new(), cors_origin);
    };
    if length > BODY_LIMIT {
        return ("413 Content Too Large", String::new(), cors_origin);
    }
    let mut body = headers.split_off(header_end + 4);
    if body.len() > length {
        return ("400 Bad Request", String::new(), cors_origin);
    }
    while body.len() < length {
        let limit = buffer.len().min(length - body.len());
        match read(&mut buffer[..limit]) {
            Ok(0) | Err(_) => return ("400 Bad Request", String::new(), cors_origin),
            Ok(size) => body.extend_from_slice(&buffer[..size]),
        }
    }
    let Some(cc) = parse_cc_payload(&body) else {
        return ("400 Bad Request", String::new(), cors_origin);
    };
    if feed.publish(Some(cc)) {
        ("204 No Content", String::new(), cors_origin)
    } else {
        ("503 Service Unavailable", String::new(), cors_origin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_token_is_random_hex_and_persists() {
        let mut nonce = [0; 16];
        crate::secrets::fill_random(&mut nonce).unwrap();
        let dir =
            std::env::temp_dir().join(format!("xz-cc-test-{:032x}", u128::from_ne_bytes(nonce)));
        let path = dir.join("cc_bridge_token");
        let token = token_at(&path).unwrap();
        assert_eq!(token.len(), 32);
        assert!(token.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_eq!(token_at(&path).unwrap(), token);
        assert_eq!(fs::read_to_string(&path).unwrap(), token);
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    fn setup() -> (Arc<Mutex<RuntimeSnapshot>>, Feed) {
        let runtime = Arc::new(Mutex::new(RuntimeSnapshot::default()));
        let feed = Feed {
            runtime: Arc::downgrade(&runtime),
            wake: Arc::new(|| {}),
            activity: Mutex::default(),
        };
        (runtime, feed)
    }

    const TOKEN: &str = "private-test-token";

    fn request(feed: &Feed, raw: &str, secs: u64) -> (&'static str, String) {
        handle_request(raw.as_bytes(), TOKEN, 37925, feed, || secs)
    }

    #[test]
    fn loopback_handler_requires_token_for_posts_and_allows_preflight() {
        let (runtime, feed) = setup();
        let body = r#"{"source":"YouTube","text":"Ready","active":true}"#;
        let post = |token: &str| {
            let raw = format!(
                "POST /cc HTTP/1.1\r\nX-XzIsland-Token: {token}\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            request(&feed, &raw, 0).0
        };
        assert_eq!(post("bad"), "403 Forbidden");
        assert!(!runtime.lock().unwrap().browser_cc.active);
        assert_eq!(post(TOKEN), "204 No Content");
        assert_eq!(runtime.lock().unwrap().browser_cc.text, "Ready");
        for path in ["cc", "pair", "status"] {
            assert_eq!(
                request(&feed, &format!("OPTIONS /{path} HTTP/1.1\r\n\r\n"), 0).0,
                "204 No Content"
            );
        }
    }

    #[test]
    fn pairing_requires_extension_and_open_window() {
        let (_runtime, feed) = setup();
        let pair = |origin: &str, secs| {
            request(
                &feed,
                &format!("POST /pair HTTP/1.1\r\n{origin}\r\n\r\n"),
                secs,
            )
        };
        for origin in [
            "",
            "Origin: https://example.org",
            "Origin: null",
            "Origin: chrome-extension://id\r\nOrigin: https://example.org",
        ] {
            assert_eq!(
                pair(origin, 60),
                ("403 Forbidden", r#"{"error":"invalid_origin"}"#.into())
            );
        }
        for origin in [
            "Origin: CHROME-Extension://abc",
            "origin: edge-extension://xyz",
        ] {
            assert_eq!(
                pair(origin, 0),
                ("403 Forbidden", r#"{"error":"pairing_closed"}"#.into())
            );
            let (status, body) = pair(origin, 1);
            assert_eq!(status, "200 OK");
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&body).unwrap(),
                json!({"token":TOKEN,"port":37925,"hide_page_captions":false})
            );
        }
    }

    #[test]
    fn status_never_discloses_token_or_caption_text() {
        let (_runtime, feed) = setup();
        feed.publish(Some(caption("YouTube", "private speech")));

        // 未配对请求绝不泄露当前观看平台/活跃通道，且公网 Origin 不会获得 CORS 放行
        let (status, body, cors) = handle_request_with_cors(
            "GET /status HTTP/1.1\r\nOrigin: https://evil.example\r\nX-XzIsland-Token: wrong\r\n\r\n"
                .as_bytes(),
            TOKEN,
            37925,
            &feed,
            || 0,
        );
        assert_eq!(status, "200 OK");
        assert!(cors.is_none());
        assert!(!body.contains(TOKEN));
        assert!(!body.contains("YouTube"));
        assert!(!body.contains("private speech"));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap(),
            json!({"ok":true,"paired":false,"pairing_open":false,"pairing_remaining_sec":0})
        );

        // 已配对扩展携带有效 token 与扩展 Origin 时返回完整运行态及精确回显 CORS
        let (status, body, cors) = handle_request_with_cors(
            format!("GET /status HTTP/1.1\r\nOrigin: chrome-extension://abc\r\nX-XzIsland-Token: {TOKEN}\r\n\r\n")
                .as_bytes(),
            TOKEN,
            37925,
            &feed,
            || 42,
        );
        assert_eq!(status, "200 OK");
        assert_eq!(cors.as_deref(), Some("chrome-extension://abc"));
        assert!(!body.contains(TOKEN));
        assert!(!body.contains("private speech"));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap(),
            json!({"ok":true,"paired":true,"pairing_open":true,"pairing_remaining_sec":42,
                "hide_page_captions":false,"active":true,"source":"YouTube","channel":"extension"})
        );
    }

    fn caption(source: &str, text: &str) -> BrowserCcSnapshot {
        BrowserCcSnapshot {
            active: !text.is_empty(),
            source: source.into(),
            channel: "extension".into(),
            text: text.into(),
            secondary: format!("translation {text}"),
            ..Default::default()
        }
    }

    #[test]
    fn native_results_respect_config_and_recent_extension() {
        let (runtime, feed) = setup();
        let mut browser = caption("YouTube", "native");
        browser.channel = "uia".into();
        let mut live = caption("Live Captions", "system");
        live.channel = "live_captions".into();
        {
            let mut state = runtime.lock().unwrap();
            state.config.browser_cc.enable_uia_fallback = false;
            state.config.browser_cc.enable_live_captions_fallback = false;
        }
        assert!(!feed.publish(Some(browser)));
        assert!(!feed.publish(Some(live.clone())));
        runtime
            .lock()
            .unwrap()
            .config
            .browser_cc
            .enable_live_captions_fallback = true;
        assert!(feed.publish(Some(live.clone())));
        assert!(feed.publish(Some(caption("YouTube", "extension"))));
        assert!(!feed.publish(Some(live.clone())));
        assert!(feed.publish(Some(caption("YouTube", ""))));
        assert!(feed.publish(Some(live)));
    }

    #[test]
    fn history_survives_gaps_deduplicates_caps_and_resets() {
        let (runtime, feed) = setup();
        let snapshot = || runtime.lock().unwrap().browser_cc.clone();
        let push = |line| assert!(feed.publish(Some(caption("YouTube", line))));
        for line in ["a", "a", "", "b", "b"] {
            push(line);
        }
        let cc = snapshot();
        assert_eq!(cc.history.len(), 1);
        assert_eq!(cc.history[0].secondary, "translation a");
        assert!(cc.history[0].timestamp_ms > 0);
        for line in ["c", "d", "e", "f", "g", "h", "i"] {
            push(line);
        }
        assert_eq!(
            snapshot()
                .history
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>(),
            ["c", "d", "e", "f", "g", "h"]
        );
        feed.publish(Some(caption("Bilibili", "new")));
        assert!(snapshot().history.is_empty());
        feed.publish(Some(caption("Bilibili", "next")));
        feed.publish(Some(caption("Bilibili", "")));
        assert_eq!(snapshot().history.len(), 1);
        feed.activity.lock().unwrap().received = Some(Instant::now() - EXPIRY);
        feed.publish(None);
        assert_eq!(snapshot(), BrowserCcSnapshot::default());
    }
}

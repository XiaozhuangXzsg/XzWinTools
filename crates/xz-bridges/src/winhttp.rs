use std::{
    ffi::c_void,
    net::ToSocketAddrs,
    ptr,
    time::{Duration, Instant},
};
use windows::{
    core::{s, w, PCSTR, PCWSTR},
    Win32::Foundation::{FreeLibrary, BOOL, FARPROC, HMODULE},
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemDirectoryW(buffer: *mut u16, length: u32) -> u32;
    fn LoadLibraryW(path: PCWSTR) -> HMODULE;
    fn GetProcAddress(module: HMODULE, name: PCSTR) -> FARPROC;
}

type Raw = *mut c_void;
type Close = unsafe extern "system" fn(Raw) -> BOOL;
const ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
const FLAG_SECURE: u32 = 0x0080_0000;
const QUERY_STATUS_CODE_NUMBER: u32 = 19 | 0x2000_0000;
const OPTION_DISABLE_FEATURE: u32 = 63;
const DISABLE_REDIRECTS: u32 = 2;

struct Target<'a> {
    host: PCWSTR,
    port: u16,
    path: &'a str,
    follow_redirects: bool,
}

struct Library(HMODULE);

impl Drop for Library {
    fn drop(&mut self) {
        let _ = unsafe { FreeLibrary(self.0) };
    }
}

struct Handle(Raw, Close);

impl Handle {
    fn new(raw: Raw, close: Close) -> Option<Self> {
        (!raw.is_null()).then(|| Self(raw, close))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { (self.1)(self.0) };
    }
}

pub(crate) fn get(
    host: PCWSTR,
    path: &str,
    user_agent: PCWSTR,
    accept_header: &str,
    timeout_ms: i32,
    deadline: Duration,
    body_limit: usize,
) -> Option<(u32, Vec<u8>)> {
    get_target(
        Target {
            host,
            port: 443,
            path,
            follow_redirects: true,
        },
        user_agent,
        accept_header,
        timeout_ms,
        deadline,
        body_limit,
    )
}

fn is_trusted_marketplace_host(host: &str) -> bool {
    matches!(
        host.trim_end_matches('.').to_ascii_lowercase().as_str(),
        "raw.githubusercontent.com"
            | "cdn.jsdelivr.net"
            | "fastly.jsdelivr.net"
            | "gcore.jsdelivr.net"
    )
}

fn is_tun_fake_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        // Clash / Mihomo / Sing-box TUN Fake-IP pools commonly use 198.18.0.0/15.
        std::net::IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            a == 198 && matches!(b, 18 | 19)
        }
        std::net::IpAddr::V6(_) => false,
    }
}

pub(crate) fn is_allowed_resolved_ip(ip: std::net::IpAddr) -> bool {
    xz_core::is_public_ip_address(ip) || is_tun_fake_ip(ip)
}

/// Bounded HTTPS download for marketplace and public web APIs. Redirects cannot bypass URL validation.
pub fn get_public_https(url: &str, body_limit: usize) -> Result<Vec<u8>, String> {
    get_public_https_with_headers(url, "XzIsland-Marketplace", "", body_limit)
}

/// Bounded HTTPS download with custom `User-Agent` and additional HTTP headers (e.g. `Accept: application/json`),
/// preserving the exact public-IP SSRF guard and redirect checks.
pub fn get_public_https_with_headers(
    url: &str,
    user_agent: &str,
    headers: &str,
    body_limit: usize,
) -> Result<Vec<u8>, String> {
    get_public_https_with_headers_and_timeout(
        url,
        user_agent,
        headers,
        body_limit,
        5000,
        Duration::from_secs(12),
    )
}

/// Bounded HTTPS download with custom headers and explicit per-step timeout & overall deadline.
/// Used by interactive search flows (e.g. weather city geocoding) to prevent multi-second UI stalls.
pub fn get_public_https_with_headers_and_timeout(
    url: &str,
    user_agent: &str,
    headers: &str,
    body_limit: usize,
    timeout_ms: i32,
    deadline: Duration,
) -> Result<Vec<u8>, String> {
    let validated = xz_core::validate_public_https_url(url)?;
    let url = &validated["https://".len()..];
    let split = url.find(['/', '?', '#']).unwrap_or(url.len());
    let (authority, path) = url.split_at(split);
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, port.parse().map_err(|_| "HTTPS 端口无效")?),
        None => (authority, 443),
    };
    let host_lower = host.trim_end_matches('.').to_ascii_lowercase();
    if !is_trusted_marketplace_host(&host_lower) {
        let mut addresses = (host, port)
            .to_socket_addrs()
            .map_err(|err| format!("无法解析市场主机 {host}：{err}"))?
            .peekable();
        if addresses.peek().is_none() || !addresses.all(|addr| is_allowed_resolved_ip(addr.ip())) {
            return Err(format!("市场主机 {host} 未解析为公网地址"));
        }
    }
    let path = path.split('#').next().unwrap_or_default();
    let path = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("/{path}")
    };
    let host_wide: Vec<_> = host.encode_utf16().chain([0]).collect();
    let ua_wide: Vec<_> = user_agent.encode_utf16().chain([0]).collect();
    let (status, body) = get_target(
        Target {
            host: PCWSTR(host_wide.as_ptr()),
            port,
            path: &path,
            follow_redirects: false,
        },
        PCWSTR(ua_wide.as_ptr()),
        headers,
        timeout_ms.clamp(500, 15_000),
        deadline.clamp(Duration::from_millis(800), Duration::from_secs(30)),
        body_limit,
    )
    .ok_or_else(|| format!("无法从 {host} 下载内容"))?;
    if status == 200 {
        Ok(body)
    } else {
        Err(format!("{host} 返回 HTTP {status}"))
    }
}

fn get_target(
    target: Target<'_>,
    user_agent: PCWSTR,
    accept_header: &str,
    timeout_ms: i32,
    deadline: Duration,
    body_limit: usize,
) -> Option<(u32, Vec<u8>)> {
    let mut body = Vec::new();
    let status = request_stream(
        target,
        user_agent,
        Request {
            verb: w!("GET"),
            headers: accept_header,
            body: &[],
            timeout_ms,
            deadline,
            cancel: None,
        },
        |chunk| {
            if body.len() + chunk.len() > body_limit {
                return Err("HTTP response exceeds the size limit".into());
            }
            body.extend_from_slice(chunk);
            Ok(())
        },
    )
    .ok()?;
    Some((status, body))
}

struct Request<'a> {
    verb: PCWSTR,
    headers: &'a str,
    body: &'a [u8],
    timeout_ms: i32,
    deadline: Duration,
    cancel: Option<&'a std::sync::atomic::AtomicBool>,
}

fn request_stream(
    target: Target<'_>,
    user_agent: PCWSTR,
    options: Request<'_>,
    mut on_chunk: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<u32, String> {
    let error = || format!("WinHTTP 请求失败：{}", std::io::Error::last_os_error());
    let check_cancel = || {
        if options
            .cancel
            .is_some_and(|cancel| cancel.load(std::sync::atomic::Ordering::Relaxed))
        {
            Err("请求已取消".to_string())
        } else {
            Ok(())
        }
    };
    check_cancel()?;
    let mut dll_path = [0_u16; 260];
    let len = unsafe { GetSystemDirectoryW(dll_path.as_mut_ptr(), dll_path.len() as u32) } as usize;
    if len == 0 || len >= dll_path.len() {
        return Err(error());
    }
    let mut dll_path = dll_path[..len].to_vec();
    dll_path.extend("\\winhttp.dll".encode_utf16().chain([0]));
    let module = unsafe { LoadLibraryW(PCWSTR(dll_path.as_ptr())) };
    if module.is_invalid() {
        return Err(error());
    }
    let library = Library(module);
    let null_wide = PCWSTR::null();
    let object: Vec<u16> = target.path.encode_utf16().chain([0]).collect();
    let request_headers: Vec<u16> = options.headers.encode_utf16().chain([0]).collect();
    let body_len = u32::try_from(options.body.len()).map_err(|_| "HTTP 请求体过大")?;
    // The exports use WinHTTP's system ABI and the handles drop before the DLL.
    unsafe {
        macro_rules! symbol {
            ($name:literal, $sig:ty) => {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, $sig>(
                    GetProcAddress(library.0, s!($name)).ok_or_else(error)?,
                )
            };
        }
        let open = symbol!(
            "WinHttpOpen",
            unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, u32) -> Raw
        );
        let timeouts = symbol!(
            "WinHttpSetTimeouts",
            unsafe extern "system" fn(Raw, i32, i32, i32, i32) -> BOOL
        );
        let connect = symbol!(
            "WinHttpConnect",
            unsafe extern "system" fn(Raw, PCWSTR, u16, u32) -> Raw
        );
        let request = symbol!(
            "WinHttpOpenRequest",
            unsafe extern "system" fn(
                Raw,
                PCWSTR,
                PCWSTR,
                PCWSTR,
                PCWSTR,
                *const PCWSTR,
                u32,
            ) -> Raw
        );
        let send = symbol!(
            "WinHttpSendRequest",
            unsafe extern "system" fn(Raw, PCWSTR, u32, Raw, u32, u32, usize) -> BOOL
        );
        let add_headers = symbol!(
            "WinHttpAddRequestHeaders",
            unsafe extern "system" fn(Raw, PCWSTR, u32, u32) -> BOOL
        );
        let receive = symbol!(
            "WinHttpReceiveResponse",
            unsafe extern "system" fn(Raw, Raw) -> BOOL
        );
        let headers = symbol!(
            "WinHttpQueryHeaders",
            unsafe extern "system" fn(Raw, u32, PCWSTR, Raw, *mut u32, *mut u32) -> BOOL
        );
        let available = symbol!(
            "WinHttpQueryDataAvailable",
            unsafe extern "system" fn(Raw, *mut u32) -> BOOL
        );
        let read = symbol!(
            "WinHttpReadData",
            unsafe extern "system" fn(Raw, Raw, u32, *mut u32) -> BOOL
        );
        let close = symbol!("WinHttpCloseHandle", Close);
        let session = Handle::new(
            open(
                user_agent,
                ACCESS_TYPE_AUTOMATIC_PROXY,
                null_wide,
                null_wide,
                0,
            ),
            close,
        )
        .ok_or_else(error)?;
        let timeout_ms = options.timeout_ms;
        if !timeouts(session.0, timeout_ms, timeout_ms, timeout_ms, timeout_ms).as_bool() {
            return Err(error());
        }
        let connection = Handle::new(connect(session.0, target.host, target.port, 0), close)
            .ok_or_else(error)?;
        let request = Handle::new(
            request(
                connection.0,
                options.verb,
                PCWSTR(object.as_ptr()),
                null_wide,
                null_wide,
                ptr::null(),
                FLAG_SECURE,
            ),
            close,
        )
        .ok_or_else(error)?;
        if !target.follow_redirects {
            let set_option = symbol!(
                "WinHttpSetOption",
                unsafe extern "system" fn(Raw, u32, Raw, u32) -> BOOL
            );
            let mut disabled = DISABLE_REDIRECTS;
            if !set_option(
                request.0,
                OPTION_DISABLE_FEATURE,
                (&mut disabled as *mut u32).cast(),
                std::mem::size_of_val(&disabled) as u32,
            )
            .as_bool()
            {
                return Err(error());
            }
        }
        const ADD_IF_NEW: u32 = 0x1000_0000;
        if request_headers.len() > 1
            && !add_headers(
                request.0,
                PCWSTR(request_headers.as_ptr()),
                u32::MAX,
                ADD_IF_NEW,
            )
            .as_bool()
        {
            return Err(error());
        }
        let start = Instant::now();
        if !send(
            request.0,
            null_wide,
            0,
            if body_len == 0 {
                ptr::null_mut()
            } else {
                options.body.as_ptr().cast_mut().cast()
            },
            body_len,
            body_len,
            0,
        )
        .as_bool()
            || !receive(request.0, ptr::null_mut()).as_bool()
        {
            check_cancel()?;
            return Err(error());
        }
        let mut status = 0_u32;
        let mut size = std::mem::size_of_val(&status) as u32;
        if !headers(
            request.0,
            QUERY_STATUS_CODE_NUMBER,
            null_wide,
            (&mut status as *mut u32).cast(),
            &mut size,
            ptr::null_mut(),
        )
        .as_bool()
        {
            return Err(error());
        }
        check_cancel()?;
        if !(200..300).contains(&status) || (options.cancel.is_none() && status != 200) {
            return Ok(status);
        }
        let mut buffer = [0_u8; 8192];
        loop {
            check_cancel()?;
            let mut count = 0;
            if start.elapsed() >= options.deadline {
                return Err("HTTP 请求超时".into());
            }
            if !available(request.0, &mut count).as_bool() {
                check_cancel()?;
                return Err(error());
            }
            check_cancel()?;
            if count == 0 {
                return Ok(status);
            }
            let mut received = 0;
            if !read(
                request.0,
                buffer.as_mut_ptr().cast(),
                count.min(buffer.len() as u32),
                &mut received,
            )
            .as_bool()
            {
                check_cancel()?;
                return Err(error());
            }
            check_cancel()?;
            if received == 0 {
                return Ok(status);
            }
            on_chunk(&buffer[..received as usize])?;
        }
    }
}

fn post_target(url: &str) -> Result<(&str, u16, String), String> {
    let invalid = || "需要有效的公网 HTTPS 地址".to_string();
    if url
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control() || matches!(ch, '\\' | '#'))
    {
        return Err(invalid());
    }
    let protocol = url
        .get(..8)
        .filter(|prefix| prefix.eq_ignore_ascii_case("https://"));
    let rest = &url[protocol.ok_or_else(invalid)?.len()..];
    let split = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(split);
    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, suffix) = bracketed.split_once(']').ok_or_else(invalid)?;
        let ip = host.parse::<std::net::Ipv6Addr>().map_err(|_| invalid())?;
        if !is_allowed_resolved_ip(ip.into()) {
            return Err(invalid());
        }
        (
            host,
            if suffix.is_empty() {
                None
            } else {
                Some(suffix.strip_prefix(':').ok_or_else(invalid)?)
            },
        )
    } else {
        let (host, port) = authority
            .split_once(':')
            .map_or((authority, None), |(host, port)| (host, Some(port)));
        if !host.parse().is_ok_and(is_tun_fake_ip) {
            if url.starts_with("https://") {
                xz_core::validate_public_https_url(url)?;
            } else {
                xz_core::validate_public_https_url(&format!("https://{rest}"))?;
            }
        }
        (host, port)
    };
    let port = match port {
        Some(port) if port.bytes().all(|byte| byte.is_ascii_digit()) => port
            .parse::<u16>()
            .ok()
            .filter(|port| *port != 0)
            .ok_or_else(invalid)?,
        Some(_) => return Err(invalid()),
        None => 443,
    };
    let path = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("/{path}")
    };
    Ok((host, port, path))
}

/// Streams a successful HTTPS response without following redirects that could forward credentials.
pub fn post_https_stream(
    url: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    cancel: &std::sync::atomic::AtomicBool,
    on_chunk: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<u32, String> {
    use std::{fmt::Write, sync::atomic::Ordering};

    if cancel.load(Ordering::Relaxed) {
        return Err("请求已取消".into());
    }
    let (host, port, path) = post_target(url)?;
    let mut addresses = (host, port)
        .to_socket_addrs()
        .map_err(|_| "无法解析 HTTPS 主机")?
        .peekable();
    if addresses.peek().is_none() || !addresses.all(|addr| is_allowed_resolved_ip(addr.ip())) {
        return Err("HTTPS 主机解析到了非公网地址".into());
    }
    let mut fields = String::new();
    for &(name, value) in headers {
        if name.is_empty()
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c))
            || value.chars().any(char::is_control)
        {
            return Err("HTTP 请求头无效".into());
        }
        let _ = write!(fields, "{name}: {value}\r\n");
    }
    let host: Vec<_> = host.encode_utf16().chain([0]).collect();
    request_stream(
        Target {
            host: PCWSTR(host.as_ptr()),
            port,
            path: &path,
            follow_redirects: false,
        },
        w!("XzIsland-Gemini"),
        Request {
            verb: w!("POST"),
            headers: &fields,
            body,
            timeout_ms: 45_000,
            deadline: Duration::from_secs(180),
            cancel: Some(cancel),
        },
        on_chunk,
    )
}

#[cfg(test)]
mod tests {
    use super::{get_public_https, is_allowed_resolved_ip, is_trusted_marketplace_host};

    #[test]
    fn recognizes_official_marketplace_hosts_case_insensitively() {
        assert!(is_trusted_marketplace_host("raw.githubusercontent.com"));
        assert!(is_trusted_marketplace_host("CDN.JSDELIVR.NET."));
        assert!(!is_trusted_marketplace_host("github.com"));
        assert!(!is_trusted_marketplace_host("127.0.0.1"));
    }

    #[test]
    fn allows_tun_fake_ip_while_blocking_local_and_lan_addresses() {
        for addr in ["198.18.0.139", "198.19.255.1", "140.82.114.4", "1.1.1.1"] {
            assert!(
                is_allowed_resolved_ip(addr.parse().unwrap()),
                "expected {addr} to be allowed"
            );
        }
        for blocked in [
            "127.0.0.1",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "::1",
            "fc00::1",
            "fe80::1",
        ] {
            assert!(
                !is_allowed_resolved_ip(blocked.parse().unwrap()),
                "expected {blocked} to be blocked"
            );
        }
    }

    #[test]
    fn streaming_target_accepts_proxy_paths_and_rejects_insecure_authorities() {
        use super::post_target;
        assert_eq!(
            post_target("https://proxy.example:8443/api?alt=sse").unwrap(),
            ("proxy.example", 8443, "/api?alt=sse".into())
        );
        assert!(post_target("https://198.18.0.4/path").is_ok());
        assert!(post_target("HTTPS://proxy.example/path").is_ok());
        assert!(post_target("https://198.18.0.4:0/path").is_err());
        for url in [
            "http://proxy.example",
            "https://user@proxy.example",
            "https://127.0.0.1",
            "https://[::1]",
        ] {
            assert!(post_target(url).is_err());
        }
    }

    #[test]
    #[ignore = "hits live GitHub Raw and jsDelivr CDN over system network/proxy"]
    fn live_downloads_official_marketplace_sources() {
        for url in [
            xz_core::GITHUB_MARKETPLACE_RAW_URL,
            xz_core::GITHUB_MARKETPLACE_CDN_URL,
        ] {
            let bytes =
                get_public_https(url, 256 * 1024).unwrap_or_else(|err| panic!("{url}: {err}"));
            let text = std::str::from_utf8(&bytes).expect("marketplace registry must be utf-8");
            assert!(
                text.contains("com.xzisland.temp_dns_cleaner"),
                "unexpected body from {url}"
            );
        }
        let manifest_url = format!(
            "{}plugins/temp-dns-cleaner/manifest.toml",
            xz_core::GITHUB_MARKETPLACE_RAW_BASE
        );
        let manifest_bytes = get_public_https(&manifest_url, 256 * 1024)
            .unwrap_or_else(|err| panic!("{manifest_url}: {err}"));
        let manifest_text = std::str::from_utf8(&manifest_bytes).expect("manifest must be utf-8");
        assert!(manifest_text.contains("com.xzisland.temp_dns_cleaner"));
    }
}

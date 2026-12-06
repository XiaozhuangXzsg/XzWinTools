use std::{
    io::{self, Read, Write},
    net::{IpAddr, SocketAddr, TcpListener, TcpStream},
    sync::{Arc, Weak},
    thread,
    time::{Duration, Instant},
};

use xz_core::otp_filter::{extract_sms_otp, ExtractedNotice};

use crate::{notifications, secrets, SharedRuntime};

const MAX_HEADER: usize = 8 * 1024;
const MAX_BODY: usize = 16 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);

/// The phone client reads the token from the fragment and sends it in a header.
pub fn build_lan_sms_pairing_payload(ip: &str, port: u16, token: &str) -> String {
    format!("http://{ip}:{port}/v1/sms#token={token}")
}

pub fn send_local_test_sms(port: u16, token: &str) -> Result<String, String> {
    if !valid_token(token) {
        return Err("Invalid LAN SMS token".into());
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut socket =
        TcpStream::connect_timeout(&addr, REQUEST_TIMEOUT).map_err(|e| e.to_string())?;
    socket
        .set_read_timeout(Some(REQUEST_TIMEOUT))
        .map_err(|e| e.to_string())?;
    socket
        .set_write_timeout(Some(REQUEST_TIMEOUT))
        .map_err(|e| e.to_string())?;
    let body = r#"{"sender":"XzIsland test","body":"Your verification code is 426815."}"#;
    write!(
        socket,
        "POST /v1/sms HTTP/1.1\r\nHost: localhost\r\nX-XzIsland-Token: {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len(),
    ).map_err(|e| e.to_string())?;
    let mut response = String::new();
    socket
        .take(4096)
        .read_to_string(&mut response)
        .map_err(|e| e.to_string())?;
    let (header, body) = response
        .split_once("\r\n\r\n")
        .ok_or("Invalid LAN SMS response")?;
    if !header.starts_with("HTTP/1.1 200 ") {
        return Err(header
            .lines()
            .next()
            .unwrap_or("LAN SMS request failed")
            .to_owned());
    }
    Ok(body.to_owned())
}

fn allowed_peer(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip == std::net::Ipv4Addr::LOCALHOST,
        IpAddr::V6(ip) => ip.is_loopback(),
    }
}

fn valid_token(token: &str) -> bool {
    token.len() == 32
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn token_matches(expected: &str, actual: &str) -> bool {
    if !valid_token(expected) || expected.len() != actual.len() {
        return false;
    }
    let different = expected
        .bytes()
        .zip(actual.bytes())
        .fold(0, |acc, (a, b)| acc | (a ^ b));
    std::hint::black_box(different) == 0
}

fn reply(stream: &mut TcpStream, status: &str, body: serde_json::Value) -> io::Result<()> {
    let body = body.to_string();
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len(),
    )
}

fn step_read(stream: &mut TcpStream, bytes: &mut [u8], deadline: Instant) -> io::Result<usize> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    stream.set_read_timeout(Some(remaining))?;
    let n = stream.read(bytes)?;
    if n == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(n)
}

#[derive(Default)]
struct Headers {
    token: Option<String>,
    length: usize,
    content_type: String,
}

fn parse_headers(lines: impl Iterator<Item = String>) -> Option<Headers> {
    let mut result = Headers::default();
    let mut length = None;
    for line in lines {
        let (name, value) = line.split_once(':')?;
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            if length.replace(value.parse().ok()?).is_some() {
                return None;
            }
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            return None;
        } else if name.eq_ignore_ascii_case("content-type") {
            result.content_type = value.to_ascii_lowercase();
        } else if name.eq_ignore_ascii_case("x-xzisland-token")
            || name.eq_ignore_ascii_case("authorization")
        {
            let token = if name.eq_ignore_ascii_case("authorization") {
                value
                    .split_once(' ')
                    .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
                    .map_or("", |(_, token)| token)
            } else {
                value
            };
            if result.token.replace(token.to_owned()).is_some() {
                return None;
            }
        }
    }
    result.length = length.unwrap_or_default();
    Some(result)
}

fn decode_form(text: &str) -> Option<String> {
    let mut bytes = text.bytes();
    let mut decoded = Vec::with_capacity(text.len());
    while let Some(b) = bytes.next() {
        decoded.push(match b {
            b'+' => b' ',
            b'%' => {
                let hi = char::from(bytes.next()?).to_digit(16)?;
                let lo = char::from(bytes.next()?).to_digit(16)?;
                ((hi << 4) | lo) as u8
            }
            b => b,
        });
    }
    String::from_utf8(decoded).ok()
}

fn parse_sms(content_type: &str, text: &str) -> Option<(String, String)> {
    const SENDER: [&str; 2] = ["sender", "from"];
    const BODY: [&str; 4] = ["body", "text", "message", "content"];
    if content_type.starts_with("application/json") || text.trim_start().starts_with('{') {
        let json: serde_json::Value = serde_json::from_str(text).ok()?;
        let get = |fields: &[&str]| fields.iter().find_map(|field| json.get(*field)?.as_str());
        return Some((get(&SENDER).unwrap_or_default().into(), get(&BODY)?.into()));
    }
    if content_type.starts_with("application/x-www-form-urlencoded") {
        let mut sender = String::new();
        let mut message = None;
        for (key, value) in text.split('&').filter_map(|field| field.split_once('=')) {
            let key = decode_form(key)?;
            if SENDER.contains(&key.as_str()) {
                sender = decode_form(value)?;
            } else if BODY.contains(&key.as_str()) && message.is_none() {
                message = Some(decode_form(value)?);
            }
        }
        return Some((sender, message?));
    }
    Some((String::new(), text.to_owned()))
}

fn serve(
    mut stream: TcpStream,
    peer: IpAddr,
    token: impl FnOnce() -> String,
    ingest: impl FnOnce(ExtractedNotice),
) -> io::Result<()> {
    use serde_json::json;

    stream.set_write_timeout(Some(REQUEST_TIMEOUT))?;
    if !allowed_peer(peer) {
        return reply(
            &mut stream,
            "403 Forbidden",
            json!({"error":"peer_not_allowed"}),
        );
    }
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    let mut request = Vec::new();
    let mut buffer = [0; 2048];
    let header_end = loop {
        if let Some(end) = request.windows(4).position(|b| b == b"\r\n\r\n") {
            if end <= MAX_HEADER {
                break end;
            }
        }
        if request.len() >= MAX_HEADER {
            return reply(
                &mut stream,
                "431 Request Header Fields Too Large",
                json!({"error":"header_too_large"}),
            );
        }
        let count = step_read(&mut stream, &mut buffer, deadline)?;
        request.extend_from_slice(&buffer[..count]);
    };
    let Some((method, path, version, headers)) = std::str::from_utf8(&request[..header_end])
        .ok()
        .and_then(|header| {
            let mut lines = header.split("\r\n");
            let mut request_line = lines.next()?.split_ascii_whitespace();
            let method = request_line.next()?.to_owned();
            let path = request_line.next()?.to_owned();
            let version = request_line.next()?.to_owned();
            if request_line.next().is_some() {
                return None;
            }
            Some((
                method,
                path,
                version,
                parse_headers(lines.map(str::to_owned))?,
            ))
        })
    else {
        return reply(
            &mut stream,
            "400 Bad Request",
            json!({"error":"invalid_request"}),
        );
    };
    if !matches!(version.as_str(), "HTTP/1.0" | "HTTP/1.1") {
        return reply(
            &mut stream,
            "400 Bad Request",
            json!({"error":"invalid_http_version"}),
        );
    }
    let Some(provided) = headers.token else {
        return reply(
            &mut stream,
            "401 Unauthorized",
            json!({"error":"token_required"}),
        );
    };
    if !token_matches(&token(), &provided) {
        return reply(
            &mut stream,
            "403 Forbidden",
            json!({"error":"invalid_token"}),
        );
    }
    match (method.as_str(), path.as_str()) {
        ("GET", "/v1/health") => return reply(&mut stream, "200 OK", json!({"ok":true})),
        ("POST", "/v1/sms") => {}
        _ => return reply(&mut stream, "404 Not Found", json!({"error":"not_found"})),
    }
    if headers.length > MAX_BODY {
        return reply(
            &mut stream,
            "413 Content Too Large",
            json!({"error":"body_too_large"}),
        );
    }
    let body_start = header_end + 4;
    let body_end = body_start + headers.length;
    while request.len() < body_end {
        let count = step_read(&mut stream, &mut buffer, deadline)?;
        request.extend_from_slice(&buffer[..count]);
    }
    let Some((sender, body)) = std::str::from_utf8(&request[body_start..body_end])
        .ok()
        .and_then(|text| parse_sms(&headers.content_type, text))
    else {
        return reply(
            &mut stream,
            "400 Bad Request",
            json!({"error":"invalid_sms"}),
        );
    };
    let Some(notice) = extract_sms_otp(&sender, &body) else {
        return reply(
            &mut stream,
            "200 OK",
            json!({"accepted":false,"reason":"filtered_non_otp"}),
        );
    };
    let response = json!({"accepted":true,"otp":notice.otp_code});
    ingest(notice);
    reply(&mut stream, "200 OK", response)
}

fn bind(port: u16) -> Result<TcpListener, String> {
    secrets::try_load_or_create_lan_sms_token()?;
    let listener = TcpListener::bind(("0.0.0.0", port)).map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    Ok(listener)
}

pub(crate) fn start(
    runtime: Weak<std::sync::Mutex<xz_core::RuntimeSnapshot>>,
    wake: Arc<dyn Fn() + Send + Sync>,
) {
    thread::spawn(move || {
        let mut active_port = None;
        let mut listener = None;
        let mut retry_at = Instant::now();
        while let Some(runtime) = runtime.upgrade() {
            let desired = runtime.lock().ok().and_then(|s| {
                let cfg = &s.config.notifications;
                cfg.lan_sms_enabled.then_some(cfg.lan_sms_port.max(1024))
            });
            if active_port != desired {
                active_port = desired;
                listener = None;
                retry_at = Instant::now();
                if let Ok(mut s) = runtime.lock() {
                    let status = &mut s.system.lan_sms_status;
                    status.running = false;
                    status.bind_url.clear();
                    status.last_error = None;
                }
            }
            if let Some(port) =
                active_port.filter(|_| listener.is_none() && Instant::now() >= retry_at)
            {
                let result = bind(port);
                retry_at = Instant::now() + Duration::from_secs(3);
                if let Ok(mut s) = runtime.lock() {
                    let status = &mut s.system.lan_sms_status;
                    match result {
                        Ok(socket) => {
                            status.running = true;
                            status.bind_url =
                                format!("http://{}:{port}", secrets::detect_local_lan_ipv4());
                            status.last_error = None;
                            listener = Some(socket);
                        }
                        Err(error) => status.last_error = Some(error),
                    }
                }
            }
            if let Some(socket) = &listener {
                match socket.accept() {
                    Ok((stream, peer)) => {
                        let accept = |notice| receive_notice(&runtime, &*wake, notice);
                        let _ = serve(
                            stream,
                            peer.ip(),
                            secrets::load_or_create_lan_sms_token,
                            accept,
                        );
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(e) => {
                        listener = None;
                        if let Ok(mut s) = runtime.lock() {
                            s.system.lan_sms_status.running = false;
                            s.system.lan_sms_status.bind_url.clear();
                            s.system.lan_sms_status.last_error = Some(e.to_string());
                        }
                    }
                }
            }
            drop(runtime);
            thread::sleep(Duration::from_millis(100));
        }
    });
}

fn receive_notice(
    runtime: &SharedRuntime,
    wake: &(dyn Fn() + Send + Sync),
    notice: ExtractedNotice,
) {
    if let Ok(mut s) = runtime.lock() {
        s.system.lan_sms_status.received_count =
            s.system.lan_sms_status.received_count.saturating_add(1);
    }
    notifications::publish(
        runtime,
        wake,
        xz_core::NotificationChannel::LanSms,
        "LAN SMS",
        &notice.sender,
        &notice,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_enforces_auth_and_ingests_only_verification_messages() {
        const TOKEN: &str = "0123456789abcdefghijklmnopqrstuv";
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let server = thread::spawn(move || {
            for _ in 0..5 {
                let (stream, peer) = listener.accept().unwrap();
                serve(
                    stream,
                    peer.ip(),
                    || TOKEN.into(),
                    |notice| tx.send(notice).unwrap(),
                )
                .unwrap();
            }
        });

        let request = |headers: &str, body: &str| {
            let mut client = TcpStream::connect(addr).unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            write!(client,
                "POST /v1/sms HTTP/1.1\r\nHost: localhost\r\n{headers}Content-Length: {}\r\n\r\n{body}",
                body.len(),
            ).unwrap();
            let mut response = String::new();
            client.read_to_string(&mut response).unwrap();
            response
        };
        assert!(request("", "").starts_with("HTTP/1.1 401"));
        assert!(request("X-XzIsland-Token: bad\r\n", "").starts_with("HTTP/1.1 403"));
        let headers = format!("Authorization: Bearer {TOKEN}\r\n");
        let filtered = request(&headers, "Buy now for ¥1234. Order 882024.");
        assert!(filtered.contains("filtered_non_otp"));
        assert!(send_local_test_sms(addr.port(), TOKEN)
            .unwrap()
            .contains("426815"));
        let headers = format!("{headers}Content-Type: application/x-www-form-urlencoded\r\n");
        let accepted = request(&headers, "from=Bank&body=Verification+code%3A+678901");
        assert!(accepted.contains("678901"));
        server.join().unwrap();
        assert_eq!(
            rx.into_iter()
                .filter_map(|n| n.otp_code)
                .collect::<Vec<_>>(),
            ["426815", "678901"]
        );
    }

    #[test]
    fn peer_guard_excludes_non_private_networks() {
        for ip in [
            "127.0.0.1",
            "::1",
            "10.0.0.1",
            "172.31.255.1",
            "192.168.0.1",
        ] {
            assert!(allowed_peer(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "8.8.8.8",
            "127.0.0.2",
            "172.32.0.0",
            "169.254.0.1",
            "100.64.0.1",
            "fe80::1",
            "0.0.0.0",
        ] {
            assert!(!allowed_peer(ip.parse().unwrap()), "{ip}");
        }
    }
}

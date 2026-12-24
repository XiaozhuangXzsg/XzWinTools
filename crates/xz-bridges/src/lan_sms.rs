use std::{
    io::{self, Read, Write},
    net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    sync::{Arc, Weak},
    thread,
    time::{Duration, Instant},
};

use xz_core::{
    otp_filter::{extract_sms_otp, ExtractedNotice, NoticeKind, NoticeSource},
    NotificationChannel,
};

use crate::{bt_sms::BT_SMS_SERVICE_UUID, notifications, secrets, SharedRuntime};

const MAX_HEADER: usize = 8 * 1024;
const MAX_BODY: usize = 16 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
const DISCOVERY_PROBE: &[u8] = b"XZISLAND_DISCOVER_V1";

const PAIRING_PAGE: &str = r#"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="referrer" content="no-referrer">
<title>XzIsland 局域网短信配对</title>
<style>
  :root {
    color-scheme: light dark;
    --bg: #f1f5f6; --card: #fff; --text: #17292e; --muted: #48616a;
    --line: #ccd9dd; --accent: #006655; --on-accent: #fff;
  }
  @media (prefers-color-scheme: dark) {
    :root {
      --bg: #111b20; --card: #1c2b32; --text: #eef6f7; --muted: #b6c9cf;
      --line: #40555d; --accent: #91e5cf; --on-accent: #10342b;
    }
  }
  * { box-sizing: border-box; }
  body { margin: 0; background: var(--bg); color: var(--text);
         font: 1rem/1.6 system-ui, sans-serif; }
  main { max-width: 36rem; margin: auto; padding: 2rem 1rem; }
  h1 { font-size: 1.65rem; line-height: 1.25; margin: 0 0 .75rem; }
  p { margin: .5rem 0; color: var(--muted); }
  section, details { background: var(--card); border: 1px solid var(--line);
                     border-radius: 1rem; padding: 1rem; margin-bottom: .75rem; }
  summary { cursor: pointer; font-weight: 650; min-height: 2.75rem; align-content: center; }
  label { display: block; margin-top: .75rem; }
  .field { display: flex; gap: .5rem; }
  input, button { font: inherit; border: 1px solid var(--line); border-radius: .6rem;
                  min-height: 2.75rem; padding: .35rem .65rem; }
  input { min-width: 0; flex: 1; background: var(--bg); color: var(--text); }
  button { background: var(--card); color: var(--text); cursor: pointer; }
  button:disabled { opacity: .65; cursor: default; }
  #send { width: 100%; margin-top: .75rem; background: var(--accent);
          color: var(--on-accent); font-weight: 650; border-color: transparent; }
  .copy-buffer { position: fixed; top: 0; left: 0; opacity: 0; pointer-events: none; }
  code { overflow-wrap: anywhere; }
</style>
</head>
<body>
<main>
  <h1>局域网短信配对</h1>
  <section aria-label="连接与测试">
    <p id="connection" role="status">未检测到配对令牌，请重新扫描电脑端 XzIsland 设置中的二维码</p>
    <button id="send" type="button" disabled>发送测试验证码到电脑</button>
    <p id="result" role="status"></p>
  </section>
  <details>
    <summary>iOS 快捷指令（自动化）</summary>
    <ol>
      <li>打开「快捷指令」→「自动化」→「+」→「收到信息」（部分版本显示「信息」）。按需设置发件人或内容条件。</li>
      <li>添加「获取 URL 内容」，粘贴接收地址，方法选 POST。添加 X-XzIsland-Token 请求头并粘贴令牌。请求体选 JSON，将收到的信息的发件人和正文分别赋给 sender 和 body。</li>
      <li>选择「立即运行」并保存。首次手动测试时若系统询问本地网络权限，请允许。</li>
    </ol>
  </details>
  <details>
    <summary>Android SmsForwarder / MacroDroid</summary>
    <p>SmsForwarder 新建 Webhook 发送通道，添加短信转发规则并选择该通道。MacroDroid 使用「收到短信」触发器和「HTTP 请求」动作。</p>
    <p>方法选 POST，粘贴接收地址和 X-XzIsland-Token 请求头。Content-Type 选 application/json，使用应用内置变量替换模板里的发件人和短信内容。请按应用提示授予短信权限。</p>
  </details>
  <details>
    <summary>手机开着代理连不上怎么办？</summary>
    <p>确认手机与电脑处于同一局域网。使用规则模式，把局域网直连规则放在代理和兜底规则之前。</p>
    <p><strong>Clash / Mihomo / FlClash</strong> 在配置的 rules 中添加规则。开启了 TUN 或系统 VPN 时，也可以在分应用设置里排除短信转发应用。</p>
    <div class="field"><input id="mihomo-rule" aria-label="Mihomo 直连规则" readonly value="IP-CIDR,192.168.0.0/16,DIRECT,no-resolve"><button type="button" data-copy="mihomo-rule">复制规则</button></div>
    <p><strong>v2rayNG</strong> 在路由规则中将下面的网段加入直连。也可以在分应用代理中选用绕过模式并勾选短信转发应用。</p>
    <div class="field"><input id="lan-cidr" aria-label="局域网网段" readonly value="192.168.0.0/16"><button type="button" data-copy="lan-cidr">复制网段</button></div>
    <p><strong>Sing-box</strong> 把下面的规则放进 route.rules，确保 direct 与配置中直连出站的标签一致。客户端支持分应用模式时，也可将转发应用加入排除列表。</p>
    <div class="field"><input id="sing-rule" aria-label="Sing-box 直连规则" readonly value='{"ip_cidr":["192.168.0.0/16"],"action":"route","outbound":"direct"}'><button type="button" data-copy="sing-rule">复制规则</button></div>
    <p><strong>Shadowrocket</strong> 在配置的规则列表添加 IP-CIDR → DIRECT，并放在 FINAL 之前。若配置提供「跳过代理」，也可将同一网段加入该列表。</p>
    <div class="field"><input id="shadow-rule" aria-label="Shadowrocket 直连规则" readonly value="IP-CIDR,192.168.0.0/16,DIRECT"><button type="button" data-copy="shadow-rule">复制规则</button></div>
    <p>若电脑地址在 10.0.0.0/8 或 172.16.0.0/12，请将规则中的网段换为实际地址或网段。</p>
  </details>
  <section aria-label="备选连接">
    <label for="bt-uuid">蓝牙直连 UUID（RFCOMM）</label>
    <div class="field"><input id="bt-uuid" readonly value="__BT_UUID__"><button type="button" data-copy="bt-uuid">复制</button></div>
    <!--TAILSCALE_ADDRESS-->
  </section>
  <section aria-label="转发配置">
    <label for="address">接收地址</label>
    <div class="field"><input id="address" readonly><button type="button" data-copy="address" aria-label="复制接收地址">复制</button></div>
    <label for="method">请求方法</label>
    <div class="field"><input id="method" readonly value="POST"><button type="button" data-copy="method" aria-label="复制请求方法">复制</button></div>
    <label for="header-name">令牌请求头名称</label>
    <div class="field"><input id="header-name" readonly value="X-XzIsland-Token"><button type="button" data-copy="header-name" aria-label="复制请求头名称">复制</button></div>
    <label for="token">请求头令牌（X-XzIsland-Token）</label>
    <div class="field"><input id="token" readonly><button type="button" data-copy="token" aria-label="复制请求头令牌" disabled>复制</button></div>
    <label for="content-type">Content-Type</label>
    <div class="field"><input id="content-type" readonly value="application/json"><button type="button" data-copy="content-type" aria-label="复制 Content-Type">复制</button></div>
    <label for="template">JSON 模板</label>
    <div class="field"><input id="template" readonly value='{"sender":"发件人","body":"短信内容"}'><button type="button" data-copy="template" aria-label="复制 JSON 模板">复制</button></div>
    <p id="copy-status" role="status"></p>
    <p>手机连不上时，请确保手机和电脑在同一局域网，并在电脑的 XzIsland 设置页点击「一键放行防火墙端口」。</p>
  </section>
</main>
<script>
  const token = new URLSearchParams(window.location.hash.slice(1)).get('token');
  const send = document.getElementById('send');
  const connection = document.getElementById('connection');
  const result = document.getElementById('result');
  const copyStatus = document.getElementById('copy-status');
  document.getElementById('address').value = window.location.origin + '/v1/sms';

  async function request(path, body) {
    const headers = { 'X-XzIsland-Token': token };
    const options = { headers, redirect: 'error' };
    if (body) {
      options.method = 'POST';
      headers['Content-Type'] = 'application/json';
      options.body = JSON.stringify(body);
    }
    const response = await fetch(path, options).catch(() => {
      throw new Error('无法访问电脑，请确认手机与电脑在同一局域网，且电脑已启用短信接收。');
    });
    const data = await response.json().catch(() => ({}));
    if (!response.ok) {
      const reasons = {
        token_required: '缺少配对令牌，请重新扫码。',
        invalid_token: '配对令牌无效，请重新扫码。',
        peer_not_allowed: '电脑拒绝了当前网络来源。'
      };
      throw new Error(reasons[data.error] || '电脑返回 HTTP ' + response.status + '。');
    }
    return data;
  }

  if (token) {
    document.getElementById('token').value = token;
    document.querySelector('[data-copy="token"]').disabled = false;
    connection.textContent = '正在连接电脑 XzIsland…';
    request('/v1/health').then(data => {
      if (data.ok !== true) throw new Error('电脑返回了无法识别的状态。');
      connection.textContent = '已连接到电脑 XzIsland';
    }).catch(error => {
      connection.textContent = '连接失败：' + error.message;
    }).finally(() => { send.disabled = false; });
  }

  send.addEventListener('click', async () => {
    send.disabled = true;
    result.textContent = '正在发送…';
    try {
      const data = await request('/v1/sms', {
        sender: '手机扫码测试',
        body: '您的验证码是 426815，请在 5 分钟内使用。'
      });
      result.textContent = data.accepted === true
        ? '电脑已接收测试验证码。'
        : '电脑返回了无法识别的状态。';
    } catch (error) {
      result.textContent = '发送失败：' + error.message;
    } finally {
      send.disabled = false;
    }
  });

  async function copy(value) {
    if (navigator.clipboard) {
      try {
        await navigator.clipboard.writeText(value);
        return true;
      } catch {
        // Plain HTTP or denied clipboard access may require the selection fallback.
      }
    }
    const buffer = document.createElement('textarea');
    buffer.className = 'copy-buffer';
    buffer.value = value;
    buffer.readOnly = true;
    const active = document.activeElement;
    document.body.appendChild(buffer);
    try {
      buffer.select();
      buffer.setSelectionRange(0, buffer.value.length);
      return document.execCommand('copy');
    } finally {
      buffer.remove();
      active?.focus();
    }
  }

  for (const button of document.querySelectorAll('[data-copy]')) {
    button.addEventListener('click', async () => {
      const field = document.getElementById(button.dataset.copy);
      const copied = await copy(field.value).catch(() => false);
      copyStatus.textContent = copied ? '已复制。' : '复制失败，请长按对应字段手动复制。';
    });
  }
</script>
</body>
</html>"#;

/// The phone client reads the token from the fragment and sends it in a header.
pub fn build_lan_sms_pairing_payload(ip: &str, port: u16, token: &str) -> String {
    if ip.parse::<std::net::Ipv6Addr>().is_ok() {
        format!("http://[{ip}]:{port}/pair#token={token}")
    } else {
        format!("http://{ip}:{port}/pair#token={token}")
    }
}

fn pairing_page(port: u16, tailscale_ip: Option<std::net::Ipv4Addr>) -> String {
    let mesh = tailscale_ip.map_or_else(String::new, |ip| {
        format!(r#"<label for="mesh-url">Tailscale 接收地址</label>
    <div class="field"><input id="mesh-url" readonly value="http://{ip}:{port}/v1/sms"><button type="button" data-copy="mesh-url">复制</button></div>"#)
    });
    PAIRING_PAGE
        .replace("__BT_UUID__", BT_SMS_SERVICE_UUID)
        .replace("<!--TAILSCALE_ADDRESS-->", &mesh)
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
        IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || secrets::is_shared_ipv4(ip),
        IpAddr::V6(ip) => ip.to_ipv4_mapped().map_or_else(
            || ip.is_loopback() || ip.segments()[0] & 0xfe00 == 0xfc00,
            |ip| allowed_peer(ip.into()),
        ),
    }
}

pub(crate) fn valid_token(token: &str) -> bool {
    token.len() == 32
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(crate) fn token_matches(expected: &str, actual: &str) -> bool {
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
    reply_with_content_type(stream, status, "application/json", &body.to_string())
}

fn reply_with_content_type(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &str,
) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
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

const SENDER_FIELDS: &[&str] = &["sender", "from", "phone", "tel", "title", "sim", "card"];
const BODY_FIELDS: &[&str] = &[
    "body", "text", "message", "content", "msg", "sms", "data", "desp",
];

fn form_fields(text: &str) -> (Option<String>, Option<String>) {
    let fields: Vec<_> = text
        .split('&')
        .filter_map(|field| {
            let (key, value) = field.split_once('=')?;
            Some((decode_form(key)?, decode_form(value)?))
        })
        .collect();
    let get = |aliases: &[&str]| {
        aliases.iter().find_map(|alias| {
            fields
                .iter()
                .find(|(key, value)| key.eq_ignore_ascii_case(alias) && !value.trim().is_empty())
                .map(|(_, value)| value.clone())
        })
    };
    (get(SENDER_FIELDS), get(BODY_FIELDS))
}

fn parse_sms(content_type: &str, text: &str, query: &str) -> Option<(String, String)> {
    let (query_sender, query_body) = form_fields(query);
    let content_type = content_type.split(';').next()?.trim().to_ascii_lowercase();
    let (sender, body) = if text.trim().is_empty() {
        (None, None)
    } else if content_type == "application/x-www-form-urlencoded" {
        form_fields(text)
    } else {
        let json: Option<serde_json::Value> = serde_json::from_str(text).ok();
        if let Some(object) = json.as_ref().and_then(serde_json::Value::as_object) {
            let get = |fields: &[&str]| {
                fields.iter().find_map(|field| {
                    let value = object.get(*field)?;
                    let text = match value {
                        serde_json::Value::String(text) => text.clone(),
                        serde_json::Value::Number(number) => number.to_string(),
                        _ => return None,
                    };
                    (!text.trim().is_empty()).then_some(text)
                })
            };
            let result = (get(SENDER_FIELDS), get(BODY_FIELDS));
            if content_type == "application/json" || result.0.is_some() || result.1.is_some() {
                result
            } else {
                (None, Some(text.to_owned()))
            }
        } else if content_type == "application/json" {
            (None, Some(json?.as_str()?.to_owned()))
        } else {
            (None, Some(text.to_owned()))
        }
    };
    let body = body.or(query_body)?;
    (!body.trim().is_empty()).then(|| (sender.or(query_sender).unwrap_or_default(), body))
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
    let (path, query) = path.split_once('?').unwrap_or((path.as_str(), ""));
    if method == "GET"
        && (matches!(path, "/pair" | "/") || (path == "/v1/sms" && headers.token.is_none()))
    {
        let port = stream.local_addr()?.port();
        let mesh = secrets::detect_tailscale_ipv4().and_then(|ip| ip.parse().ok());
        return reply_with_content_type(
            &mut stream,
            "200 OK",
            "text/html; charset=utf-8",
            &pairing_page(port, mesh),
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
    match (method.as_str(), path) {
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
        .and_then(|text| parse_sms(&headers.content_type, text, query))
    else {
        return reply(
            &mut stream,
            "400 Bad Request",
            json!({"error":"invalid_sms"}),
        );
    };
    let notice = sms_notice(&sender, &body);
    let response = match notice.kind {
        NoticeKind::ChatMessage => json!({"accepted":true,"kind":"sms"}),
        _ => json!({"accepted":true,"otp":notice.otp_code}),
    };
    ingest(notice);
    reply(&mut stream, "200 OK", response)
}

pub(crate) fn sms_notice(sender: &str, body: &str) -> ExtractedNotice {
    extract_sms_otp(sender, body).unwrap_or_else(|| ExtractedNotice {
        kind: NoticeKind::ChatMessage,
        source: NoticeSource::PhoneSms,
        sender: sender.trim().to_owned(),
        body: body.trim().to_owned(),
        otp_code: None,
        verify_url: None,
    })
}

fn bind(port: u16) -> Result<Vec<TcpListener>, String> {
    fn bind_address(ip: &str, port: u16) -> io::Result<TcpListener> {
        let listener = TcpListener::bind((ip, port))?;
        listener.set_nonblocking(true)?;
        Ok(listener)
    }
    secrets::try_load_or_create_lan_sms_token()?;
    let ipv4 = bind_address("0.0.0.0", port).map_err(|err| err.to_string())?;
    Ok(std::iter::once(ipv4)
        .chain(bind_address("::", port).ok())
        .collect())
}

fn discovery_reply(port: u16, host: &str, ip: &str, tailscale_ip: Option<&str>) -> String {
    let info = serde_json::json!({
        "service": "xzisland-sms", "version": 1, "host": host, "ip": ip,
        "tailscale_ip": tailscale_ip, "port": port, "bt_uuid": BT_SMS_SERVICE_UUID,
    });
    format!("{info}\n")
}

fn is_discovery_request(data: &[u8], source: IpAddr) -> bool {
    data == DISCOVERY_PROBE && allowed_peer(source)
}

fn start_discovery(runtime: Weak<std::sync::Mutex<xz_core::RuntimeSnapshot>>) {
    thread::spawn(move || {
        let host = std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_else(|_| "XzIsland".into());
        let mut active_port = None;
        let mut socket = None;
        let mut retry_at = Instant::now();
        let mut refresh_at = Instant::now();
        let mut response = String::new();
        let mut buffer = [0; 64];
        let mut cfg_seq = crate::config_change_seq();
        while let Some(runtime) = runtime.upgrade() {
            let Ok(state) = runtime.lock() else { break };
            let cfg = &state.config.notifications;
            let desired = (cfg.lan_sms_enabled && cfg.lan_sms_udp_discovery)
                .then_some(cfg.lan_sms_port.max(1024));
            drop(state);
            drop(runtime);
            let now = Instant::now();
            if active_port != desired {
                active_port = desired;
                socket = None;
                retry_at = now;
                refresh_at = now;
            }
            if let Some(port) = desired {
                if socket.is_none() && now >= retry_at {
                    socket = UdpSocket::bind(("0.0.0.0", port))
                        .and_then(|socket| {
                            socket.set_read_timeout(Some(Duration::from_millis(450)))?;
                            Ok(socket)
                        })
                        .ok();
                    retry_at = now + Duration::from_secs(3);
                }
                if let Some(socket) = &socket {
                    if let Ok((len, source)) = socket.recv_from(&mut buffer) {
                        if is_discovery_request(&buffer[..len], source.ip()) {
                            if now >= refresh_at {
                                response = discovery_reply(
                                    port,
                                    &host,
                                    &secrets::detect_local_lan_ipv4(),
                                    secrets::detect_tailscale_ipv4().as_deref(),
                                );
                                refresh_at = now + Duration::from_secs(10);
                            }
                            let _ = socket.send_to(response.as_bytes(), source);
                        }
                    }
                } else {
                    cfg_seq = crate::wait_config_change(cfg_seq, Duration::from_secs(2));
                }
            } else {
                cfg_seq = crate::wait_config_change(cfg_seq, Duration::from_secs(30));
            }
        }
    });
}

pub(crate) fn start(
    runtime: Weak<std::sync::Mutex<xz_core::RuntimeSnapshot>>,
    wake: Arc<dyn Fn() + Send + Sync>,
) {
    start_discovery(runtime.clone());
    thread::spawn(move || {
        let mut active_port = None;
        let mut listener = None;
        let mut retry_at = Instant::now();
        let mut cfg_seq = crate::config_change_seq();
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
            let mut socket_error = None;
            let mut accepted_any = false;
            for socket in listener.iter().flatten() {
                match socket.accept() {
                    Ok((stream, peer)) => {
                        accepted_any = true;
                        let accept = |notice| {
                            receive_notice(&runtime, &*wake, NotificationChannel::LanSms, notice)
                        };
                        let _ = serve(
                            stream,
                            peer.ip(),
                            secrets::load_or_create_lan_sms_token,
                            accept,
                        );
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(e) => {
                        socket_error = Some(e.to_string());
                        break;
                    }
                }
            }
            if let Some(error) = socket_error {
                listener = None;
                if let Ok(mut s) = runtime.lock() {
                    s.system.lan_sms_status.running = false;
                    s.system.lan_sms_status.bind_url.clear();
                    s.system.lan_sms_status.last_error = Some(error);
                }
            }
            drop(runtime);
            if active_port.is_none() {
                cfg_seq = crate::wait_config_change(cfg_seq, Duration::from_secs(30));
            } else if !accepted_any {
                cfg_seq = crate::wait_config_change(cfg_seq, Duration::from_millis(250));
            }
        }
    });
}

pub(crate) fn receive_notice(
    runtime: &SharedRuntime,
    wake: &(dyn Fn() + Send + Sync),
    channel: NotificationChannel,
    notice: ExtractedNotice,
) {
    if let Ok(mut s) = runtime.lock() {
        s.system.lan_sms_status.received_count =
            s.system.lan_sms_status.received_count.saturating_add(1);
    }
    let app = match channel {
        NotificationChannel::BtSms => "Bluetooth SMS",
        NotificationChannel::RelaySms => "HTTPS SMS",
        _ => "LAN SMS",
    };
    notifications::publish(runtime, wake, channel, app, &notice.sender, &notice);
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0123456789abcdefghijklmnopqrstuv";

    fn exchange(request: &str, peer: IpAddr) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client.set_read_timeout(Some(REQUEST_TIMEOUT)).unwrap();
        client.write_all(request.as_bytes()).unwrap();
        let (stream, _) = listener.accept().unwrap();
        serve(stream, peer, || TOKEN.into(), |_| panic!("unexpected SMS")).unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        response
    }

    #[test]
    fn qr_payload_keeps_the_token_in_the_pairing_fragment() {
        assert_eq!(
            build_lan_sms_pairing_payload("192.168.0.42", 9123, TOKEN),
            format!("http://192.168.0.42:9123/pair#token={TOKEN}")
        );
        assert_eq!(
            build_lan_sms_pairing_payload("fd7a:115c:a1e0::1", 9123, TOKEN),
            format!("http://[fd7a:115c:a1e0::1]:9123/pair#token={TOKEN}")
        );
    }

    #[test]
    fn pairing_page_supports_new_and_legacy_qr_codes_without_disclosing_token() {
        for path in [
            "/pair",
            "/pair?source=qr",
            "/",
            "/v1/sms",
            "/v1/sms?source=qr",
        ] {
            let request = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n");
            let response = exchange(&request, IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));
            let (headers, body) = response.split_once("\r\n\r\n").unwrap();
            assert!(headers.starts_with("HTTP/1.1 200 OK"), "{path}: {headers}");
            assert!(headers.contains("Content-Type: text/html; charset=utf-8"));
            assert!(headers.contains("Cache-Control: no-store"));
            assert!(headers.contains("Connection: close"));
            assert!(body.contains("局域网短信配对"));
            assert!(body.contains("发送测试验证码到电脑"));
            assert!(!response.contains(TOKEN));
        }
    }

    #[test]
    fn pairing_and_api_routes_enforce_the_peer_guard_and_api_auth() {
        // The peer guard replies before reading a request.
        let response = exchange("", "8.8.8.8".parse().unwrap());
        assert!(response.starts_with("HTTP/1.1 403"));
        assert!(response.ends_with(r#"{"error":"peer_not_allowed"}"#));

        let peer = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
        for (method, path) in [("GET", "/v1/health"), ("POST", "/v1/sms")] {
            for (header, status, error) in [
                ("", "401", "token_required"),
                ("X-XzIsland-Token: bad\r\n", "403", "invalid_token"),
            ] {
                let request = format!(
                    "{method} {path}?token={TOKEN} HTTP/1.1\r\nHost: localhost\r\n{header}\r\n"
                );
                let response = exchange(&request, peer);
                assert!(response.starts_with(&format!("HTTP/1.1 {status}")));
                assert!(response.ends_with(&format!(r#"{{"error":"{error}"}}"#)));
            }
        }
        let request = format!(
            "GET /v1/health HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {TOKEN}\r\n\r\n"
        );
        assert!(exchange(&request, peer).ends_with(r#"{"ok":true}"#));
    }

    #[test]
    fn loopback_enforces_auth_and_ingests_sms() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let server = thread::spawn(move || {
            for _ in 0..7 {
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

        let request = |path: &str, headers: &str, body: &str| {
            let mut client = TcpStream::connect(addr).unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            write!(client,
                "POST {path} HTTP/1.1\r\nHost: localhost\r\n{headers}Content-Length: {}\r\n\r\n{body}",
                body.len(),
            ).unwrap();
            let mut response = String::new();
            client.read_to_string(&mut response).unwrap();
            response
        };
        let sms = "/v1/sms";
        assert!(request(sms, "", "").starts_with("HTTP/1.1 401"));
        assert!(request(sms, "X-XzIsland-Token: bad\r\n", "").starts_with("HTTP/1.1 403"));
        let headers = format!("Authorization: Bearer {TOKEN}\r\n");
        let plain = request(sms, &headers, "Buy now for ¥1234. Order 882024.");
        assert!(plain.ends_with(r#"{"accepted":true,"kind":"sms"}"#));
        assert!(
            request("/v1/sms?msg=Your+OTP+is+X9B2C4&from=%2B123", &headers, "").contains("X9B2C4")
        );
        assert!(send_local_test_sms(addr.port(), TOKEN)
            .unwrap()
            .contains("426815"));
        let test_sms = request(
            sms,
            &format!("X-XzIsland-Token: {TOKEN}\r\nContent-Type: application/json\r\n"),
            r#"{"sender":"手机扫码测试","body":"您的验证码是 426815，请在 5 分钟内使用。"}"#,
        );
        assert!(test_sms.ends_with(r#"{"accepted":true,"otp":"426815"}"#));
        let headers = format!("{headers}Content-Type: application/x-www-form-urlencoded\r\n");
        let accepted = request(sms, &headers, "from=Bank&body=Verification+code%3A+678901");
        assert!(accepted.contains("678901"));
        server.join().unwrap();
        let notices: Vec<_> = rx.into_iter().collect();
        assert_eq!(notices[0].kind, NoticeKind::ChatMessage);
        assert_eq!(notices[0].source, NoticeSource::PhoneSms);
        assert_eq!(notices[1].sender, "+123");
        assert_eq!(
            notices
                .into_iter()
                .filter_map(|n| n.otp_code)
                .collect::<Vec<_>>(),
            ["X9B2C4", "426815", "426815", "678901"]
        );
    }

    #[test]
    fn sms_parser_accepts_forwarder_aliases_and_arbitrary_text() {
        for sender in SENDER_FIELDS {
            for body in BODY_FIELDS {
                let json = format!(r#"{{"{sender}":"Bank","{body}":"hello"}}"#);
                let form = format!("{sender}=Bank&{body}=hello");
                let expected = Some(("Bank".into(), "hello".into()));
                assert_eq!(parse_sms("application/json", &json, ""), expected);
                assert_eq!(
                    parse_sms("application/x-www-form-urlencoded", &form, ""),
                    expected
                );
                assert_eq!(parse_sms("", "", &form), expected);
            }
        }
        assert_eq!(
            parse_sms("text/plain", "{hello}", "phone=Bank"),
            Some(("Bank".into(), "{hello}".into()))
        );
        assert!(parse_sms("text/plain", "  ", "").is_none());
        assert!(parse_sms("application/json", "{malformed", "").is_none());
    }

    #[test]
    fn peer_guard_excludes_non_private_networks() {
        for ip in [
            "127.0.0.1",
            "127.0.0.2",
            "::1",
            "10.0.0.1",
            "172.31.255.1",
            "192.168.0.1",
            "100.64.0.0",
            "100.127.255.255",
            "fc00::1",
            "fd7a:115c:a1e0::1",
            "::ffff:100.64.0.1",
        ] {
            assert!(allowed_peer(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "8.8.8.8",
            "172.32.0.0",
            "169.254.0.1",
            "100.63.255.255",
            "100.128.0.0",
            "::ffff:8.8.8.8",
            "fe80::1",
            "0.0.0.0",
        ] {
            assert!(!allowed_peer(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn discovery_reply_contains_only_pairing_metadata() {
        let reply = discovery_reply(37921, "PC \"A\"", "192.168.1.2", Some("100.64.1.2"));
        assert!(reply.ends_with('\n'));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&reply).unwrap(),
            serde_json::json!({
                "service": "xzisland-sms", "version": 1, "host": "PC \"A\"", "ip": "192.168.1.2",
                "tailscale_ip": "100.64.1.2", "port": 37921, "bt_uuid": BT_SMS_SERVICE_UUID,
            })
        );
        assert!(is_discovery_request(
            DISCOVERY_PROBE,
            "192.168.0.5".parse().unwrap()
        ));
        assert!(!is_discovery_request(
            DISCOVERY_PROBE,
            "8.8.8.8".parse().unwrap()
        ));
        assert!(!is_discovery_request(
            b"XZISLAND_DISCOVER_V1\n",
            "192.168.0.5".parse().unwrap()
        ));
        assert!(pairing_page(37921, Some("100.64.1.2".parse().unwrap()))
            .contains("http://100.64.1.2:37921/v1/sms"));
        assert!(pairing_page(37921, None).contains(BT_SMS_SERVICE_UUID));
    }
}

use std::{
    sync::{Arc, Mutex, Weak},
    thread,
    time::{Duration, Instant},
};
use xz_core::{NotificationChannel, RuntimeSnapshot};

struct RelayUrl {
    host: String,
    port: u16,
    path: String,
}

fn relay_url(base_url: &str, endpoint: &str) -> Result<RelayUrl, String> {
    let url = xz_core::validate_public_https_url(base_url)?;
    let rest = &url["https://".len()..];
    if rest.contains(['?', '#']) {
        return Err("中继地址不能包含查询参数或片段".into());
    }
    let end = rest.find('/').unwrap_or(rest.len());
    let (authority, prefix) = rest.split_at(end);
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, port.parse().map_err(|_| "无效的 HTTPS 端口")?),
        None => (authority, 443),
    };
    Ok(RelayUrl {
        host: host.to_owned(),
        port,
        path: format!("{}{endpoint}", prefix.trim_end_matches('/')),
    })
}

fn request(base_url: &str, endpoint: &str, token: &str) -> Result<Vec<u8>, String> {
    let RelayUrl { host, port, path } = relay_url(base_url, endpoint)?;
    if !crate::lan_sms::valid_token(token) {
        return Err("无效的短信配对令牌".into());
    }
    #[cfg(windows)]
    {
        use std::net::ToSocketAddrs;
        let mut addresses = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|err| format!("无法解析中继域名：{err}"))?
            .peekable();
        if addresses.peek().is_none()
            || !addresses.all(|addr| crate::winhttp::is_allowed_resolved_ip(addr.ip()))
        {
            return Err("中继域名须解析为公网地址".into());
        }
        let (status, body) = crate::winhttp::get_sms_relay(&host, port, &path, token)
            .ok_or("无法连接 HTTPS 中继")?;
        match status {
            200 => Ok(body),
            401 | 403 => Err("中继拒绝了配对令牌".into()),
            _ => Err(format!("中继返回 HTTP {status}")),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (host, port, path);
        Err("HTTPS 中继需要 Windows WinHTTP".into())
    }
}

/// Check the relay without pulling queued messages.
pub fn test_relay_connection(base_url: &str, token: &str) -> Result<String, String> {
    let payload = request(base_url, "/v1/health", token)?;
    let response: serde_json::Value =
        serde_json::from_slice(&payload).map_err(|_| "中继健康检查响应不是 JSON")?;
    if response.get("ok").and_then(serde_json::Value::as_bool) != Some(true) {
        return Err("中继未确认健康状态".into());
    }
    Ok("HTTPS 中继连接成功".into())
}

#[derive(serde::Deserialize)]
struct Message {
    #[serde(default, alias = "from")]
    sender: String,
    #[serde(alias = "content")]
    body: String,
    #[serde(default)]
    timestamp_ms: u64,
}

fn parse_messages(payload: &[u8]) -> Result<Vec<Message>, String> {
    #[derive(serde::Deserialize)]
    struct Queue {
        #[serde(default)]
        items: Option<Vec<serde_json::Value>>,
        #[serde(default)]
        messages: Option<Vec<serde_json::Value>>,
    }

    let queue: Queue = serde_json::from_slice(payload).map_err(|_| "中继短信响应格式无效")?;
    let entries = queue
        .items
        .or(queue.messages)
        .ok_or("中继响应缺少短信列表")?;
    let mut messages: Vec<Message> = entries
        .into_iter()
        .filter_map(|item| serde_json::from_value::<Message>(item).ok())
        .filter(|item| !item.body.trim().is_empty())
        .collect();
    messages.sort_by_key(|item| item.timestamp_ms);
    Ok(messages)
}

pub(crate) fn start(runtime: Weak<Mutex<RuntimeSnapshot>>, wake: Arc<dyn Fn() + Send + Sync>) {
    thread::spawn(move || {
        let mut current = None;
        let mut next_poll = Instant::now();
        let mut cfg_seq = crate::config_change_seq();
        while let Some(shared) = runtime.upgrade() {
            let Ok(state) = shared.lock() else { break };
            let cfg = &state.config.notifications;
            let desired = if cfg.relay_sms_enabled && !cfg.relay_sms_url.trim().is_empty() {
                Some((
                    cfg.relay_sms_url.trim().to_owned(),
                    cfg.relay_sms_poll_secs.clamp(3, 120),
                ))
            } else {
                None
            };
            drop(state);
            if current != desired {
                current = desired;
                next_poll = Instant::now();
                update_status(&shared, &*wake, false, None);
            }
            if let Some((url, interval)) = &current {
                if Instant::now() >= next_poll {
                    let result = crate::secrets::try_load_or_create_lan_sms_token()
                        .and_then(|token| request(url, "/v1/pull", &token))
                        .and_then(|payload| parse_messages(&payload));
                    next_poll = Instant::now() + Duration::from_secs(u64::from(*interval));
                    if shared.lock().is_ok_and(|s| {
                        s.config.notifications.relay_sms_enabled
                            && s.config.notifications.relay_sms_url.trim() == url
                    }) {
                        match result {
                            Ok(messages) => {
                                update_status(&shared, &*wake, true, None);
                                for message in messages {
                                    crate::lan_sms::receive_notice(
                                        &shared,
                                        &*wake,
                                        NotificationChannel::RelaySms,
                                        crate::lan_sms::sms_notice(&message.sender, &message.body),
                                    );
                                }
                            }
                            Err(error) => update_status(&shared, &*wake, false, Some(error)),
                        }
                    }
                }
            }
            drop(shared);
            let wait = if current.is_some() {
                next_poll
                    .saturating_duration_since(Instant::now())
                    .clamp(Duration::from_millis(250), Duration::from_secs(5))
            } else {
                Duration::from_secs(30)
            };
            cfg_seq = crate::wait_config_change(cfg_seq, wait);
        }
    });
}

fn update_status(
    runtime: &crate::SharedRuntime,
    wake: &(dyn Fn() + Send + Sync),
    running: bool,
    error: Option<String>,
) {
    let changed = runtime.lock().is_ok_and(|mut state| {
        let status = &mut state.system.lan_sms_status;
        let changed = status.relay_running != running || status.relay_error != error;
        status.relay_running = running;
        status.relay_error = error;
        changed
    });
    if changed {
        wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_public_https_and_appends_to_base_path() {
        let url = relay_url(" https://relay.example.com:8443/companion/ ", "/v1/pull").unwrap();
        assert_eq!(
            (url.host.as_str(), url.port, url.path.as_str()),
            ("relay.example.com", 8443, "/companion/v1/pull")
        );
        for blocked in [
            "http://relay.example.com",
            "https://127.0.0.1",
            "https://192.168.0.1",
            "https://100.64.0.1",
            "https://relay.example.com?key=1",
            "https://relay.example.com/#key",
            "https://relay.example.com@127.0.0.1",
        ] {
            assert!(relay_url(blocked, "/v1/pull").is_err(), "{blocked}");
        }
    }

    #[test]
    fn accepts_both_queue_names_and_keeps_valid_sms_in_timestamp_order() {
        for key in ["items", "messages"] {
            let payload = format!(
                r#"{{"{key}":[
                {{"sender":"Bank","body":"Verification code: 426815","timestamp_ms":20}},
                {{"from":"Pei","content":"Hello","timestamp_ms":10}},
                {{"sender":"Ignore","body":"  "}},
                null
            ]}}"#
            );
            let items = parse_messages(payload.as_bytes()).unwrap();
            assert_eq!(items.len(), 2);
            assert_eq!((&*items[0].sender, &*items[0].body), ("Pei", "Hello"));
            assert_eq!(
                crate::lan_sms::sms_notice(&items[1].sender, &items[1].body)
                    .otp_code
                    .as_deref(),
                Some("426815")
            );
        }
        assert!(parse_messages(br#"{"items":[]}"#).unwrap().is_empty());
        assert!(parse_messages(br#"{"ok":true}"#).is_err());
    }
}

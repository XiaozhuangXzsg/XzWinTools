//! Receives captions from the browser extension and falls back to visible browser windows and Windows Live Captions.

use crate::SharedRuntime;
use std::sync::Arc;
use xz_core::BrowserCcSnapshot;

const BODY_LIMIT: usize = 16 * 1024;

#[derive(serde::Deserialize)]
struct Payload {
    source: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    secondary: String,
    #[serde(default)]
    active: bool,
    #[serde(default)]
    mode: String,
}

pub fn parse_cc_payload(body: &[u8]) -> Option<BrowserCcSnapshot> {
    if body.len() > BODY_LIMIT {
        return None;
    }
    let payload: Payload = serde_json::from_slice(body).ok()?;
    let source = match payload.source.trim().to_ascii_lowercase().as_str() {
        "bilibili" => "Bilibili",
        "youtube" => "YouTube",
        _ => return None,
    };
    let text = payload.text.trim();
    let secondary = payload.secondary.trim();
    let valid_text = |line: &str| {
        line.chars().count() <= 2048
            && !line
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
    };
    if !valid_text(text) || !valid_text(secondary) || (payload.active && text.is_empty()) {
        return None;
    }
    let channel = if payload.mode.trim().eq_ignore_ascii_case("timeline") {
        "extension_timeline"
    } else {
        "extension"
    };
    Some(BrowserCcSnapshot {
        active: payload.active,
        source: source.into(),
        channel: channel.into(),
        text: text.into(),
        secondary: secondary.into(),
        updated_ms: 0,
        history: Vec::new(),
    })
}

/// Returns an empty token when secure random generation or storage fails.
pub fn ensure_bridge_token() -> String {
    #[cfg(windows)]
    {
        native::token_at(&xz_core::app_data_dir().join("cc_bridge_token")).unwrap_or_default()
    }
    #[cfg(not(windows))]
    String::new()
}

pub fn start_browser_cc_worker(runtime: SharedRuntime, wake: Arc<dyn Fn() + Send + Sync>) {
    #[cfg(windows)]
    native::start(Arc::downgrade(&runtime), wake);
    #[cfg(not(windows))]
    drop((runtime, wake));
}

#[cfg(windows)]
#[path = "browser_cc/native.rs"]
mod native;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_extension_captions_and_rejects_unknown_sources() {
        let caption = parse_cc_payload(
            br#"{"source":"YouTube","text":" hello ","secondary":"world","active":true}"#,
        )
        .unwrap();
        assert!(caption.active);
        assert_eq!(caption.channel, "extension");
        assert_eq!(caption.text, "hello");
        assert_eq!(caption.secondary, "world");
        let timeline = parse_cc_payload(
            r#"{"source":"Bilibili","text":"你好","secondary":"Hello","active":true,"mode":"timeline"}"#.as_bytes(),
        )
        .unwrap();
        assert_eq!(timeline.channel, "extension_timeline");
        assert_eq!(timeline.source, "Bilibili");
        assert!(parse_cc_payload(br#"{"source":"Other","text":"hello","active":true}"#).is_none());
    }
}

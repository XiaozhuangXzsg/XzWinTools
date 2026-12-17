//! Native Gemini streaming chat.

use serde_json::Value;
use std::sync::{atomic::AtomicBool, Arc};
use xz_core::{AiChatMessage, GeminiConfig};

pub const GEMINI_PRESET_MODELS: &[(&str, &str)] = &[
    ("gemini-2.5-flash", "Gemini 2.5 Flash（极速推荐）"),
    ("gemini-2.5-pro", "Gemini 2.5 Pro（深度推理）"),
    ("gemini-2.0-flash", "Gemini 2.0 Flash（轻量）"),
];

pub fn parse_sse_text_deltas(line: &str) -> Vec<String> {
    let Some(json) = line.strip_prefix("data:") else {
        return Vec::new();
    };
    let Ok(event) = serde_json::from_str::<Value>(json.trim()) else {
        return Vec::new();
    };
    event["candidates"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|candidate| candidate["content"]["parts"].as_array())
        .flatten()
        .filter_map(|part| part["text"].as_str())
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn stream_chat(
    cfg: &GeminiConfig,
    history: &[AiChatMessage],
    cancel: Arc<AtomicBool>,
    on_delta: impl FnMut(String),
) -> Result<String, String> {
    #[cfg(windows)]
    {
        stream_request(cfg, history, &cancel, on_delta)
    }
    #[cfg(not(windows))]
    {
        let _ = (cfg, history, cancel, on_delta);
        Err("Gemini 原生连接需要 Windows。".into())
    }
}

pub fn test_connection(cfg: &GeminiConfig) -> Result<String, String> {
    let start = std::time::Instant::now();
    let mut cfg = cfg.clone();
    cfg.system_prompt.clear();
    cfg.max_history_turns = 1;
    stream_chat(
        &cfg,
        &[AiChatMessage {
            role: "user".into(),
            content: "Reply OK".into(),
            ..Default::default()
        }],
        Arc::new(AtomicBool::new(false)),
        |_| {},
    )?;
    Ok(format!(
        "{} 连接成功（{} 毫秒）",
        cfg.model.trim(),
        start.elapsed().as_millis()
    ))
}

#[cfg(windows)]
fn stream_request(
    cfg: &GeminiConfig,
    history: &[AiChatMessage],
    cancel: &AtomicBool,
    mut on_delta: impl FnMut(String),
) -> Result<String, String> {
    use serde_json::json;

    let api_key =
        crate::secrets::load_gemini_api_key().ok_or("请先在设置中保存 Gemini API 密钥。")?;
    let model = cfg.model.trim();
    let base_url = cfg.base_url.trim().trim_end_matches('/');
    if model.is_empty()
        || !model
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
        || base_url.contains(['?', '#'])
    {
        return Err("Gemini 模型名称或服务地址无效。".into());
    }
    let endpoint = format!("{base_url}/v1beta/models/{model}:streamGenerateContent?alt=sse");
    let limit = usize::from(cfg.max_history_turns) * 2;
    let contents: Vec<_> = history[history.len().saturating_sub(limit)..]
        .iter()
        .filter(|message| {
            matches!(message.role.as_str(), "user" | "model")
                && message.error.is_none()
                && !message.content.trim().is_empty()
        })
        .map(|message| json!({"role": message.role, "parts": [{"text": message.content}]}))
        .collect();
    if contents.is_empty() {
        return Err("没有可发送给 Gemini 的消息。".into());
    }
    let mut payload = json!({
        "contents": contents,
        "generationConfig": {"temperature": cfg.temperature},
    });
    if !cfg.system_prompt.trim().is_empty() {
        payload["systemInstruction"] = json!({"parts": [{"text": cfg.system_prompt}]});
    }
    let body = serde_json::to_vec(&payload).map_err(|_| "无法生成 Gemini 请求。")?;
    let mut buffer = Vec::new();
    let mut reply = String::new();
    let mut handle_line = |line: &[u8]| {
        let line = std::str::from_utf8(line).map_err(|_| "Gemini 响应包含无效的 UTF-8。")?;
        for delta in parse_sse_text_deltas(line) {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return Err("请求已取消".into());
            }
            if reply.len() + delta.len() > 8 * 1024 * 1024 {
                return Err("Gemini 回复超过大小限制。".into());
            }
            reply.push_str(&delta);
            on_delta(delta);
        }
        Ok(())
    };
    let status = crate::winhttp::post_https_stream(
        &endpoint,
        &[
            ("Content-Type", "application/json"),
            ("Accept", "text/event-stream"),
            ("x-goog-api-key", &api_key),
        ],
        &body,
        cancel,
        |chunk| read_sse_lines(&mut buffer, chunk, &mut handle_line),
    )?;
    if !(200..300).contains(&status) {
        return Err(format!("Gemini 服务返回 HTTP {status}。"));
    }
    if !buffer.is_empty() {
        handle_line(&buffer)?;
    }
    if reply.is_empty() {
        return Err("Gemini 未返回文本。".into());
    }
    Ok(reply)
}

#[cfg(any(windows, test))]
fn read_sse_lines(
    pending: &mut Vec<u8>,
    chunk: &[u8],
    mut on_line: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    for part in chunk.split_inclusive(|&byte| byte == b'\n') {
        if pending.len() + part.len() > 1024 * 1024 {
            return Err("Gemini 事件超过大小限制。".into());
        }
        pending.extend_from_slice(part);
        if part.ends_with(b"\n") {
            on_line(pending)?;
            pending.clear();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assembles_sse_lines_split_inside_a_utf8_character() {
        let mut pending = Vec::new();
        let line = "data: 你\r\n".as_bytes();
        let mut output = Vec::new();
        let mut collect = |line: &[u8]| {
            output.push(std::str::from_utf8(line).unwrap().to_owned());
            Ok(())
        };
        read_sse_lines(&mut pending, &line[..7], &mut collect).unwrap();
        read_sse_lines(&mut pending, &line[7..], &mut collect).unwrap();
        assert_eq!(output, ["data: 你\r\n"]);
        assert!(pending.is_empty());
    }

    #[test]
    fn extracts_text_from_all_candidates_and_parts() {
        let line = r#"data: {"candidates":[{"content":{"parts":[{"text":"你"},{"functionCall":{}},{"text":"好"}]}},{"content":{"parts":[{"text":"!"}]}}]}"#;
        assert_eq!(parse_sse_text_deltas(line), ["你", "好", "!"]);
        assert!(parse_sse_text_deltas("data: [DONE]").is_empty());
        assert!(parse_sse_text_deltas("event: message").is_empty());
    }
}

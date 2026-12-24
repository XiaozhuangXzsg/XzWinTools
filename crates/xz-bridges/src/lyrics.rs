use std::{
    fmt::Write as _,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::Duration,
};

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::Value;
use xz_core::{LyricLine, LyricWord, LyricsSnapshot, LyricsStatus, RuntimeSnapshot};

use crate::SharedRuntime;

const MAX_LYRIC_BYTES: usize = 512 * 1024;

fn timestamp_ms(tag: &str) -> Option<u64> {
    let (minutes, rest) = tag.split_once(':')?;
    let (seconds, fraction) = rest.split_once('.')?;
    if minutes.is_empty()
        || seconds.len() != 2
        || !matches!(fraction.len(), 2 | 3)
        || ![minutes, seconds, fraction]
            .iter()
            .all(|s| s.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let seconds: u64 = seconds.parse().ok()?;
    if seconds >= 60 {
        return None;
    }
    let fraction_ms = fraction.parse::<u64>().ok()? * if fraction.len() == 2 { 10 } else { 1 };
    minutes
        .parse::<u64>()
        .ok()?
        .checked_mul(60_000)?
        .checked_add(seconds * 1000 + fraction_ms)
}

const TRANSLATION_CACHE_MARKER: &str = "\n---XZISLAND-TLYRIC---\n";
const YRC_CACHE_MARKER: &str = "---XZISLAND-YRC---\n";

fn parse_enhanced_lrc_words(text: &str, line_time_ms: u64) -> (String, Vec<LyricWord>) {
    if !text.contains('<') || !text.contains('>') {
        return (text.to_owned(), Vec::new());
    }
    let mut raw_tokens: Vec<(u64, String)> = Vec::new();
    let mut rest = text;
    let mut found_tag = false;
    while let Some(lt) = rest.find('<') {
        let prefix = &rest[..lt];
        let after_lt = &rest[lt + 1..];
        let Some(gt) = after_lt.find('>') else {
            break;
        };
        let tag = &after_lt[..gt];
        if let Some(ts) = timestamp_ms(tag) {
            if !prefix.is_empty() {
                if let Some(last) = raw_tokens.last_mut() {
                    last.1.push_str(prefix);
                } else {
                    raw_tokens.push((line_time_ms, prefix.to_owned()));
                }
            }
            found_tag = true;
            raw_tokens.push((ts, String::new()));
            rest = &after_lt[gt + 1..];
        } else {
            // Not a valid timestamp tag; keep literally and advance past '<'.
            if let Some(last) = raw_tokens.last_mut() {
                last.1.push_str(&rest[..lt + 1]);
            }
            rest = after_lt;
        }
    }
    if !found_tag {
        return (text.to_owned(), Vec::new());
    }
    if !rest.is_empty() {
        if let Some(last) = raw_tokens.last_mut() {
            last.1.push_str(rest);
        } else {
            raw_tokens.push((line_time_ms, rest.to_owned()));
        }
    }
    raw_tokens.retain(|(_, w)| !w.is_empty());
    if raw_tokens.is_empty() {
        return (String::new(), Vec::new());
    }
    let mut words = Vec::with_capacity(raw_tokens.len());
    let mut plain = String::new();
    for i in 0..raw_tokens.len() {
        let (start_ms, ref wtext) = raw_tokens[i];
        let duration_ms = raw_tokens
            .get(i + 1)
            .map(|(next_start, _)| next_start.saturating_sub(start_ms).clamp(80, 4000))
            .unwrap_or(420);
        plain.push_str(wtext);
        words.push(LyricWord {
            start_ms,
            duration_ms,
            text: wtext.clone(),
        });
    }
    let trimmed = plain.trim().to_owned();
    if trimmed.is_empty() {
        (String::new(), Vec::new())
    } else {
        (trimmed, words)
    }
}

/// Parses NetEase native word-by-word YRC format:
/// `[lineStartMs,lineDurMs](wordStartMs,wordDurMs,0)word...`
pub fn parse_yrc(raw: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    for row in raw.trim_start_matches('\u{feff}').lines() {
        let trimmed = row.trim();
        if !trimmed.starts_with('[') {
            continue;
        }
        let Some((header, body)) = trimmed.strip_prefix('[').and_then(|s| s.split_once(']')) else {
            continue;
        };
        let Some((line_start_s, line_dur_s)) = header.split_once(',') else {
            continue;
        };
        let Ok(line_start_ms) = line_start_s.trim().parse::<u64>() else {
            continue;
        };
        let line_dur_ms = line_dur_s.trim().parse::<u64>().unwrap_or(0);
        let mut words = Vec::new();
        let mut rest = body;
        while let Some(open) = rest.find('(') {
            let after_open = &rest[open + 1..];
            let Some(close) = after_open.find(')') else {
                break;
            };
            let meta = &after_open[..close];
            let mut parts = meta.split(',');
            let start_ok = parts.next().and_then(|s| s.trim().parse::<u64>().ok());
            let dur_ok = parts.next().and_then(|s| s.trim().parse::<u64>().ok());
            let after_close = &after_open[close + 1..];
            if let (Some(w_start), Some(w_dur)) = (start_ok, dur_ok) {
                // Find the next valid `(digits,digits` token so parentheses inside lyrics are preserved.
                let next_token = find_next_yrc_word_start(after_close);
                let (word_slice, remaining) = match next_token {
                    Some(idx) => (&after_close[..idx], &after_close[idx..]),
                    None => (after_close, ""),
                };
                if !word_slice.is_empty() {
                    words.push(LyricWord {
                        start_ms: w_start,
                        duration_ms: w_dur,
                        text: word_slice.to_owned(),
                    });
                }
                rest = remaining;
            } else {
                rest = after_close;
            }
        }
        if words.is_empty() {
            continue;
        }
        let text: String = words.iter().map(|w| w.text.as_str()).collect();
        let trimmed_text = text.trim();
        if trimmed_text.is_empty() {
            continue;
        }
        // Trim leading/trailing whitespace-only words while preserving interior spaces.
        while words.first().is_some_and(|w| w.text.trim().is_empty()) {
            words.remove(0);
        }
        while words.last().is_some_and(|w| w.text.trim().is_empty()) {
            words.pop();
        }
        if let Some(first) = words.first_mut() {
            let lead = first.text.trim_start();
            if lead.len() != first.text.len() {
                first.text = lead.to_owned();
            }
        }
        if let Some(last) = words.last_mut() {
            let tail = last.text.trim_end();
            if tail.len() != last.text.len() {
                last.text = tail.to_owned();
            }
        }
        if words.is_empty() {
            continue;
        }
        // Guard against missing duration on final word when line duration is provided,
        // then clamp all remaining zero/tiny word durations to a 60ms floor.
        if line_dur_ms > 0 {
            if let Some(last) = words.last_mut() {
                if last.duration_ms == 0 {
                    last.duration_ms = line_start_ms
                        .saturating_add(line_dur_ms)
                        .saturating_sub(last.start_ms)
                        .max(120);
                }
            }
        }
        for w in &mut words {
            if w.duration_ms < 60 {
                w.duration_ms = 60;
            }
        }
        let reconstructed: String = words.iter().map(|w| w.text.as_str()).collect();
        lines.push(LyricLine {
            time_ms: line_start_ms,
            text: reconstructed,
            translation: None,
            words,
        });
    }
    lines.sort_by_key(|l| l.time_ms);
    lines
}

fn find_next_yrc_word_start(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'(' {
            if let Some(rel_close) = s[i + 1..].find(')') {
                let inner = &s[i + 1..i + 1 + rel_close];
                let mut parts = inner.split(',');
                let p0 = parts
                    .next()
                    .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
                let p1 = parts
                    .next()
                    .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
                if p0 && p1 {
                    return Some(i);
                }
            }
        }
        i += 1;
    }
    None
}

fn has_japanese_kana(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c as u32, 0x3040..=0x309F | 0x30A0..=0x30FF | 0x31F0..=0x31FF))
}

fn has_cjk_ideograph(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF))
}

fn parse_lrc_raw(raw: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    let mut offset = 0_i64;
    for row in raw.trim_start_matches('\u{feff}').lines() {
        let mut text = row.trim();
        let mut times = Vec::new();
        while let Some((tag, rest)) = text.strip_prefix('[').and_then(|s| s.split_once(']')) {
            if let Some(time) = timestamp_ms(tag) {
                times.push(time);
            } else if !times.is_empty() {
                break;
            } else if let Some((name, value)) = tag.split_once(':') {
                if name.trim().eq_ignore_ascii_case("offset") {
                    if let Ok(value) = value.trim().parse() {
                        offset = value;
                    }
                }
            }
            text = rest.trim_start();
        }
        if !text.is_empty() {
            let first_time = times.first().copied().unwrap_or(0);
            let (plain_text, base_words) = parse_enhanced_lrc_words(text, first_time);
            if !plain_text.is_empty() {
                lines.extend(times.into_iter().map(|time_ms| {
                    let delta = time_ms as i64 - first_time as i64;
                    let words = if base_words.is_empty() {
                        Vec::new()
                    } else {
                        base_words
                            .iter()
                            .map(|w| LyricWord {
                                start_ms: w.start_ms.saturating_add_signed(delta),
                                duration_ms: w.duration_ms,
                                text: w.text.clone(),
                            })
                            .collect()
                    };
                    LyricLine {
                        time_ms,
                        text: plain_text.clone(),
                        translation: None,
                        words,
                    }
                }));
            }
        }
    }
    // LRC offsets adjust the clock used to select a lyric, so +ms displays it earlier.
    for line in &mut lines {
        line.time_ms = if offset < 0 {
            line.time_ms.saturating_add(offset.unsigned_abs())
        } else {
            line.time_ms.saturating_sub(offset as u64)
        };
        for word in &mut line.words {
            word.start_ms = if offset < 0 {
                word.start_ms.saturating_add(offset.unsigned_abs())
            } else {
                word.start_ms.saturating_sub(offset as u64)
            };
        }
    }
    lines.sort_by_key(|line| line.time_ms);
    lines
}

fn merge_translations(lines: &mut [LyricLine], tlyric: &str) {
    let trans = parse_lrc_raw(tlyric);
    if trans.is_empty() || lines.is_empty() {
        return;
    }
    for line in lines.iter_mut() {
        if let Some(best) = trans
            .iter()
            .filter(|t| t.time_ms.abs_diff(line.time_ms) <= 320)
            .min_by_key(|t| t.time_ms.abs_diff(line.time_ms))
        {
            if !best.text.is_empty() && best.text != line.text {
                line.translation = Some(best.text.clone());
            }
        }
    }
}

pub fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    let trimmed_bom = raw.trim_start_matches('\u{feff}');
    if let Some(yrc_body) = trimmed_bom.strip_prefix(YRC_CACHE_MARKER) {
        if let Some((yrc, trans)) = yrc_body.split_once(TRANSLATION_CACHE_MARKER) {
            let mut lines = parse_yrc(yrc);
            merge_translations(&mut lines, trans);
            lines
        } else {
            parse_yrc(yrc_body)
        }
    } else if let Some((orig, trans)) = trimmed_bom.split_once(TRANSLATION_CACHE_MARKER) {
        let mut lines = parse_lrc_raw(orig);
        merge_translations(&mut lines, trans);
        lines
    } else {
        parse_lrc_raw(trimmed_bom)
    }
}

/// Normalizes Traditional Chinese characters in Mandarin and Cantonese lyrics.
pub fn to_simplified_chinese(input: &str) -> String {
    let mut previous = '\0';
    input
        .char_indices()
        .map(|(index, c)| {
            let next = || input[index + c.len_utf8()..].chars().next().unwrap_or('\0');
            let simplified = match c {
                '乾' if !matches!(next(), '坤' | '隆' | '卦' | '元' | '道') => '干',
                '瞭' if !matches!(next(), '望' | '哨') => '了',
                '藉' if matches!(next(), '口' | '故' | '機' | '机' | '由')
                    || matches!(previous, '憑' | '凭' | '仰') =>
                {
                    '借'
                }
                '徵' if previous != '角' && !matches!(next(), '羽' | '音' | '調' | '调') => {
                    '征'
                }
                '著' if !matches!(
                    next(),
                    '作' | '名' | '述' | '書' | '书' | '稱' | '称' | '錄' | '录'
                ) && !matches!(
                    previous,
                    '顯' | '显'
                        | '卓'
                        | '土'
                        | '名'
                        | '原'
                        | '譯'
                        | '译'
                        | '編'
                        | '编'
                        | '專'
                        | '专'
                        | '巨'
                ) =>
                {
                    '着'
                }
                _ => TRADITIONAL_PAIRS
                    .binary_search_by_key(&c, |&(traditional, _)| traditional)
                    .map_or(c, |index| TRADITIONAL_PAIRS[index].1),
            };
            previous = c;
            simplified
        })
        .collect()
}

/// Finds the last line at or before the position in timestamp order.
pub fn active_lyric_index(lines: &[LyricLine], position_ms: u64) -> Option<usize> {
    lines
        .partition_point(|line| line.time_ms <= position_ms)
        .checked_sub(1)
}

pub fn track_key(title: &str, artist: &str) -> String {
    let title = title.trim();
    if title.is_empty() {
        String::new()
    } else {
        format!("{title} - {}", artist.trim())
    }
}

fn cache_filename(key: &str) -> String {
    // Stable FNV-1a keeps the full key in the filename's identity across runs.
    let hash = key.bytes().fold(0xcbf29ce484222325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    });
    let stem: String = key
        .chars()
        .take(48)
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("track-{stem}-{hash:016x}.lrc")
}

fn cache_dir() -> PathBuf {
    xz_core::lyrics_dir()
}

fn read_cache(path: &Path, track: &Track) -> Vec<LyricLine> {
    let mut raw = String::new();
    File::open(path)
        .and_then(|file| {
            file.take(MAX_LYRIC_BYTES as u64 + 1)
                .read_to_string(&mut raw)
        })
        .ok()
        .filter(|size| *size <= MAX_LYRIC_BYTES)
        .map_or_else(Vec::new, |_| track.display_lyrics(parse_lrc(&raw)))
}

fn save_cache(path: &Path, lrc: &str) {
    let _ = xz_core::atomic_write_bytes(path, lrc.as_bytes());
}

#[derive(PartialEq, Eq)]
struct Track {
    title: String,
    artist: String,
    album: String,
    online: bool,
    simplified: bool,
}

impl Track {
    fn current(s: &RuntimeSnapshot) -> Self {
        let (title, artist) =
            xz_core::clean_media_metadata(&s.media.title, &s.media.artist, &s.media.source_app);
        Self {
            title,
            artist,
            album: s.media.album.trim().to_owned(),
            online: s.config.personalization.enable_online_lyrics,
            simplified: s.config.personalization.force_simplified_chinese_lyrics,
        }
    }

    fn matches(&self, s: &RuntimeSnapshot) -> bool {
        *self == Self::current(s)
    }

    fn display_lyrics(&self, mut lines: Vec<LyricLine>) -> Vec<LyricLine> {
        // Keep raw lyric timestamps unshifted (`applied_offset_ms = 0`) so runtime
        // `RuntimeSnapshot::lyric_position_ms()` applies `lyric_offset_ms` instantaneously with
        // zero disk/network reload and zero 0ms clamping of opening word timings.
        // Protect Japanese kanji when the song contains hiragana/katakana.
        let song_is_japanese = lines.iter().any(|l| has_japanese_kana(&l.text));
        for line in &mut lines {
            if self.simplified {
                if !song_is_japanese
                    && !has_japanese_kana(&line.text)
                    && has_cjk_ideograph(&line.text)
                {
                    line.text = to_simplified_chinese(&line.text);
                    for word in &mut line.words {
                        if !has_japanese_kana(&word.text) && has_cjk_ideograph(&word.text) {
                            word.text = to_simplified_chinese(&word.text);
                        }
                    }
                }
                if let Some(t) = &mut line.translation {
                    if !has_japanese_kana(t) && has_cjk_ideograph(t) {
                        *t = to_simplified_chinese(t);
                    }
                }
            }
        }
        lines
    }

    fn request_path(&self) -> String {
        format!(
            "/api/get?track_name={}&artist_name={}&album_name={}",
            url_encode(&self.title),
            url_encode(&self.artist),
            url_encode(&self.album)
        )
    }
}

fn url_encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(b));
        } else {
            let _ = write!(encoded, "%{b:02X}");
        }
    }
    encoded
}

type LyricResponse = (LyricsStatus, Vec<LyricLine>, Option<String>);

fn decode_response(body: &[u8]) -> LyricResponse {
    if let Ok(record) = serde_json::from_slice::<Value>(body) {
        if record["instrumental"].as_bool() == Some(true) {
            return (LyricsStatus::Instrumental, Vec::new(), None);
        }
        if let Some(synced) = record["syncedLyrics"].as_str().and_then(synced_lyrics) {
            return synced;
        }
        // Plain lyrics have no playback timestamps.
    }
    (LyricsStatus::Unavailable, Vec::new(), None)
}

fn synced_lyrics(lrc: &str) -> Option<LyricResponse> {
    synced_lyrics_with_translation(lrc, None)
}

fn synced_lyrics_with_translation(lrc: &str, tlyric: Option<&str>) -> Option<LyricResponse> {
    let mut lines = parse_lrc_raw(lrc);
    if lines.is_empty() {
        return None;
    }
    let clean_tlyric = tlyric.map(str::trim).filter(|t| !t.is_empty());
    if let Some(t) = clean_tlyric {
        merge_translations(&mut lines, t);
    }
    let cache = match clean_tlyric {
        Some(t) => format!("{lrc}{TRANSLATION_CACHE_MARKER}{t}"),
        None => lrc.to_owned(),
    };
    Some((LyricsStatus::Synced, lines, Some(cache)))
}

fn request_json(
    get: &mut impl FnMut(&str, &str, &str) -> Option<Vec<u8>>,
    host: &str,
    path: &str,
    headers: &str,
) -> Option<Value> {
    serde_json::from_slice(&get(host, path, headers)?).ok()
}

fn strip_title_noise(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut depth_paren = 0u32;
    let mut depth_bracket = 0u32;
    for c in text.chars() {
        match c {
            '(' | '（' => depth_paren += 1,
            ')' | '）' => depth_paren = depth_paren.saturating_sub(1),
            '[' | '【' => depth_bracket += 1,
            ']' | '】' => depth_bracket = depth_bracket.saturating_sub(1),
            _ if depth_paren == 0 && depth_bracket == 0 => out.push(c),
            _ => {}
        }
    }
    let trimmed = out.trim();
    for sep in [" - ", " — ", " / "] {
        if let Some((head, tail)) = trimmed.split_once(sep) {
            let tail_low = tail.to_ascii_lowercase();
            if tail_low.contains("single")
                || tail_low.contains("remaster")
                || tail_low.contains("live")
                || tail_low.contains("ver")
                || tail_low.contains("tv")
                || tail_low.contains("feat")
                || tail_low.contains("topic")
                || tail_low.contains("official")
            {
                return head.trim().to_owned();
            }
        }
    }
    if trimmed.is_empty() {
        text.trim().to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn normalize_search_name(text: &str) -> String {
    let source = if has_japanese_kana(text) {
        text.to_owned()
    } else {
        to_simplified_chinese(text)
    };
    source
        .chars()
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn artist_tokens(raw: &str) -> Vec<String> {
    let cleaned = raw
        .trim()
        .strip_suffix(" - Topic")
        .or_else(|| raw.trim().strip_suffix(" - topic"))
        .unwrap_or(raw.trim());
    std::iter::once(cleaned)
        .chain(cleaned.split([',', '，', '、', '/', '&', ';', '×']))
        .map(normalize_search_name)
        .filter(|name| !name.is_empty())
        .collect()
}

fn match_song<'a>(
    songs: &'a Value,
    track: &Track,
    title_field: &str,
    artists_field: &str,
) -> Option<&'a Value> {
    let title_full = normalize_search_name(&track.title);
    let title_clean = normalize_search_name(&strip_title_noise(&track.title));
    if title_full.is_empty() && title_clean.is_empty() {
        return None;
    }
    let artists = artist_tokens(&track.artist);
    songs
        .as_array()?
        .iter()
        .filter_map(|song| {
            let raw_name = song[title_field].as_str()?;
            let cand_full = normalize_search_name(raw_name);
            let cand_clean = normalize_search_name(&strip_title_noise(raw_name));
            let title_score = if cand_full == title_full {
                100
            } else if !title_clean.is_empty() && cand_clean == title_clean {
                92
            } else if !title_clean.is_empty()
                && (cand_full.contains(&title_clean) || title_full.contains(&cand_clean))
            {
                75
            } else {
                return None;
            };
            let artist_score = if artists.is_empty() {
                30
            } else {
                let singer_names: Vec<String> = song[artists_field]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s["name"].as_str())
                    .map(normalize_search_name)
                    .filter(|n| !n.is_empty())
                    .collect();
                if singer_names.iter().any(|s| artists.contains(s)) {
                    50
                } else if singer_names.iter().any(|s| {
                    artists
                        .iter()
                        .any(|a| (a.len() >= 2 && s.contains(a)) || (s.len() >= 2 && a.contains(s)))
                }) {
                    35
                } else {
                    // Reject covers with mismatched artist names.
                    return None;
                }
            };
            Some((title_score + artist_score, song))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, song)| song)
}

fn synced_yrc_with_translation(yrc: &str, tlyric: Option<&str>) -> Option<LyricResponse> {
    let mut lines = parse_yrc(yrc);
    if lines.is_empty() {
        return None;
    }
    let clean_tlyric = tlyric.map(str::trim).filter(|t| !t.is_empty());
    if let Some(t) = clean_tlyric {
        merge_translations(&mut lines, t);
    }
    let cache = match clean_tlyric {
        Some(t) => format!("{YRC_CACHE_MARKER}{yrc}{TRANSLATION_CACHE_MARKER}{t}"),
        None => format!("{YRC_CACHE_MARKER}{yrc}"),
    };
    Some((LyricsStatus::Synced, lines, Some(cache)))
}

fn fetch_netease(
    track: &Track,
    query: &str,
    get: &mut impl FnMut(&str, &str, &str) -> Option<Vec<u8>>,
) -> Option<LyricResponse> {
    let host = "music.163.com";
    let results = request_json(
        get,
        host,
        &format!("/api/search/get/web?s={query}&type=1&limit=10"),
        "",
    )?;
    let song = match_song(&results["result"]["songs"], track, "name", "artists")?;
    let id = song["id"].as_u64()?;
    let lyric = request_json(
        get,
        host,
        &format!("/api/song/lyric?id={id}&lv=1&tv=1&yv=1"),
        "",
    )?;
    let tlyric = lyric["tlyric"]["lyric"].as_str();
    if let Some(yrc) = lyric["yrc"]["lyric"]
        .as_str()
        .filter(|raw| !raw.trim().is_empty())
    {
        if let Some(resp) = synced_yrc_with_translation(yrc, tlyric) {
            return Some(resp);
        }
    }
    synced_lyrics_with_translation(lyric["lrc"]["lyric"].as_str()?, tlyric)
}

fn fetch_qq_music(
    track: &Track,
    query: &str,
    get: &mut impl FnMut(&str, &str, &str) -> Option<Vec<u8>>,
) -> Option<LyricResponse> {
    let host = "c.y.qq.com";
    let headers = "Referer: https://y.qq.com/\r\n";
    let results = request_json(
        get,
        host,
        &format!("/soso/fcgi-bin/search_cp?format=json&w={query}&n=10&p=1&new_json=1&ct=24"),
        headers,
    )?;
    let song = match_song(
        &results["data"]["song"]["list"],
        track,
        "songname",
        "singer",
    )?;
    let mid = song["songmid"].as_str()?;
    if mid.is_empty() || mid.len() > 32 || !mid.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return None;
    }
    let item = request_json(
        get,
        host,
        &format!("/lyric/fcgi-bin/fcg_query_lyric_new.fcg?format=json&songmid={mid}"),
        headers,
    )?;
    let lrc = String::from_utf8(STANDARD.decode(item["lyric"].as_str()?).ok()?).ok()?;
    let trans = item["trans"]
        .as_str()
        .and_then(|raw| STANDARD.decode(raw).ok())
        .and_then(|bytes| String::from_utf8(bytes).ok());
    synced_lyrics_with_translation(&lrc, trans.as_deref())
}

fn fetch_lrclib(
    track: &Track,
    get: &mut impl FnMut(&str, &str, &str) -> Option<Vec<u8>>,
) -> Option<LyricResponse> {
    // 1. Exact lookup first (fast when album matches).
    if let Some(body) = get("lrclib.net", &track.request_path(), "") {
        let resp = decode_response(&body);
        if resp.0 != LyricsStatus::Unavailable {
            return Some(resp);
        }
    }
    // 2. Multilingual fuzzy search fallback via `/api/search` (fixes EN/JP/KR tracks when album differs or has suffixes).
    let clean_title = strip_title_noise(&track.title);
    let clean_artist = track
        .artist
        .trim()
        .strip_suffix(" - Topic")
        .unwrap_or(track.artist.trim());
    let search_q = format!("{clean_title} {clean_artist}");
    let path = format!("/api/search?q={}", url_encode(search_q.trim()));
    let body = get("lrclib.net", &path, "")?;
    let records = serde_json::from_slice::<Value>(&body).ok()?;
    let title_norm = normalize_search_name(&clean_title);
    let artists = artist_tokens(clean_artist);
    let best = records
        .as_array()?
        .iter()
        .filter_map(|rec| {
            let synced = rec["syncedLyrics"].as_str()?;
            if synced.trim().is_empty() {
                return None;
            }
            let name = normalize_search_name(rec["trackName"].as_str().unwrap_or_default());
            let artist = normalize_search_name(rec["artistName"].as_str().unwrap_or_default());
            let mut score = 0i32;
            if name == title_norm {
                score += 100;
            } else if !title_norm.is_empty()
                && (name.contains(&title_norm) || title_norm.contains(&name))
            {
                score += 75;
            } else {
                return None;
            }
            if !artists.is_empty() {
                if artists.iter().any(|a| a == &artist) {
                    score += 50;
                } else if artists.iter().any(|a| {
                    (a.len() >= 2 && artist.contains(a))
                        || (artist.len() >= 2 && a.contains(&artist))
                }) {
                    score += 30;
                }
            }
            Some((score, synced))
        })
        .max_by_key(|(s, _)| *s)?;
    synced_lyrics(best.1)
}

fn fetch_online(
    track: &Track,
    mut get: impl FnMut(&str, &str, &str) -> Option<Vec<u8>>,
) -> LyricResponse {
    let clean_title = strip_title_noise(&track.title);
    let raw_query = format!("{clean_title} {}", track.artist.trim());
    let query_text = if has_japanese_kana(&raw_query) {
        raw_query.trim().to_owned()
    } else {
        to_simplified_chinese(raw_query.trim())
    };
    let query = url_encode(&query_text);
    let (status, lines, lrc) = fetch_netease(track, &query, &mut get)
        .or_else(|| fetch_qq_music(track, &query, &mut get))
        .or_else(|| fetch_lrclib(track, &mut get))
        .unwrap_or((LyricsStatus::Unavailable, Vec::new(), None));
    (status, track.display_lyrics(lines), lrc)
}

pub fn start_lyrics_worker(runtime: SharedRuntime) {
    let runtime = Arc::downgrade(&runtime);
    thread::spawn(move || {
        let dir = cache_dir();
        let publish = |track: &Track, key: &str, status, lines| {
            if let Some(runtime) = runtime.upgrade() {
                if let Ok(mut snapshot) = runtime.lock() {
                    if track.matches(&snapshot) {
                        snapshot.lyrics = LyricsSnapshot {
                            track_key: key.to_owned(),
                            status,
                            lines,
                            applied_offset_ms: 0,
                        };
                        return true;
                    }
                }
            }
            false
        };
        let mut previous: Option<Track> = None;
        let mut retry_unavailable_at: Option<std::time::Instant> = None;
        loop {
            thread::sleep(Duration::from_millis(350));
            let Some(shared) = runtime.upgrade() else {
                break;
            };
            let (track, legacy_key) = {
                let Ok(snapshot) = shared.lock() else {
                    break;
                };
                let retry_due =
                    retry_unavailable_at.is_some_and(|at| std::time::Instant::now() >= at);
                if !retry_due
                    && previous
                        .as_ref()
                        .is_some_and(|track| track.matches(&snapshot))
                {
                    continue;
                }
                (
                    Track::current(&snapshot),
                    track_key(&snapshot.media.title, &snapshot.media.artist),
                )
            };
            drop(shared);
            retry_unavailable_at = None;
            let key = track_key(&track.title, &track.artist);
            if key.is_empty() {
                publish(&track, &key, LyricsStatus::Idle, Vec::new());
            } else {
                let path = dir.join(cache_filename(&key));
                let mut lines = read_cache(&path, &track);
                if lines.is_empty() && legacy_key != key && !legacy_key.is_empty() {
                    lines = read_cache(&dir.join(cache_filename(&legacy_key)), &track);
                }
                if !lines.is_empty() {
                    publish(&track, &key, LyricsStatus::Synced, lines);
                } else if track.online && publish(&track, &key, LyricsStatus::Loading, Vec::new()) {
                    let (status, lines, lrc) = fetch_online(&track, |host, path, headers| {
                        let current = {
                            let shared = runtime.upgrade()?;
                            let snapshot = shared.lock().ok()?;
                            track.matches(&snapshot)
                        };
                        if current {
                            get(host, path, headers)
                        } else {
                            None
                        }
                    });
                    if let Some(lrc) = lrc {
                        save_cache(&path, &lrc);
                    }
                    if status == LyricsStatus::Unavailable {
                        retry_unavailable_at =
                            Some(std::time::Instant::now() + Duration::from_secs(45));
                    }
                    publish(&track, &key, status, lines);
                } else {
                    publish(&track, &key, LyricsStatus::Unavailable, Vec::new());
                }
            }
            previous = Some(track);
        }
    });
}

#[cfg(not(windows))]
fn get(_: &str, _: &str, _: &str) -> Option<Vec<u8>> {
    None
}

#[cfg(windows)]
fn get(host: &str, path: &str, headers: &str) -> Option<Vec<u8>> {
    use windows::core::{w, PCWSTR};

    let host: Vec<_> = host.encode_utf16().chain([0]).collect();
    let (status, body) = crate::winhttp::get(
        PCWSTR(host.as_ptr()),
        path,
        w!("XzIsland/4.0"),
        headers,
        4000,
        Duration::from_secs(16),
        MAX_LYRIC_BYTES,
    )?;
    (status == 200).then_some(body)
}

// Character associations from levels one and two of the State Council's 2013
// General Standard Chinese Character Table, appendix 1, with common lyric forms.
// https://www.moe.gov.cn/jyb_xwfb/moe_2082/siju/yywzxxgls/ztzl_yywzgfbz/201306/t20130601_186002.html
#[rustfmt::skip]
const TRADITIONAL_PAIRS: &[(char, char)] = &[
    ('㥮', '㤘'), ('㩳', '㧐'), ('䴉', '鹮'), ('亂', '乱'), ('亞', '亚'), ('來', '来'), ('侖', '仑'),
    ('係', '系'), ('俠', '侠'), ('倀', '伥'), ('倆', '俩'), ('倉', '仓'), ('個', '个'), ('們', '们'),
    ('倫', '伦'), ('偉', '伟'), ('側', '侧'), ('偵', '侦'), ('偸', '偷'), ('偽', '伪'), ('傖', '伧'),
    ('傘', '伞'), ('備', '备'), ('傢', '家'), ('傭', '佣'), ('傳', '传'), ('傴', '伛'), ('債', '债'),
    ('傷', '伤'), ('傾', '倾'), ('僂', '偻'), ('僅', '仅'), ('僉', '佥'), ('僊', '仙'), ('僑', '侨'),
    ('僕', '仆'), ('僞', '伪'), ('僥', '侥'), ('僨', '偾'), ('價', '价'), ('儀', '仪'), ('儂', '侬'),
    ('億', '亿'), ('儈', '侩'), ('儉', '俭'), ('儐', '傧'), ('儔', '俦'), ('儕', '侪'), ('儘', '尽'),
    ('償', '偿'), ('優', '优'), ('儲', '储'), ('儷', '俪'), ('儺', '傩'), ('儻', '傥'), ('儼', '俨'),
    ('兎', '兔'), ('兒', '儿'), ('兩', '两'), ('冊', '册'), ('凍', '冻'), ('凱', '凯'), ('剄', '刭'),
    ('則', '则'), ('剛', '刚'), ('剮', '剐'), ('剴', '剀'), ('創', '创'), ('劃', '划'), ('劇', '剧'),
    ('劉', '刘'), ('劊', '刽'), ('劌', '刿'), ('劍', '剑'), ('劑', '剂'), ('勁', '劲'), ('動', '动'),
    ('務', '务'), ('勛', '勋'), ('勝', '胜'), ('勞', '劳'), ('勢', '势'), ('勱', '劢'), ('勵', '励'),
    ('勸', '劝'), ('匭', '匦'), ('匯', '汇'), ('匱', '匮'), ('區', '区'), ('協', '协'), ('卻', '却'),
    ('厙', '厍'), ('厠', '厕'), ('厭', '厌'), ('厲', '厉'), ('參', '参'), ('叢', '丛'), ('員', '员'),
    ('唄', '呗'), ('問', '问'), ('啓', '启'), ('啞', '哑'), ('喪', '丧'), ('喫', '吃'), ('喬', '乔'),
    ('單', '单'), ('喲', '哟'), ('嗆', '呛'), ('嗇', '啬'), ('嗎', '吗'), ('嗚', '呜'), ('嗩', '唢'),
    ('嗶', '哔'), ('嘆', '叹'), ('嘍', '喽'), ('嘔', '呕'), ('嘖', '啧'), ('嘗', '尝'), ('嘜', '唛'),
    ('嘩', '哗'), ('嘮', '唠'), ('嘯', '啸'), ('嘰', '叽'), ('嘵', '哓'), ('嘸', '呒'), ('噁', '恶'),
    ('噝', '咝'), ('噥', '哝'), ('噦', '哕'), ('噯', '嗳'), ('噲', '哙'), ('噴', '喷'), ('噸', '吨'),
    ('噹', '当'), ('嚀', '咛'), ('嚇', '吓'), ('嚐', '尝'), ('嚕', '噜'), ('嚙', '啮'), ('嚦', '呖'),
    ('嚨', '咙'), ('嚮', '向'), ('嚳', '喾'), ('嚴', '严'), ('嚶', '嘤'), ('囀', '啭'), ('囁', '嗫'),
    ('囂', '嚣'), ('囈', '呓'), ('囉', '啰'), ('囌', '苏'), ('囑', '嘱'), ('囬', '回'), ('圇', '囵'),
    ('國', '国'), ('圍', '围'), ('園', '园'), ('圓', '圆'), ('圖', '图'), ('團', '团'), ('垻', '坝'),
    ('埡', '垭'), ('執', '执'), ('堅', '坚'), ('堊', '垩'), ('堝', '埚'), ('堯', '尧'), ('報', '报'),
    ('場', '场'), ('塊', '块'), ('塋', '茔'), ('塒', '埘'), ('塗', '涂'), ('塢', '坞'), ('塤', '埙'),
    ('塵', '尘'), ('塹', '堑'), ('墊', '垫'), ('墜', '坠'), ('墮', '堕'), ('墳', '坟'), ('墻', '墙'),
    ('墾', '垦'), ('壇', '坛'), ('壋', '垱'), ('壓', '压'), ('壘', '垒'), ('壙', '圹'), ('壚', '垆'),
    ('壞', '坏'), ('壟', '垄'), ('壠', '垄'), ('壩', '坝'), ('壪', '塆'), ('壯', '壮'), ('壺', '壶'),
    ('壻', '婿'), ('壽', '寿'), ('夢', '梦'), ('夥', '伙'), ('夾', '夹'), ('奩', '奁'), ('奪', '夺'),
    ('奬', '奖'), ('奮', '奋'), ('妝', '妆'), ('妳', '你'), ('婁', '娄'), ('婦', '妇'), ('婭', '娅'),
    ('媧', '娲'), ('媽', '妈'), ('嫗', '妪'), ('嫵', '妩'), ('嫺', '娴'), ('嫻', '娴'), ('嬀', '妫'),
    ('嬃', '媭'), ('嬈', '娆'), ('嬋', '婵'), ('嬌', '娇'), ('嬙', '嫱'), ('嬡', '嫒'), ('嬪', '嫔'),
    ('嬰', '婴'), ('嬸', '婶'), ('孌', '娈'), ('孫', '孙'), ('學', '学'), ('孿', '孪'), ('寢', '寝'),
    ('實', '实'), ('寧', '宁'), ('審', '审'), ('寫', '写'), ('寬', '宽'), ('寵', '宠'), ('寶', '宝'),
    ('將', '将'), ('專', '专'), ('尋', '寻'), ('對', '对'), ('導', '导'), ('尷', '尴'), ('屢', '屡'),
    ('層', '层'), ('屨', '屦'), ('屬', '属'), ('岡', '冈'), ('峩', '峨'), ('峯', '峰'), ('峴', '岘'),
    ('島', '岛'), ('峽', '峡'), ('崍', '崃'), ('崗', '岗'), ('嵐', '岚'), ('嶁', '嵝'), ('嶄', '崭'),
    ('嶇', '岖'), ('嶗', '崂'), ('嶠', '峤'), ('嶢', '峣'), ('嶧', '峄'), ('嶸', '嵘'), ('嶺', '岭'),
    ('嶼', '屿'), ('巋', '岿'), ('巒', '峦'), ('巔', '巅'), ('巰', '巯'), ('帥', '帅'), ('師', '师'),
    ('帳', '帐'), ('帶', '带'), ('幀', '帧'), ('幃', '帏'), ('幗', '帼'), ('幘', '帻'), ('幟', '帜'),
    ('幣', '币'), ('幫', '帮'), ('幹', '干'), ('幾', '几'), ('庫', '库'), ('廟', '庙'), ('廠', '厂'),
    ('廡', '庑'), ('廢', '废'), ('廣', '广'), ('廬', '庐'), ('廳', '厅'), ('弔', '吊'), ('張', '张'),
    ('彆', '别'), ('彈', '弹'), ('彌', '弥'), ('彎', '弯'), ('彙', '汇'), ('後', '后'), ('徑', '径'),
    ('從', '从'), ('徠', '徕'), ('復', '复'), ('徹', '彻'), ('悵', '怅'), ('悶', '闷'), ('惡', '恶'),
    ('惱', '恼'), ('惲', '恽'), ('惻', '恻'), ('愛', '爱'), ('愜', '惬'), ('愴', '怆'), ('愷', '恺'),
    ('愾', '忾'), ('態', '态'), ('慘', '惨'), ('慚', '惭'), ('慟', '恸'), ('慣', '惯'), ('慤', '悫'),
    ('慪', '怄'), ('慫', '怂'), ('慮', '虑'), ('慳', '悭'), ('慶', '庆'), ('慾', '欲'), ('憂', '忧'),
    ('憊', '惫'), ('憐', '怜'), ('憑', '凭'), ('憒', '愦'), ('憚', '惮'), ('憤', '愤'), ('憫', '悯'),
    ('憮', '怃'), ('憲', '宪'), ('憶', '忆'), ('懇', '恳'), ('應', '应'), ('懌', '怿'), ('懞', '蒙'),
    ('懟', '怼'), ('懣', '懑'), ('懨', '恹'), ('懲', '惩'), ('懶', '懒'), ('懷', '怀'), ('懸', '悬'),
    ('懺', '忏'), ('懼', '惧'), ('懾', '慑'), ('戀', '恋'), ('戇', '戆'), ('戧', '戗'), ('戰', '战'),
    ('戲', '戏'), ('挾', '挟'), ('捨', '舍'), ('捫', '扪'), ('捱', '挨'), ('捲', '卷'), ('掃', '扫'),
    ('掄', '抡'), ('掛', '挂'), ('揀', '拣'), ('揚', '扬'), ('揮', '挥'), ('損', '损'), ('搗', '捣'),
    ('搶', '抢'), ('搾', '榨'), ('摑', '掴'), ('摜', '掼'), ('摟', '搂'), ('摯', '挚'), ('摳', '抠'),
    ('摶', '抟'), ('摺', '折'), ('摻', '掺'), ('撈', '捞'), ('撏', '挦'), ('撓', '挠'), ('撣', '掸'),
    ('撥', '拨'), ('撫', '抚'), ('撲', '扑'), ('撳', '揿'), ('撻', '挞'), ('撾', '挝'), ('撿', '捡'),
    ('擁', '拥'), ('擄', '掳'), ('擇', '择'), ('擊', '击'), ('擋', '挡'), ('擓', '㧟'), ('擔', '担'),
    ('據', '据'), ('擠', '挤'), ('擡', '抬'), ('擬', '拟'), ('擯', '摈'), ('擰', '拧'), ('擱', '搁'),
    ('擲', '掷'), ('擴', '扩'), ('擷', '撷'), ('擺', '摆'), ('擻', '擞'), ('擼', '撸'), ('擾', '扰'),
    ('攄', '摅'), ('攆', '撵'), ('攏', '拢'), ('攔', '拦'), ('攖', '撄'), ('攙', '搀'), ('攛', '撺'),
    ('攝', '摄'), ('攢', '攒'), ('攣', '挛'), ('攤', '摊'), ('攪', '搅'), ('攬', '揽'), ('攷', '考'),
    ('敗', '败'), ('敵', '敌'), ('數', '数'), ('斂', '敛'), ('斃', '毙'), ('斕', '斓'), ('斬', '斩'),
    ('斷', '断'), ('於', '于'), ('旣', '既'), ('時', '时'), ('晝', '昼'), ('暈', '晕'), ('暘', '旸'),
    ('暢', '畅'), ('暫', '暂'), ('曆', '历'), ('曇', '昙'), ('曉', '晓'), ('曖', '暧'), ('曠', '旷'),
    ('曬', '晒'), ('書', '书'), ('會', '会'), ('朧', '胧'), ('朶', '朵'), ('東', '东'), ('梘', '枧'),
    ('條', '条'), ('梟', '枭'), ('棖', '枨'), ('棗', '枣'), ('棟', '栋'), ('棧', '栈'), ('楊', '杨'),
    ('楓', '枫'), ('楨', '桢'), ('業', '业'), ('極', '极'), ('榮', '荣'), ('榿', '桤'), ('構', '构'),
    ('槍', '枪'), ('槤', '梿'), ('槧', '椠'), ('槳', '桨'), ('樁', '桩'), ('樂', '乐'), ('樅', '枞'),
    ('樑', '梁'), ('樓', '楼'), ('標', '标'), ('樞', '枢'), ('樣', '样'), ('樸', '朴'), ('樹', '树'),
    ('樺', '桦'), ('橈', '桡'), ('橋', '桥'), ('機', '机'), ('橢', '椭'), ('檉', '柽'), ('檔', '档'),
    ('檜', '桧'), ('檢', '检'), ('檣', '樯'), ('檯', '台'), ('檳', '槟'), ('檸', '柠'), ('檻', '槛'),
    ('櫃', '柜'), ('櫈', '凳'), ('櫓', '橹'), ('櫚', '榈'), ('櫛', '栉'), ('櫝', '椟'), ('櫞', '橼'),
    ('櫟', '栎'), ('櫧', '槠'), ('櫨', '栌'), ('櫪', '枥'), ('櫳', '栊'), ('櫸', '榉'), ('櫻', '樱'),
    ('欄', '栏'), ('權', '权'), ('欏', '椤'), ('欒', '栾'), ('欖', '榄'), ('欞', '棂'), ('欽', '钦'),
    ('歐', '欧'), ('歟', '欤'), ('歡', '欢'), ('歲', '岁'), ('歷', '历'), ('歸', '归'), ('殘', '残'),
    ('殞', '殒'), ('殤', '殇'), ('殫', '殚'), ('殮', '殓'), ('殯', '殡'), ('殲', '歼'), ('殺', '杀'),
    ('殻', '壳'), ('毆', '殴'), ('氈', '毡'), ('氌', '氇'), ('氣', '气'), ('氫', '氢'), ('氬', '氩'),
    ('沒', '没'), ('浹', '浃'), ('涇', '泾'), ('淨', '净'), ('淪', '沦'), ('淵', '渊'), ('淶', '涞'),
    ('淺', '浅'), ('渢', '沨'), ('渦', '涡'), ('測', '测'), ('渾', '浑'), ('湯', '汤'), ('準', '准'),
    ('溝', '沟'), ('滄', '沧'), ('滅', '灭'), ('滌', '涤'), ('滎', '荥'), ('滬', '沪'), ('滯', '滞'),
    ('滲', '渗'), ('滷', '卤'), ('滸', '浒'), ('滿', '满'), ('漁', '渔'), ('漚', '沤'), ('漢', '汉'),
    ('漣', '涟'), ('漬', '渍'), ('漲', '涨'), ('漸', '渐'), ('漿', '浆'), ('潁', '颍'), ('潑', '泼'),
    ('潔', '洁'), ('潙', '沩'), ('潤', '润'), ('潯', '浔'), ('潰', '溃'), ('潷', '滗'), ('潿', '涠'),
    ('澀', '涩'), ('澆', '浇'), ('澇', '涝'), ('澗', '涧'), ('澠', '渑'), ('澤', '泽'), ('澦', '滪'),
    ('澮', '浍'), ('澱', '淀'), ('濁', '浊'), ('濃', '浓'), ('濕', '湿'), ('濘', '泞'), ('濛', '蒙'),
    ('濜', '浕'), ('濟', '济'), ('濤', '涛'), ('濫', '滥'), ('濰', '潍'), ('濱', '滨'), ('濺', '溅'),
    ('濼', '泺'), ('濾', '滤'), ('瀅', '滢'), ('瀆', '渎'), ('瀉', '泻'), ('瀋', '沈'), ('瀏', '浏'),
    ('瀕', '濒'), ('瀘', '泸'), ('瀝', '沥'), ('瀟', '潇'), ('瀧', '泷'), ('瀨', '濑'), ('瀰', '弥'),
    ('瀲', '潋'), ('瀾', '澜'), ('灃', '沣'), ('灑', '洒'), ('灕', '漓'), ('灘', '滩'), ('灝', '灏'),
    ('灣', '湾'), ('灤', '滦'), ('灧', '滟'), ('烏', '乌'), ('烴', '烃'), ('無', '无'), ('煉', '炼'),
    ('煒', '炜'), ('煖', '暖'), ('煢', '茕'), ('煩', '烦'), ('煬', '炀'), ('熒', '荧'), ('熗', '炝'),
    ('熰', '𬉼'), ('熱', '热'), ('熲', '颎'), ('熾', '炽'), ('燁', '烨'), ('燈', '灯'), ('燒', '烧'),
    ('燙', '烫'), ('燜', '焖'), ('營', '营'), ('燦', '灿'), ('燭', '烛'), ('燴', '烩'), ('燼', '烬'),
    ('燾', '焘'), ('爍', '烁'), ('爐', '炉'), ('爛', '烂'), ('爲', '为'), ('爺', '爷'), ('爾', '尔'),
    ('牀', '床'), ('牘', '牍'), ('牴', '抵'), ('牽', '牵'), ('犖', '荦'), ('犢', '犊'), ('犧', '牺'),
    ('狀', '状'), ('狹', '狭'), ('狽', '狈'), ('猶', '犹'), ('猻', '狲'), ('獁', '犸'), ('獃', '呆'),
    ('獄', '狱'), ('獅', '狮'), ('獨', '独'), ('獪', '狯'), ('獫', '猃'), ('獰', '狞'), ('獲', '获'),
    ('獵', '猎'), ('獷', '犷'), ('獸', '兽'), ('獺', '獭'), ('獻', '献'), ('獼', '猕'), ('玀', '猡'),
    ('現', '现'), ('琿', '珲'), ('瑋', '玮'), ('瑣', '琐'), ('瑩', '莹'), ('瑪', '玛'), ('璉', '琏'),
    ('璣', '玑'), ('璫', '珰'), ('環', '环'), ('璵', '玙'), ('璽', '玺'), ('瓊', '琼'), ('瓏', '珑'),
    ('瓔', '璎'), ('瓚', '瓒'), ('甌', '瓯'), ('産', '产'), ('甦', '苏'), ('畝', '亩'), ('畢', '毕'),
    ('畫', '画'), ('當', '当'), ('疇', '畴'), ('痙', '痉'), ('瘋', '疯'), ('瘍', '疡'), ('瘡', '疮'),
    ('瘧', '疟'), ('瘮', '瘆'), ('瘲', '疭'), ('瘻', '瘘'), ('療', '疗'), ('癆', '痨'), ('癇', '痫'),
    ('癘', '疠'), ('癟', '瘪'), ('癡', '痴'), ('癢', '痒'), ('癤', '疖'), ('癥', '症'), ('癧', '疬'),
    ('癩', '癞'), ('癬', '癣'), ('癭', '瘿'), ('癮', '瘾'), ('癰', '痈'), ('癱', '瘫'), ('癲', '癫'),
    ('發', '发'), ('皚', '皑'), ('皸', '皲'), ('皺', '皱'), ('盞', '盏'), ('盡', '尽'), ('監', '监'),
    ('盤', '盘'), ('盧', '卢'), ('睏', '困'), ('睞', '睐'), ('瞘', '眍'), ('瞜', '䁖'), ('瞞', '瞒'),
    ('瞼', '睑'), ('矇', '蒙'), ('矓', '眬'), ('矚', '瞩'), ('矯', '矫'), ('硃', '朱'), ('硤', '硖'),
    ('硨', '砗'), ('硯', '砚'), ('碩', '硕'), ('碭', '砀'), ('碸', '砜'), ('確', '确'), ('碼', '码'),
    ('磚', '砖'), ('磣', '碜'), ('磧', '碛'), ('磯', '矶'), ('磽', '硗'), ('礎', '础'), ('礙', '碍'),
    ('礦', '矿'), ('礪', '砺'), ('礫', '砾'), ('礬', '矾'), ('礱', '砻'), ('祕', '秘'), ('禍', '祸'),
    ('禎', '祯'), ('禕', '祎'), ('禦', '御'), ('禪', '禅'), ('禮', '礼'), ('禰', '祢'), ('禱', '祷'),
    ('種', '种'), ('稱', '称'), ('穀', '谷'), ('穌', '稣'), ('積', '积'), ('穎', '颖'), ('穠', '秾'),
    ('穡', '穑'), ('穢', '秽'), ('穩', '稳'), ('穫', '获'), ('窩', '窝'), ('窪', '洼'), ('窮', '穷'),
    ('窺', '窥'), ('竄', '窜'), ('竅', '窍'), ('竇', '窦'), ('竈', '灶'), ('竊', '窃'), ('竪', '竖'),
    ('競', '竞'), ('筆', '笔'), ('筧', '笕'), ('箋', '笺'), ('節', '节'), ('範', '范'), ('築', '筑'),
    ('篋', '箧'), ('篤', '笃'), ('篩', '筛'), ('篳', '筚'), ('簀', '箦'), ('簍', '篓'), ('簞', '箪'),
    ('簡', '简'), ('簣', '篑'), ('簫', '箫'), ('簽', '签'), ('簾', '帘'), ('籃', '篮'), ('籌', '筹'),
    ('籙', '箓'), ('籟', '籁'), ('籠', '笼'), ('籤', '签'), ('籩', '笾'), ('籪', '簖'), ('籬', '篱'),
    ('籮', '箩'), ('籲', '吁'), ('粵', '粤'), ('糝', '糁'), ('糞', '粪'), ('糧', '粮'), ('糰', '团'),
    ('糲', '粝'), ('糴', '籴'), ('糶', '粜'), ('糾', '纠'), ('紀', '纪'), ('紂', '纣'), ('約', '约'),
    ('紅', '红'), ('紆', '纡'), ('紇', '纥'), ('紈', '纨'), ('紉', '纫'), ('紋', '纹'), ('納', '纳'),
    ('紐', '纽'), ('紓', '纾'), ('純', '纯'), ('紕', '纰'), ('紗', '纱'), ('紙', '纸'), ('級', '级'),
    ('紛', '纷'), ('紜', '纭'), ('紝', '纴'), ('紡', '纺'), ('細', '细'), ('紱', '绂'), ('紲', '绁'),
    ('紳', '绅'), ('紹', '绍'), ('紺', '绀'), ('絀', '绌'), ('終', '终'), ('絃', '弦'), ('組', '组'),
    ('絆', '绊'), ('絎', '绗'), ('結', '结'), ('絝', '绔'), ('絞', '绞'), ('絡', '络'), ('絢', '绚'),
    ('給', '给'), ('絨', '绒'), ('統', '统'), ('絲', '丝'), ('絳', '绛'), ('絶', '绝'), ('絹', '绢'),
    ('綁', '绑'), ('綃', '绡'), ('綆', '绠'), ('綈', '绨'), ('綉', '绣'), ('綏', '绥'), ('經', '经'),
    ('綜', '综'), ('綠', '绿'), ('綢', '绸'), ('綣', '绻'), ('綫', '线'), ('綬', '绶'), ('維', '维'),
    ('綰', '绾'), ('綱', '纲'), ('網', '网'), ('綳', '绷'), ('綴', '缀'), ('綵', '彩'), ('綸', '纶'),
    ('綹', '绺'), ('綺', '绮'), ('綻', '绽'), ('綽', '绰'), ('綾', '绫'), ('綿', '绵'), ('緄', '绲'),
    ('緇', '缁'), ('緊', '紧'), ('緋', '绯'), ('緑', '绿'), ('緒', '绪'), ('緔', '绱'), ('緗', '缃'),
    ('緘', '缄'), ('緙', '缂'), ('線', '线'), ('緜', '绵'), ('緝', '缉'), ('緞', '缎'), ('締', '缔'),
    ('緡', '缗'), ('緣', '缘'), ('緦', '缌'), ('編', '编'), ('緩', '缓'), ('緬', '缅'), ('緯', '纬'),
    ('緱', '缑'), ('緲', '缈'), ('練', '练'), ('緹', '缇'), ('緻', '致'), ('縈', '萦'), ('縉', '缙'),
    ('縊', '缢'), ('縋', '缒'), ('縐', '绉'), ('縑', '缣'), ('縛', '缚'), ('縝', '缜'), ('縞', '缟'),
    ('縟', '缛'), ('縣', '县'), ('縧', '绦'), ('縫', '缝'), ('縭', '缡'), ('縮', '缩'), ('縱', '纵'),
    ('縲', '缧'), ('縴', '纤'), ('縵', '缦'), ('縷', '缕'), ('縹', '缥'), ('總', '总'), ('績', '绩'),
    ('繅', '缫'), ('繆', '缪'), ('繒', '缯'), ('織', '织'), ('繕', '缮'), ('繚', '缭'), ('繞', '绕'),
    ('繩', '绳'), ('繪', '绘'), ('繫', '系'), ('繭', '茧'), ('繮', '缰'), ('繯', '缳'), ('繰', '缲'),
    ('繳', '缴'), ('繹', '绎'), ('繼', '继'), ('繽', '缤'), ('繾', '缱'), ('纈', '缬'), ('續', '续'),
    ('纍', '累'), ('纏', '缠'), ('纓', '缨'), ('纔', '才'), ('纖', '纤'), ('纘', '缵'), ('纜', '缆'),
    ('罌', '罂'), ('罎', '坛'), ('罰', '罚'), ('罷', '罢'), ('羅', '罗'), ('羆', '罴'), ('羈', '羁'),
    ('羣', '群'), ('羥', '羟'), ('義', '义'), ('習', '习'), ('翬', '翚'), ('翹', '翘'), ('耬', '耧'),
    ('耮', '耢'), ('聖', '圣'), ('聞', '闻'), ('聯', '联'), ('聰', '聪'), ('聲', '声'), ('聳', '耸'),
    ('聵', '聩'), ('聶', '聂'), ('職', '职'), ('聽', '听'), ('聾', '聋'), ('肅', '肃'), ('脅', '胁'),
    ('脛', '胫'), ('脣', '唇'), ('脹', '胀'), ('腎', '肾'), ('腖', '胨'), ('腦', '脑'), ('腫', '肿'),
    ('腸', '肠'), ('膚', '肤'), ('膞', '䏝'), ('膠', '胶'), ('膩', '腻'), ('膽', '胆'), ('膾', '脍'),
    ('膿', '脓'), ('臉', '脸'), ('臍', '脐'), ('臏', '膑'), ('臘', '腊'), ('臚', '胪'), ('臟', '脏'),
    ('臠', '脔'), ('臢', '臜'), ('臥', '卧'), ('臨', '临'), ('臺', '台'), ('與', '与'), ('興', '兴'),
    ('舉', '举'), ('舊', '旧'), ('艙', '舱'), ('艦', '舰'), ('艫', '舻'), ('艱', '艰'), ('艷', '艳'),
    ('芻', '刍'), ('莊', '庄'), ('莖', '茎'), ('莢', '荚'), ('莧', '苋'), ('華', '华'), ('萇', '苌'),
    ('萊', '莱'), ('萬', '万'), ('萵', '莴'), ('葉', '叶'), ('葤', '荮'), ('葦', '苇'), ('葷', '荤'),
    ('蒓', '莼'), ('蒔', '莳'), ('蒼', '苍'), ('蓀', '荪'), ('蓋', '盖'), ('蓮', '莲'), ('蓯', '苁'),
    ('蓽', '荜'), ('蔔', '卜'), ('蔞', '蒌'), ('蔣', '蒋'), ('蔦', '茑'), ('蔭', '荫'), ('蕁', '荨'),
    ('蕎', '荞'), ('蕒', '荬'), ('蕓', '芸'), ('蕕', '莸'), ('蕩', '荡'), ('蕪', '芜'), ('蕭', '萧'),
    ('薈', '荟'), ('薊', '蓟'), ('薌', '芗'), ('薑', '姜'), ('薔', '蔷'), ('薦', '荐'), ('薩', '萨'),
    ('薺', '荠'), ('藍', '蓝'), ('藎', '荩'), ('藝', '艺'), ('藥', '药'), ('藪', '薮'), ('藴', '蕴'),
    ('藶', '苈'), ('藹', '蔼'), ('藺', '蔺'), ('蘄', '蕲'), ('蘆', '芦'), ('蘇', '苏'), ('蘋', '苹'),
    ('蘓', '苏'), ('蘚', '藓'), ('蘢', '茏'), ('蘭', '兰'), ('蘺', '蓠'), ('蘿', '萝'), ('處', '处'),
    ('虜', '虏'), ('號', '号'), ('虧', '亏'), ('蛺', '蛱'), ('蜆', '蚬'), ('蝕', '蚀'), ('蝦', '虾'),
    ('蝸', '蜗'), ('螄', '蛳'), ('螞', '蚂'), ('螢', '萤'), ('螻', '蝼'), ('蟄', '蛰'), ('蟈', '蝈'),
    ('蟎', '螨'), ('蟣', '虮'), ('蟬', '蝉'), ('蟯', '蛲'), ('蟲', '虫'), ('蟶', '蛏'), ('蟻', '蚁'),
    ('蠅', '蝇'), ('蠆', '虿'), ('蠐', '蛴'), ('蠑', '蝾'), ('蠟', '蜡'), ('蠣', '蛎'), ('蠱', '蛊'),
    ('蠶', '蚕'), ('蠻', '蛮'), ('衆', '众'), ('衊', '蔑'), ('術', '术'), ('衛', '卫'), ('衝', '冲'),
    ('衞', '卫'), ('衹', '只'), ('裊', '袅'), ('裏', '里'), ('補', '补'), ('裝', '装'), ('裡', '里'),
    ('製', '制'), ('褲', '裤'), ('褳', '裢'), ('褸', '褛'), ('褻', '亵'), ('襃', '褒'), ('襇', '裥'),
    ('襖', '袄'), ('襠', '裆'), ('襤', '褴'), ('襪', '袜'), ('襬', '摆'), ('襯', '衬'), ('襲', '袭'),
    ('覇', '霸'), ('見', '见'), ('規', '规'), ('覓', '觅'), ('覔', '觅'), ('視', '视'), ('覘', '觇'),
    ('覡', '觋'), ('覦', '觎'), ('親', '亲'), ('覬', '觊'), ('覯', '觏'), ('覲', '觐'), ('覷', '觑'),
    ('覺', '觉'), ('覽', '览'), ('觀', '观'), ('觴', '觞'), ('觶', '觯'), ('觸', '触'), ('訂', '订'),
    ('訃', '讣'), ('計', '计'), ('訊', '讯'), ('訌', '讧'), ('討', '讨'), ('訐', '讦'), ('訓', '训'),
    ('訕', '讪'), ('訖', '讫'), ('記', '记'), ('訛', '讹'), ('訝', '讶'), ('訟', '讼'), ('訣', '诀'),
    ('訥', '讷'), ('訪', '访'), ('設', '设'), ('許', '许'), ('訴', '诉'), ('訶', '诃'), ('診', '诊'),
    ('詁', '诂'), ('詆', '诋'), ('詎', '讵'), ('詐', '诈'), ('詒', '诒'), ('詔', '诏'), ('評', '评'),
    ('詛', '诅'), ('詞', '词'), ('詡', '诩'), ('詢', '询'), ('詣', '诣'), ('試', '试'), ('詩', '诗'),
    ('詫', '诧'), ('詬', '诟'), ('詭', '诡'), ('詮', '诠'), ('詰', '诘'), ('話', '话'), ('該', '该'),
    ('詳', '详'), ('詵', '诜'), ('詼', '诙'), ('詿', '诖'), ('誄', '诔'), ('誅', '诛'), ('誆', '诓'),
    ('誇', '夸'), ('認', '认'), ('誑', '诳'), ('誕', '诞'), ('誘', '诱'), ('誚', '诮'), ('語', '语'),
    ('誠', '诚'), ('誡', '诫'), ('誣', '诬'), ('誤', '误'), ('誥', '诰'), ('誦', '诵'), ('誨', '诲'),
    ('説', '说'), ('読', '读'), ('誰', '谁'), ('課', '课'), ('誶', '谇'), ('誹', '诽'), ('誼', '谊'),
    ('誾', '訚'), ('調', '调'), ('諂', '谄'), ('諄', '谆'), ('談', '谈'), ('諉', '诿'), ('請', '请'),
    ('諍', '诤'), ('諏', '诹'), ('諑', '诼'), ('諒', '谅'), ('論', '论'), ('諗', '谂'), ('諛', '谀'),
    ('諜', '谍'), ('諞', '谝'), ('諢', '诨'), ('諤', '谔'), ('諦', '谛'), ('諧', '谐'), ('諫', '谏'),
    ('諭', '谕'), ('諱', '讳'), ('諳', '谙'), ('諶', '谌'), ('諷', '讽'), ('諸', '诸'), ('諺', '谚'),
    ('諼', '谖'), ('諾', '诺'), ('謀', '谋'), ('謁', '谒'), ('謂', '谓'), ('謄', '誊'), ('謅', '诌'),
    ('謊', '谎'), ('謎', '谜'), ('謐', '谧'), ('謔', '谑'), ('謖', '谡'), ('謗', '谤'), ('謙', '谦'),
    ('謚', '谥'), ('講', '讲'), ('謝', '谢'), ('謡', '谣'), ('謨', '谟'), ('謫', '谪'), ('謬', '谬'),
    ('謳', '讴'), ('謹', '谨'), ('謾', '谩'), ('譁', '哗'), ('證', '证'), ('譎', '谲'), ('譏', '讥'),
    ('譖', '谮'), ('識', '识'), ('譙', '谯'), ('譚', '谭'), ('譜', '谱'), ('譫', '谵'), ('譯', '译'),
    ('議', '议'), ('譴', '谴'), ('護', '护'), ('譽', '誉'), ('讀', '读'), ('變', '变'), ('讌', '宴'),
    ('讎', '雠'), ('讒', '谗'), ('讓', '让'), ('讕', '谰'), ('讖', '谶'), ('讜', '谠'), ('讞', '谳'),
    ('豈', '岂'), ('豐', '丰'), ('貝', '贝'), ('貞', '贞'), ('負', '负'), ('財', '财'), ('貢', '贡'),
    ('貧', '贫'), ('貨', '货'), ('販', '贩'), ('貪', '贪'), ('貫', '贯'), ('責', '责'), ('貯', '贮'),
    ('貰', '贳'), ('貳', '贰'), ('貴', '贵'), ('貶', '贬'), ('買', '买'), ('貸', '贷'), ('貺', '贶'),
    ('費', '费'), ('貼', '贴'), ('貽', '贻'), ('貿', '贸'), ('賀', '贺'), ('賁', '贲'), ('賂', '赂'),
    ('賃', '赁'), ('賄', '贿'), ('賅', '赅'), ('資', '资'), ('賈', '贾'), ('賊', '贼'), ('賑', '赈'),
    ('賒', '赊'), ('賓', '宾'), ('賕', '赇'), ('賚', '赉'), ('賜', '赐'), ('賞', '赏'), ('賠', '赔'),
    ('賡', '赓'), ('賢', '贤'), ('賣', '卖'), ('賤', '贱'), ('賦', '赋'), ('賧', '赕'), ('質', '质'),
    ('賫', '赍'), ('賬', '账'), ('賭', '赌'), ('賴', '赖'), ('賺', '赚'), ('賻', '赙'), ('購', '购'),
    ('賽', '赛'), ('賾', '赜'), ('贄', '贽'), ('贅', '赘'), ('贇', '赟'), ('贈', '赠'), ('贊', '赞'),
    ('贋', '赝'), ('贍', '赡'), ('贏', '赢'), ('贖', '赎'), ('贛', '赣'), ('贜', '赃'), ('趕', '赶'),
    ('趙', '赵'), ('趨', '趋'), ('趲', '趱'), ('跡', '迹'), ('踐', '践'), ('踫', '碰'), ('踰', '逾'),
    ('踴', '踊'), ('蹌', '跄'), ('蹕', '跸'), ('蹟', '迹'), ('蹣', '蹒'), ('蹺', '跷'), ('躂', '跶'),
    ('躉', '趸'), ('躊', '踌'), ('躋', '跻'), ('躍', '跃'), ('躑', '踯'), ('躒', '跞'), ('躓', '踬'),
    ('躚', '跹'), ('躡', '蹑'), ('躥', '蹿'), ('躦', '躜'), ('躪', '躏'), ('軀', '躯'), ('車', '车'),
    ('軋', '轧'), ('軌', '轨'), ('軍', '军'), ('軒', '轩'), ('軔', '轫'), ('軛', '轭'), ('軟', '软'),
    ('軫', '轸'), ('軲', '轱'), ('軸', '轴'), ('軻', '轲'), ('軼', '轶'), ('軾', '轼'), ('較', '较'),
    ('輅', '辂'), ('載', '载'), ('輊', '轾'), ('輒', '辄'), ('輔', '辅'), ('輕', '轻'), ('輛', '辆'),
    ('輜', '辎'), ('輝', '辉'), ('輞', '辋'), ('輟', '辍'), ('輥', '辊'), ('輦', '辇'), ('輩', '辈'),
    ('輪', '轮'), ('輯', '辑'), ('輳', '辏'), ('輸', '输'), ('輻', '辐'), ('輾', '辗'), ('輿', '舆'),
    ('轂', '毂'), ('轄', '辖'), ('轅', '辕'), ('轆', '辘'), ('轉', '转'), ('轍', '辙'), ('轎', '轿'),
    ('轔', '辚'), ('轟', '轰'), ('轡', '辔'), ('轤', '轳'), ('辦', '办'), ('辭', '辞'), ('辮', '辫'),
    ('辯', '辩'), ('農', '农'), ('迴', '回'), ('這', '这'), ('連', '连'), ('進', '进'), ('運', '运'),
    ('過', '过'), ('達', '达'), ('違', '违'), ('遜', '逊'), ('遞', '递'), ('遠', '远'), ('適', '适'),
    ('遲', '迟'), ('遷', '迁'), ('選', '选'), ('遺', '遗'), ('遼', '辽'), ('邁', '迈'), ('還', '还'),
    ('邇', '迩'), ('邊', '边'), ('邏', '逻'), ('邐', '逦'), ('郟', '郏'), ('郵', '邮'), ('鄆', '郓'),
    ('鄉', '乡'), ('鄒', '邹'), ('鄔', '邬'), ('鄕', '乡'), ('鄖', '郧'), ('鄧', '邓'), ('鄭', '郑'),
    ('鄰', '邻'), ('鄲', '郸'), ('鄴', '邺'), ('鄺', '邝'), ('酈', '郦'), ('醖', '酝'), ('醜', '丑'),
    ('醫', '医'), ('醬', '酱'), ('釀', '酿'), ('釁', '衅'), ('釅', '酽'), ('釋', '释'), ('釔', '钇'),
    ('釕', '钌'), ('釗', '钊'), ('釘', '钉'), ('釙', '钋'), ('針', '针'), ('釣', '钓'), ('釧', '钏'),
    ('釩', '钒'), ('釵', '钗'), ('釷', '钍'), ('釹', '钕'), ('釺', '钎'), ('鈀', '钯'), ('鈁', '钫'),
    ('鈈', '钚'), ('鈉', '钠'), ('鈍', '钝'), ('鈎', '钩'), ('鈐', '钤'), ('鈑', '钣'), ('鈔', '钞'),
    ('鈕', '钮'), ('鈞', '钧'), ('鈣', '钙'), ('鈦', '钛'), ('鈮', '铌'), ('鈰', '铈'), ('鈴', '铃'),
    ('鈷', '钴'), ('鈸', '钹'), ('鈹', '铍'), ('鈺', '钰'), ('鈾', '铀'), ('鈿', '钿'), ('鉀', '钾'),
    ('鉈', '铊'), ('鉉', '铉'), ('鉍', '铋'), ('鉑', '铂'), ('鉗', '钳'), ('鉚', '铆'), ('鉛', '铅'),
    ('鉞', '钺'), ('鉢', '钵'), ('鉦', '钲'), ('鉬', '钼'), ('鉭', '钽'), ('鉸', '铰'), ('鉺', '铒'),
    ('鉻', '铬'), ('鉿', '铪'), ('銀', '银'), ('銃', '铳'), ('銅', '铜'), ('銑', '铣'), ('銓', '铨'),
    ('銖', '铢'), ('銘', '铭'), ('銚', '铫'), ('銜', '衔'), ('銠', '铑'), ('銣', '铷'), ('銥', '铱'),
    ('銦', '铟'), ('銨', '铵'), ('銫', '铯'), ('銬', '铐'), ('銷', '销'), ('銹', '锈'), ('銻', '锑'),
    ('銼', '锉'), ('鋁', '铝'), ('鋃', '锒'), ('鋅', '锌'), ('鋇', '钡'), ('鋌', '铤'), ('鋏', '铗'),
    ('鋒', '锋'), ('鋙', '铻'), ('鋤', '锄'), ('鋥', '锃'), ('鋦', '锔'), ('鋨', '锇'), ('鋪', '铺'),
    ('鋭', '锐'), ('鋯', '锆'), ('鋰', '锂'), ('鋸', '锯'), ('鋼', '钢'), ('錁', '锞'), ('錄', '录'),
    ('錈', '锩'), ('錐', '锥'), ('錒', '锕'), ('錕', '锟'), ('錘', '锤'), ('錙', '锱'), ('錚', '铮'),
    ('錛', '锛'), ('錠', '锭'), ('錡', '锜'), ('錢', '钱'), ('錦', '锦'), ('錨', '锚'), ('錫', '锡'),
    ('錮', '锢'), ('錯', '错'), ('録', '录'), ('錳', '锰'), ('錶', '表'), ('錸', '铼'), ('鍀', '锝'),
    ('鍁', '锨'), ('鍇', '锴'), ('鍋', '锅'), ('鍍', '镀'), ('鍔', '锷'), ('鍘', '铡'), ('鍛', '锻'),
    ('鍤', '锸'), ('鍥', '锲'), ('鍬', '锹'), ('鍵', '键'), ('鍶', '锶'), ('鍺', '锗'), ('鍾', '钟'),
    ('鎂', '镁'), ('鎊', '镑'), ('鎖', '锁'), ('鎗', '枪'), ('鎘', '镉'), ('鎢', '钨'), ('鎣', '蓥'),
    ('鎦', '镏'), ('鎧', '铠'), ('鎩', '铩'), ('鎬', '镐'), ('鎭', '镇'), ('鎮', '镇'), ('鎰', '镒'),
    ('鎳', '镍'), ('鎵', '镓'), ('鎸', '镌'), ('鏃', '镞'), ('鏇', '旋'), ('鏈', '链'), ('鏐', '镠'),
    ('鏑', '镝'), ('鏗', '铿'), ('鏘', '锵'), ('鏜', '镗'), ('鏝', '镘'), ('鏞', '镛'), ('鏟', '铲'),
    ('鏡', '镜'), ('鏢', '镖'), ('鏤', '镂'), ('鏨', '錾'), ('鏰', '镚'), ('鏵', '铧'), ('鏹', '镪'),
    ('鏺', '䥽'), ('鏽', '锈'), ('鐃', '铙'), ('鐐', '镣'), ('鐓', '镦'), ('鐔', '镡'), ('鐘', '钟'),
    ('鐙', '镫'), ('鐝', '镢'), ('鐧', '锏'), ('鐮', '镰'), ('鐯', '䦃'), ('鐲', '镯'), ('鐳', '镭'),
    ('鐵', '铁'), ('鐸', '铎'), ('鐺', '铛'), ('鑄', '铸'), ('鑊', '镬'), ('鑌', '镔'), ('鑒', '鉴'),
    ('鑔', '镲'), ('鑞', '镴'), ('鑠', '铄'), ('鑣', '镳'), ('鑭', '镧'), ('鑰', '钥'), ('鑱', '镵'),
    ('鑲', '镶'), ('鑷', '镊'), ('鑹', '镩'), ('鑼', '锣'), ('鑽', '钻'), ('鑾', '銮'), ('鑿', '凿'),
    ('長', '长'), ('門', '门'), ('閂', '闩'), ('閃', '闪'), ('閉', '闭'), ('開', '开'), ('閎', '闳'),
    ('閏', '闰'), ('閑', '闲'), ('間', '间'), ('閔', '闵'), ('閘', '闸'), ('閙', '闹'), ('閡', '阂'),
    ('閣', '阁'), ('閤', '合'), ('閥', '阀'), ('閨', '闺'), ('閩', '闽'), ('閫', '阃'), ('閬', '阆'),
    ('閭', '闾'), ('閲', '阅'), ('閶', '阊'), ('閹', '阉'), ('閻', '阎'), ('閼', '阏'), ('閽', '阍'),
    ('閾', '阈'), ('闃', '阒'), ('闆', '板'), ('闈', '闱'), ('闊', '阔'), ('闋', '阕'), ('闌', '阑'),
    ('闍', '阇'), ('闐', '阗'), ('闓', '闿'), ('闔', '阖'), ('闕', '阙'), ('闖', '闯'), ('關', '关'),
    ('闞', '阚'), ('闡', '阐'), ('闢', '辟'), ('闥', '闼'), ('陘', '陉'), ('陝', '陕'), ('陣', '阵'),
    ('陰', '阴'), ('陳', '陈'), ('陸', '陆'), ('陽', '阳'), ('隊', '队'), ('階', '阶'), ('隕', '陨'),
    ('際', '际'), ('隨', '随'), ('險', '险'), ('隱', '隐'), ('隴', '陇'), ('隸', '隶'), ('隻', '只'),
    ('雖', '虽'), ('雙', '双'), ('雛', '雏'), ('雜', '杂'), ('離', '离'), ('難', '难'), ('雲', '云'),
    ('電', '电'), ('霧', '雾'), ('霽', '霁'), ('靂', '雳'), ('靄', '霭'), ('靈', '灵'), ('靉', '叆'),
    ('靚', '靓'), ('靜', '静'), ('靨', '靥'), ('鞏', '巩'), ('鞦', '秋'), ('鞽', '鞒'), ('韃', '鞑'),
    ('韆', '千'), ('韉', '鞯'), ('韋', '韦'), ('韌', '韧'), ('韓', '韩'), ('韙', '韪'), ('韜', '韬'),
    ('韞', '韫'), ('響', '响'), ('頁', '页'), ('頂', '顶'), ('頃', '顷'), ('項', '项'), ('順', '顺'),
    ('頇', '顸'), ('須', '须'), ('頊', '顼'), ('頌', '颂'), ('頎', '颀'), ('頏', '颃'), ('預', '预'),
    ('頑', '顽'), ('頒', '颁'), ('頓', '顿'), ('頗', '颇'), ('領', '领'), ('頜', '颌'), ('頡', '颉'),
    ('頤', '颐'), ('頦', '颏'), ('頭', '头'), ('頰', '颊'), ('頷', '颔'), ('頸', '颈'), ('頻', '频'),
    ('頽', '颓'), ('顆', '颗'), ('題', '题'), ('額', '额'), ('顎', '颚'), ('顒', '颙'), ('顓', '颛'),
    ('顔', '颜'), ('願', '愿'), ('顙', '颡'), ('顛', '颠'), ('類', '类'), ('顢', '颟'), ('顥', '颢'),
    ('顧', '顾'), ('顫', '颤'), ('顯', '显'), ('顰', '颦'), ('顱', '颅'), ('顳', '颞'), ('顴', '颧'),
    ('風', '风'), ('颮', '飑'), ('颯', '飒'), ('颱', '台'), ('颳', '刮'), ('颶', '飓'), ('颼', '飕'),
    ('飄', '飘'), ('飆', '飙'), ('飈', '飙'), ('飛', '飞'), ('飢', '饥'), ('飩', '饨'), ('飪', '饪'),
    ('飫', '饫'), ('飭', '饬'), ('飯', '饭'), ('飲', '饮'), ('飴', '饴'), ('飼', '饲'), ('飽', '饱'),
    ('飾', '饰'), ('餃', '饺'), ('餄', '饸'), ('餅', '饼'), ('餉', '饷'), ('養', '养'), ('餌', '饵'),
    ('餎', '饹'), ('餑', '饽'), ('餒', '馁'), ('餓', '饿'), ('餘', '余'), ('餛', '馄'), ('餜', '馃'),
    ('餞', '饯'), ('餡', '馅'), ('館', '馆'), ('餳', '饧'), ('餷', '馇'), ('餼', '饩'), ('餽', '馈'),
    ('餾', '馏'), ('餿', '馊'), ('饃', '馍'), ('饅', '馒'), ('饈', '馐'), ('饉', '馑'), ('饊', '馓'),
    ('饋', '馈'), ('饌', '馔'), ('饑', '饥'), ('饒', '饶'), ('饗', '飨'), ('饜', '餍'), ('饞', '馋'),
    ('饢', '馕'), ('馬', '马'), ('馭', '驭'), ('馮', '冯'), ('馱', '驮'), ('馳', '驰'), ('馴', '驯'),
    ('駁', '驳'), ('駐', '驻'), ('駑', '驽'), ('駒', '驹'), ('駕', '驾'), ('駘', '骀'), ('駙', '驸'),
    ('駛', '驶'), ('駝', '驼'), ('駟', '驷'), ('駡', '骂'), ('駢', '骈'), ('駭', '骇'), ('駱', '骆'),
    ('駸', '骎'), ('駿', '骏'), ('騁', '骋'), ('騅', '骓'), ('騍', '骒'), ('騎', '骑'), ('騏', '骐'),
    ('騐', '验'), ('騖', '骛'), ('騙', '骗'), ('騫', '骞'), ('騭', '骘'), ('騮', '骝'), ('騰', '腾'),
    ('騷', '骚'), ('騸', '骟'), ('騾', '骡'), ('驀', '蓦'), ('驁', '骜'), ('驂', '骖'), ('驃', '骠'),
    ('驄', '骢'), ('驅', '驱'), ('驊', '骅'), ('驍', '骁'), ('驏', '骣'), ('驕', '骄'), ('驗', '验'),
    ('驚', '惊'), ('驛', '驿'), ('驟', '骤'), ('驢', '驴'), ('驤', '骧'), ('驥', '骥'), ('驪', '骊'),
    ('骯', '肮'), ('髏', '髅'), ('髒', '脏'), ('體', '体'), ('髕', '髌'), ('髖', '髋'), ('髪', '发'),
    ('髮', '发'), ('鬆', '松'), ('鬍', '胡'), ('鬚', '须'), ('鬢', '鬓'), ('鬥', '斗'), ('鬧', '闹'),
    ('鬩', '阋'), ('鬮', '阄'), ('鬱', '郁'), ('魎', '魉'), ('魘', '魇'), ('魚', '鱼'), ('魨', '鲀'),
    ('魯', '鲁'), ('魴', '鲂'), ('魷', '鱿'), ('鮁', '鲅'), ('鮃', '鲆'), ('鮎', '鲇'), ('鮐', '鲐'),
    ('鮑', '鲍'), ('鮒', '鲋'), ('鮝', '鲞'), ('鮪', '鲔'), ('鮫', '鲛'), ('鮭', '鲑'), ('鮮', '鲜'),
    ('鯀', '鲧'), ('鯁', '鲠'), ('鯇', '鲩'), ('鯉', '鲤'), ('鯊', '鲨'), ('鯔', '鲻'), ('鯛', '鲷'),
    ('鯝', '鲴'), ('鯡', '鲱'), ('鯢', '鲵'), ('鯤', '鲲'), ('鯧', '鲳'), ('鯨', '鲸'), ('鯪', '鲮'),
    ('鯷', '鳀'), ('鯽', '鲫'), ('鯿', '鳊'), ('鰈', '鲽'), ('鰉', '鳇'), ('鰍', '鳅'), ('鰐', '鳄'),
    ('鰓', '鳃'), ('鰣', '鲥'), ('鰥', '鳏'), ('鰨', '鳎'), ('鰩', '鳐'), ('鰭', '鳍'), ('鰱', '鲢'),
    ('鰲', '鳌'), ('鰳', '鳓'), ('鰹', '鲣'), ('鰻', '鳗'), ('鰾', '鳔'), ('鱅', '鳙'), ('鱈', '鳕'),
    ('鱉', '鳖'), ('鱒', '鳟'), ('鱔', '鳝'), ('鱖', '鳜'), ('鱗', '鳞'), ('鱘', '鲟'), ('鱝', '鲼'),
    ('鱟', '鲎'), ('鱧', '鳢'), ('鱭', '鲚'), ('鱸', '鲈'), ('鱺', '鲡'), ('鳥', '鸟'), ('鳩', '鸠'),
    ('鳬', '凫'), ('鳳', '凤'), ('鳴', '鸣'), ('鳶', '鸢'), ('鴆', '鸩'), ('鴇', '鸨'), ('鴉', '鸦'),
    ('鴕', '鸵'), ('鴛', '鸳'), ('鴝', '鸲'), ('鴞', '鸮'), ('鴟', '鸱'), ('鴣', '鸪'), ('鴦', '鸯'),
    ('鴨', '鸭'), ('鴯', '鸸'), ('鴰', '鸹'), ('鴴', '鸻'), ('鴻', '鸿'), ('鴿', '鸽'), ('鵑', '鹃'),
    ('鵒', '鹆'), ('鵓', '鹁'), ('鵜', '鹈'), ('鵝', '鹅'), ('鵠', '鹄'), ('鵡', '鹉'), ('鵪', '鹌'),
    ('鵬', '鹏'), ('鵮', '鹐'), ('鵲', '鹊'), ('鶇', '鸫'), ('鶉', '鹑'), ('鶓', '鹋'), ('鶘', '鹕'),
    ('鶚', '鹗'), ('鶥', '鹛'), ('鶩', '鹜'), ('鶯', '莺'), ('鶴', '鹤'), ('鶻', '鹘'), ('鷀', '鹚'),
    ('鷂', '鹞'), ('鷄', '鸡'), ('鷓', '鹧'), ('鷗', '鸥'), ('鷙', '鸷'), ('鷥', '鸶'), ('鷦', '鹪'),
    ('鷯', '鹩'), ('鷲', '鹫'), ('鷳', '鹇'), ('鷸', '鹬'), ('鷹', '鹰'), ('鷺', '鹭'), ('鸕', '鸬'),
    ('鸚', '鹦'), ('鸛', '鹳'), ('鸝', '鹂'), ('鸞', '鸾'), ('鹵', '卤'), ('鹹', '咸'), ('鹽', '盐'),
    ('麗', '丽'), ('麥', '麦'), ('麩', '麸'), ('麪', '面'), ('麯', '曲'), ('麵', '面'), ('麼', '么'),
    ('麽', '么'), ('點', '点'), ('黨', '党'), ('黲', '黪'), ('黴', '霉'), ('黷', '黩'), ('黽', '黾'),
    ('黿', '鼋'), ('鼉', '鼍'), ('鼕', '冬'), ('齊', '齐'), ('齋', '斋'), ('齏', '齑'), ('齒', '齿'),
    ('齔', '龀'), ('齙', '龅'), ('齜', '龇'), ('齟', '龃'), ('齡', '龄'), ('齣', '出'), ('齦', '龈'),
    ('齪', '龊'), ('齬', '龉'), ('齲', '龋'), ('齷', '龌'), ('龍', '龙'), ('龐', '庞'), ('龔', '龚'),
    ('龕', '龛'), ('龜', '龟'),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrc_offset_applies_globally_and_saturates_at_zero() {
        let lines = parse_lrc("[00:00.10][00:01.50] A\n[OFFSET: +300]\n[00:02.00] B");
        assert_eq!(
            lines.iter().map(|line| line.time_ms).collect::<Vec<_>>(),
            [0, 1200, 1700]
        );
        assert_eq!(parse_lrc("[offset:-250]\n[00:01.00] A")[0].time_ms, 1250);
    }

    #[test]
    fn configured_offset_does_not_refetch_or_clamp_opening_lyric_timings() {
        let mut snapshot = RuntimeSnapshot::with_config(xz_core::AppConfig::default());
        snapshot.media.title = "Song".into();
        let original = Track::current(&snapshot);
        snapshot.config.personalization.lyric_offset_ms = 500;
        // Adjusting lyric_offset_ms must NOT invalidate Track identity (0 disk/network reload).
        assert!(original.matches(&snapshot));

        // Raw parsed timestamps stay intact (applied at runtime via lyric_position_ms without
        // crushing opening word timestamps to 0ms).
        let lrc = "[00:00.10] A\n[00:01.50] B";
        let lines = Track::current(&snapshot).display_lyrics(parse_lrc(lrc));
        assert_eq!(lines[0].time_ms, 100);
        assert_eq!(lines[1].time_ms, 1500);

        // YRC trailing zero-duration word is backfilled to line end before 60ms clamping.
        let yrc = "[1000,2000](1000,400,0)你(1400,0,0)好";
        let parsed = parse_yrc(yrc);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].words.len(), 2);
        assert_eq!(parsed[0].words[1].duration_ms, 1600);
    }

    #[test]
    fn simplifies_mandarin_and_cantonese_without_changing_other_text() {
        assert_eq!(
            to_simplified_chinese("願你記得這雙眼睛，愛與自由。風繼續吹，讓風帶走憂愁。🎵 12:30"),
            "愿你记得这双眼睛，爱与自由。风继续吹，让风带走忧愁。🎵 12:30"
        );
        assert_eq!(
            to_simplified_chinese("靜靜聽著粵語歌，乾杯以後，天空乾淨了。乾坤依舊，著作仍在。"),
            "静静听着粤语歌，干杯以后，天空干净了。乾坤依旧，著作仍在。"
        );
        assert_eq!(
            to_simplified_chinese("後來，我終於學會了如何去愛"),
            "后来，我终于学会了如何去爱"
        );
    }

    #[test]
    fn providers_prefer_netease_and_skip_a_cover_with_the_same_title() {
        let (status, lines, cache) = fetch_online(&chinese_track(), |host, path, _| {
            assert_eq!(host, "music.163.com");
            if path.starts_with("/api/search/get/web?") {
                Some(r#"{"result":{"songs":[{"id":10,"name":"晴天","artists":[{"name":"翻唱者"}]},{"id":11,"name":"晴天","artists":[{"name":"周杰伦"}]}]}}"#.as_bytes().to_vec())
            } else {
                assert_eq!(path, "/api/song/lyric?id=11&lv=1&tv=1&yv=1");
                Some(r#"{"lrc":{"lyric":"[00:01.00]記得你"}}"#.as_bytes().to_vec())
            }
        });
        assert_eq!(status, LyricsStatus::Synced);
        assert_eq!(lines[0].text, "记得你");
        assert_eq!(cache.as_deref(), Some("[00:01.00]記得你"));
    }

    #[test]
    fn qq_base64_and_lrclib_follow_priority_and_display_preference() {
        use base64::{engine::general_purpose::STANDARD, Engine as _};

        let mut track = chinese_track();
        track.simplified = false;
        let qq_fetch = |host: &str, path: &str, headers: &str| {
            match host {
            "music.163.com" => None,
            "c.y.qq.com" if path.starts_with("/soso/fcgi-bin/search_cp?") => Some(
                r#"{"data":{"song":{"list":[{"songname":"晴天","songmid":"abc123","singer":[{"name":"周杰倫"}]}]}}}"#.as_bytes().to_vec(),
            ),
            "c.y.qq.com" => {
                assert!(headers.contains("Referer: https://y.qq.com/"));
                assert!(path.ends_with("songmid=abc123"));
                Some(serde_json::to_vec(&serde_json::json!({
                    "lyric": STANDARD.encode("[00:01.00]終於")
                })).unwrap())
            }
            _ => panic!("unexpected fallback {host}"),
        }
        };
        assert_eq!(fetch_online(&track, qq_fetch).1[0].text, "終於");
        assert_eq!(
            fetch_online(&track, |host, _, _| if host == "lrclib.net" {
                Some(br#"{"syncedLyrics":"[00:01.00]A"}"#.to_vec())
            } else {
                None
            })
            .0,
            LyricsStatus::Synced
        );
    }

    fn chinese_track() -> Track {
        Track {
            title: "晴天".into(),
            artist: "周杰倫".into(),
            album: "葉惠美".into(),
            online: true,
            simplified: true,
        }
    }

    #[test]
    fn lrc_expands_and_orders_timestamps_with_both_precisions() {
        let lines = parse_lrc("\u{feff}[ti:Song]\n[ar:Artist]\n[00:12.00][01:05.501] Chorus \n[00:02.12] 中文 [echo]\n[00:99.00] invalid\n[00:09.11] ");
        let actual: Vec<_> = lines
            .iter()
            .map(|line| (line.time_ms, line.text.as_str()))
            .collect();
        assert_eq!(
            actual,
            [(2120, "中文 [echo]"), (12000, "Chorus"), (65501, "Chorus")]
        );
        assert!(
            parse_lrc("[offset:25]\n[1:2.10]bad\n[18446744073709551615:00.00]overflow").is_empty()
        );
    }

    #[test]
    fn active_index_handles_boundaries_and_duplicate_timestamps() {
        let lines = parse_lrc("[00:01.00]A\n[00:02.00]B\n[00:02.00]C\n[00:03.000]D");
        for (pos, expected) in [
            (0, None),
            (999, None),
            (1000, Some(0)),
            (1999, Some(0)),
            (2000, Some(2)),
            (u64::MAX, Some(3)),
        ] {
            assert_eq!(active_lyric_index(&lines, pos), expected);
        }
        assert_eq!(active_lyric_index(&[], 5000), None);
    }

    #[test]
    fn decorated_player_metadata_uses_the_canonical_lyric_key() {
        let mut snapshot = RuntimeSnapshot::with_config(xz_core::AppConfig::default());
        snapshot.media.title = " Song - 网易云音乐 ".into();
        snapshot.media.artist = "Artist - QQ音乐".into();
        snapshot.media.source_app = "cloudmusic.exe".into();
        let track = Track::current(&snapshot);
        assert_eq!(track_key(&track.title, &track.artist), "Song - Artist");
        assert_eq!(
            track.request_path(),
            "/api/get?track_name=Song&artist_name=Artist&album_name="
        );
        snapshot.media.title = "Song".into();
        snapshot.media.artist = "Artist".into();
        assert!(track.matches(&snapshot));
    }

    #[test]
    fn cache_key_is_one_safe_component_and_keeps_non_ascii_identity() {
        use std::path::Path;
        for key in [
            "",
            "CON",
            "../..\\NUL:恶意.? ",
            "\\?\\C:\\dir",
            &"a".repeat(1000),
        ] {
            let name = cache_filename(key);
            assert_eq!(Path::new(&name).components().count(), 1);
            let stem = name.strip_suffix(".lrc").unwrap();
            assert!(stem
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')));
            assert!(name.len() <= 75);
        }
        assert_ne!(cache_filename("歌一"), cache_filename("歌二"));
        assert_ne!(cache_filename("a/b"), cache_filename("a\\b"));
        assert_eq!(track_key(" Song ", " Artist "), "Song - Artist");
        assert_eq!(track_key(" ", "Artist"), "");
        assert_eq!(url_encode("空 &?#/%"), "%E7%A9%BA%20%26%3F%23%2F%25");
    }

    #[test]
    fn lrclib_response_handles_instrumental_missing_and_synced_lyrics() {
        let (status, lines, cache) =
            decode_response(br#"{"instrumental":true,"syncedLyrics":"[00:01.01]A"}"#);
        assert_eq!(status, LyricsStatus::Instrumental);
        assert!(lines.is_empty() && cache.is_none());
        for body in [
            br#"{"instrumental":false,"syncedLyrics":null,"plainLyrics":null}"#.as_slice(),
            br#"{"syncedLyrics":"[ti:]","plainLyrics":"Words with no timing"}"#,
            br#"{"syncedLyrics":""}"#,
            b"invalid",
        ] {
            assert_eq!(
                decode_response(body),
                (LyricsStatus::Unavailable, Vec::new(), None)
            );
        }
        let (status, lines, cache) = decode_response(br#"{"syncedLyrics":"[00:01.01]A"}"#);
        assert_eq!(status, LyricsStatus::Synced);
        assert_eq!(lines[0].time_ms, 1010);
        assert_eq!(cache.as_deref(), Some("[00:01.01]A"));
    }

    #[test]
    fn multilingual_japanese_and_english_lyrics_match_fuzzy_and_preserve_kanji() {
        // Japanese song with TV-size suffix and Chinese translation rail:
        // Japanese kanji like 夢 / 桜 / 聴く must NOT be mangled by Traditional->Simplified Chinese.
        let jp_track = Track {
            title: "アイドル (TV Size)".into(),
            artist: "YOASOBI - Topic".into(),
            album: "".into(),
            online: true,
            simplified: true,
        };
        let (status, lines, cache) = fetch_online(&jp_track, |host, path, _| {
            if host == "music.163.com" && path.starts_with("/api/search/get/web?") {
                Some(
                    r#"{"result":{"songs":[{"id":99,"name":"アイドル","artists":[{"name":"YOASOBI"}]}]}}"#
                        .as_bytes()
                        .to_vec(),
                )
            } else if host == "music.163.com" && path.starts_with("/api/song/lyric?id=99") {
                Some(
                    r#"{"lrc":{"lyric":"[00:01.00]無敵の笑顔で荒らすメディア"},"tlyric":{"lyric":"[00:01.00]以無敵的笑容席捲媒體"}}"#
                        .as_bytes()
                        .to_vec(),
                )
            } else {
                None
            }
        });
        assert_eq!(status, LyricsStatus::Synced);
        assert_eq!(lines[0].text, "無敵の笑顔で荒らすメディア");
        assert_eq!(
            lines[0].translation.as_deref(),
            Some("以无敌的笑容席卷媒体")
        );
        // Cache roundtrip preserves bilingual translation rail
        let reparsed = parse_lrc(cache.as_deref().unwrap());
        assert_eq!(
            reparsed[0].translation.as_deref(),
            Some("以無敵的笑容席捲媒體")
        );

        // English track where NetEase/QQ/LRCLIB-get miss and LRCLIB /api/search succeeds
        let en_track = Track {
            title: "Blinding Lights (Official Audio)".into(),
            artist: "The Weeknd".into(),
            album: "Unknown Single".into(),
            online: true,
            simplified: true,
        };
        let (status, lines, _) = fetch_online(&en_track, |host, path, _| {
            if host == "lrclib.net" && path.starts_with("/api/search?") {
                Some(
                    r#"[{"trackName":"Blinding Lights","artistName":"The Weeknd","syncedLyrics":"[00:05.00]I've been tryna call"}]"#
                        .as_bytes()
                        .to_vec(),
                )
            } else {
                None
            }
        });
        assert_eq!(status, LyricsStatus::Synced);
        assert_eq!(lines[0].text, "I've been tryna call");
    }

    #[test]
    fn parses_netease_yrc_and_enhanced_lrc_word_timings_with_cache_and_offset_sync() {
        // 1. NetEase YRC with metadata JSON line, bilingual translation, offset shift, and Traditional->Simplified sync.
        let track = Track {
            title: "七里香".into(),
            artist: "周杰伦".into(),
            album: "".into(),
            online: true,
            simplified: true,
        };
        let (status, lines, cache) = fetch_online(&track, |host, path, _| {
            if host == "music.163.com" && path.starts_with("/api/search/get/web?") {
                Some(
                    r#"{"result":{"songs":[{"id":77,"name":"七里香","artists":[{"name":"周杰伦"}]}]}}"#
                        .as_bytes()
                        .to_vec(),
                )
            } else if host == "music.163.com" && path.starts_with("/api/song/lyric?id=77") {
                Some(
                    r#"{"yrc":{"lyric":"{\"t\":0,\"c\":[{\"tx\":\"词: 方文山\"}]}\n[1000,1500](1000,500,0)窗(1500,500,0)外(2000,500,0)麻雀"},"lrc":{"lyric":"[00:01.00]窗外麻雀"},"tlyric":{"lyric":"[00:01.00]Sparrows outside"}}"#
                        .as_bytes()
                        .to_vec(),
                )
            } else {
                None
            }
        });
        assert_eq!(status, LyricsStatus::Synced);
        assert_eq!(lines.len(), 1);
        // Raw YRC timings remain unshifted in LyricsSnapshot (offset_ms is applied live by lyric_position_ms).
        assert_eq!(lines[0].time_ms, 1000);
        assert_eq!(lines[0].text, "窗外麻雀");
        assert_eq!(lines[0].translation.as_deref(), Some("Sparrows outside"));
        assert_eq!(lines[0].words.len(), 3);
        assert_eq!(lines[0].words[0].start_ms, 1000);
        assert_eq!(lines[0].words[0].duration_ms, 500);
        assert_eq!(lines[0].words[2].text, "麻雀");
        assert!(lines[0].has_word_timings());
        assert!((lines[0].word_progress_ratio(1500).unwrap() - 0.25).abs() < 0.05);

        // Cache round-trip preserves YRC word timings and translation.
        let reparsed = parse_lrc(cache.as_deref().unwrap());
        assert_eq!(reparsed.len(), 1);
        assert_eq!(reparsed[0].words.len(), 3);
        assert_eq!(reparsed[0].translation.as_deref(), Some("Sparrows outside"));

        // 2. Enhanced LRC `<mm:ss.xx>` word timings.
        let enh = parse_lrc("[00:10.00]<00:10.00>Hel<00:10.40>lo <00:10.90>World");
        assert_eq!(enh.len(), 1);
        assert_eq!(enh[0].text, "Hello World");
        assert_eq!(enh[0].words.len(), 3);
        assert_eq!(enh[0].words[0].start_ms, 10_000);
        assert_eq!(enh[0].words[0].duration_ms, 400);
        assert_eq!(enh[0].words[1].text, "lo ");
        assert_eq!(enh[0].words[2].start_ms, 10_900);
    }
}

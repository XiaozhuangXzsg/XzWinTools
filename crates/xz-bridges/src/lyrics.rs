use std::{
    fmt::Write as _,
    fs::{self, File, OpenOptions},
    io::{Read, Write as _},
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::Duration,
};

use xz_core::{LyricLine, LyricsSnapshot, LyricsStatus, RuntimeSnapshot};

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

pub fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    for row in raw.trim_start_matches('\u{feff}').lines() {
        let mut text = row.trim();
        let mut times = Vec::new();
        while let Some((tag, rest)) = text.strip_prefix('[').and_then(|s| s.split_once(']')) {
            if let Some(time) = timestamp_ms(tag) {
                times.push(time);
            } else if !times.is_empty() {
                break;
            }
            text = rest.trim_start();
        }
        if !text.is_empty() {
            lines.extend(times.into_iter().map(|time_ms| LyricLine {
                time_ms,
                text: text.to_owned(),
            }));
        }
    }
    lines.sort_by_key(|line| line.time_ms);
    lines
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
    std::env::var_os("APPDATA")
        .filter(|path| !path.is_empty())
        .map_or_else(
            || xz_core::config_path().with_file_name("lyrics"),
            |root| PathBuf::from(root).join("XzIsland").join("lyrics"),
        )
}

fn read_cache(path: &Path) -> Vec<LyricLine> {
    let mut raw = String::new();
    File::open(path)
        .and_then(|file| {
            file.take(MAX_LYRIC_BYTES as u64 + 1)
                .read_to_string(&mut raw)
        })
        .ok()
        .filter(|size| *size <= MAX_LYRIC_BYTES)
        .map_or_else(Vec::new, |_| parse_lrc(&raw))
}

fn save_cache(path: &Path, lrc: &str) {
    let Some(dir) = path.parent() else { return };
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let Ok(mut file) = OpenOptions::new().write(true).create_new(true).open(&temp) else {
        return;
    };
    let written = file.write_all(lrc.as_bytes());
    drop(file);
    if written.and_then(|()| fs::rename(&temp, path)).is_err() {
        let _ = fs::remove_file(temp);
    }
}

#[derive(PartialEq, Eq)]
struct Track {
    title: String,
    artist: String,
    album: String,
    online: bool,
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
        }
    }

    fn matches(&self, s: &RuntimeSnapshot) -> bool {
        *self == Self::current(s)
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

fn decode_response(body: &[u8]) -> (LyricsStatus, Vec<LyricLine>, Option<String>) {
    if let Ok(record) = serde_json::from_slice::<serde_json::Value>(body) {
        if record["instrumental"].as_bool() == Some(true) {
            return (LyricsStatus::Instrumental, Vec::new(), None);
        }
        if let Some(lrc) = record["syncedLyrics"].as_str() {
            let lines = parse_lrc(lrc);
            if !lines.is_empty() {
                return (LyricsStatus::Synced, lines, Some(lrc.to_owned()));
            }
        }
        // Plain lyrics have no playback timestamps.
    }
    (LyricsStatus::Unavailable, Vec::new(), None)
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
                        };
                        return true;
                    }
                }
            }
            false
        };
        let mut previous: Option<Track> = None;
        loop {
            thread::sleep(Duration::from_millis(350));
            let Some(shared) = runtime.upgrade() else {
                break;
            };
            let (track, legacy_key) = {
                let Ok(snapshot) = shared.lock() else {
                    break;
                };
                if previous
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
            let key = track_key(&track.title, &track.artist);
            if key.is_empty() {
                publish(&track, &key, LyricsStatus::Idle, Vec::new());
            } else {
                let path = dir.join(cache_filename(&key));
                let mut lines = read_cache(&path);
                if lines.is_empty() && legacy_key != key && !legacy_key.is_empty() {
                    lines = read_cache(&dir.join(cache_filename(&legacy_key)));
                }
                if !lines.is_empty() {
                    publish(&track, &key, LyricsStatus::Synced, lines);
                } else if track.online && publish(&track, &key, LyricsStatus::Loading, Vec::new()) {
                    let (status, lines, lrc) = get(&track.request_path())
                        .map_or((LyricsStatus::Unavailable, Vec::new(), None), |body| {
                            decode_response(&body)
                        });
                    if let Some(lrc) = lrc {
                        save_cache(&path, &lrc);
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
fn get(_: &str) -> Option<Vec<u8>> {
    None
}

#[cfg(windows)]
use winhttp::get;

#[cfg(windows)]
mod winhttp {
    use super::MAX_LYRIC_BYTES;
    use std::{
        ffi::c_void,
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

    pub(super) fn get(path: &str) -> Option<Vec<u8>> {
        let mut dll_path = [0_u16; 260];
        let len =
            unsafe { GetSystemDirectoryW(dll_path.as_mut_ptr(), dll_path.len() as u32) } as usize;
        if len == 0 || len >= dll_path.len() {
            return None;
        }
        let mut dll_path = dll_path[..len].to_vec();
        dll_path.extend("\\winhttp.dll".encode_utf16().chain([0]));
        let module = unsafe { LoadLibraryW(PCWSTR(dll_path.as_ptr())) };
        if module.is_invalid() {
            return None;
        }
        let library = Library(module);
        let null_wide = PCWSTR::null();
        let object: Vec<u16> = path.encode_utf16().chain([0]).collect();
        // The exports use WinHTTP's system ABI and the handles drop before the DLL.
        unsafe {
            macro_rules! symbol {
                ($name:literal, $sig:ty) => {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $sig>(
                        GetProcAddress(library.0, s!($name))?,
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
                    w!("XzIsland/2.6"),
                    ACCESS_TYPE_AUTOMATIC_PROXY,
                    null_wide,
                    null_wide,
                    0,
                ),
                close,
            )?;
            if !timeouts(session.0, 4000, 4000, 4000, 4000).as_bool() {
                return None;
            }
            let connection = Handle::new(connect(session.0, w!("lrclib.net"), 443, 0), close)?;
            let request = Handle::new(
                request(
                    connection.0,
                    w!("GET"),
                    PCWSTR(object.as_ptr()),
                    null_wide,
                    null_wide,
                    ptr::null(),
                    FLAG_SECURE,
                ),
                close,
            )?;
            let start = Instant::now();
            if !send(request.0, null_wide, 0, ptr::null_mut(), 0, 0, 0).as_bool()
                || !receive(request.0, ptr::null_mut()).as_bool()
            {
                return None;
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
                || status != 200
            {
                return None;
            }
            let mut body = Vec::new();
            let mut buffer = [0_u8; 8192];
            loop {
                let mut count = 0;
                if start.elapsed() >= Duration::from_secs(16)
                    || !available(request.0, &mut count).as_bool()
                {
                    return None;
                }
                if count == 0 {
                    return Some(body);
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
                    return None;
                }
                if received == 0 {
                    return Some(body);
                }
                if body.len() + received as usize > MAX_LYRIC_BYTES {
                    return None;
                }
                body.extend_from_slice(&buffer[..received as usize]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrc_expands_and_orders_timestamps_with_both_precisions() {
        let lines = parse_lrc("\u{feff}[ti:Song]\r\n[ar:Artist]\n[00:12.00][01:05.501] Chorus \n[00:02.12] 中文 [echo]\n[00:99.00] invalid\n[00:09.11] ");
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
}

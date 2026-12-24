use crate::{MediaCommand, SharedRuntime};
#[cfg(any(test, windows))]
use std::time::Instant;

#[derive(Clone)]
pub struct MediaController {
    commands: std::sync::mpsc::SyncSender<MediaCommand>,
}

impl MediaController {
    pub fn send(&self, cmd: MediaCommand) {
        let _ = self.commands.try_send(cmd);
    }
}

pub fn start_media_worker(runtime: SharedRuntime) -> MediaController {
    let (commands, receiver) = std::sync::mpsc::sync_channel(16);
    #[cfg(windows)]
    std::thread::spawn(move || native::run(runtime, receiver));
    #[cfg(not(windows))]
    drop((runtime, receiver));
    MediaController { commands }
}

#[cfg(any(test, windows))]
fn clamp_session_index(index: usize, len: usize) -> Option<usize> {
    len.checked_sub(1).map(|last| index.min(last))
}

#[cfg(any(test, windows))]
fn cycle_session_index(index: usize, delta: isize, len: usize) -> Option<usize> {
    let index = clamp_session_index(index, len)?;
    // Widen before adding so both signed extremes and any supported index fit.
    Some((index as i128 + delta as i128).rem_euclid(len as i128) as usize)
}

#[cfg(any(test, windows))]
fn remaining_seconds(deadline: Instant, now: Instant) -> u32 {
    let remaining = deadline.saturating_duration_since(now);
    u32::try_from(remaining.as_secs() + u64::from(remaining.subsec_nanos() != 0))
        .unwrap_or(u32::MAX)
}

#[cfg(any(test, windows))]
fn timeline_position(position: f64, duration: f64, sample_age: f64, playback_rate: f64) -> f64 {
    let position = position + sample_age * playback_rate;
    if duration > 0.0 {
        position.clamp(0.0, duration)
    } else {
        position.max(0.0)
    }
}

/// Picks the best currently playing SMTC session when the user hasn't manually pinned one:
/// dedicated music players (QQ Music, NetEase, Spotify, Apple Music...) outrank browser video tabs
/// (Bilibili / YouTube), while preserving the previous active session on ties.
#[cfg(any(test, windows))]
fn select_preferred_playing_session<T>(
    sessions: &[T],
    previous_index: Option<usize>,
    inspect: impl Fn(&T) -> (bool, &str),
) -> Option<usize> {
    let mut best: Option<(usize, xz_core::MediaSourceTier, bool)> = None;
    for (idx, row) in sessions.iter().enumerate() {
        let (playing, source) = inspect(row);
        if !playing {
            continue;
        }
        let tier = xz_core::classify_media_source(source);
        let is_prev = previous_index == Some(idx);
        let better = match best {
            None => true,
            Some((_, best_tier, best_prev)) => {
                tier > best_tier || (tier == best_tier && is_prev && !best_prev)
            }
        };
        if better {
            best = Some((idx, tier, is_prev));
        }
    }
    best.map(|(idx, _, _)| idx)
}

#[cfg(test)]
#[test]
fn preferred_playing_session_prioritizes_qq_music_over_browser_video() {
    let sessions = [
        (true, "msedge.exe"),
        (true, "QQMusic.exe"),
        (false, "cloudmusic.exe"),
    ];
    // Even if Edge was previously active, playing QQ Music wins priority.
    assert_eq!(
        select_preferred_playing_session(&sessions, Some(0), |s| *s),
        Some(1)
    );
    // When QQ Music pauses, active Edge video takes over seamlessly.
    let paused_music = [
        (true, "msedge.exe"),
        (false, "QQMusic.exe"),
        (false, "cloudmusic.exe"),
    ];
    assert_eq!(
        select_preferred_playing_session(&paused_music, Some(1), |s| *s),
        Some(0)
    );
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::{
        ffi::c_void,
        ptr::null_mut,
        sync::mpsc::{Receiver, RecvTimeoutError},
        time::{Duration, SystemTime, UNIX_EPOCH},
    };
    use windows::{
        core::{IInspectable, IInspectable_Vtbl, IUnknown, Interface, Result, Type, HRESULT},
        Foundation::{AsyncStatus, IAsyncOperation},
        Media::Control::{
            GlobalSystemMediaTransportControlsSession as Session,
            GlobalSystemMediaTransportControlsSessionManager as Manager,
            GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
            GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
        },
        Storage::Streams::DataReader,
    };

    fn await_op_timeout<T: windows::core::RuntimeType>(
        op: IAsyncOperation<T>,
        timeout: Duration,
    ) -> Option<T> {
        let deadline = Instant::now() + timeout;
        loop {
            match op.Status().ok()? {
                AsyncStatus::Completed => return op.GetResults().ok(),
                AsyncStatus::Canceled | AsyncStatus::Error => return None,
                AsyncStatus::Started => {
                    if Instant::now() >= deadline {
                        let _ = op.Cancel();
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(8));
                }
                _ => return None,
            }
        }
    }
    use xz_core::{MediaPositionSample, MediaSessionSummary, MediaSnapshot};

    const TICKS: f64 = 10_000_000.0;

    struct TrackedSession {
        session: Session,
        identity: Option<IUnknown>,
        summary: MediaSessionSummary,
        deadline: Option<Instant>,
        last_props_at: Option<Instant>,
        last_playing: bool,
    }

    fn resolve_active_session_index(
        selected: Option<usize>,
        selected_is_playing: bool,
        preferred_playing: Option<usize>,
        current_session: Option<usize>,
        previous_index: Option<usize>,
    ) -> (usize, bool) {
        // 手动点选的会话一旦暂停且存在其他正在播放的高优会话（如 QQ 音乐起播），自动释放手选锁死
        if let Some(sel) = selected {
            if !selected_is_playing {
                if let Some(pref) = preferred_playing {
                    if pref != sel {
                        return (pref, true);
                    }
                }
            }
            return (sel, false);
        }
        let idx = preferred_playing
            .or(current_session)
            .or(previous_index)
            .unwrap_or(0);
        (idx, false)
    }

    type GetObject = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT;

    // windows 0.58 gates the collection projection behind Foundation_Collections.
    // Mirror the WinRT ABI prefixes for GetSessions and its IVectorView<Session>.
    #[repr(C)]
    struct ManagerVtable {
        base: IInspectable_Vtbl,
        get_current_session: GetObject,
        get_sessions: GetObject,
    }

    #[repr(C)]
    struct SessionViewVtable {
        base: IInspectable_Vtbl,
        get_at: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT,
        size: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    }

    fn enumerate(manager: &Manager) -> Result<Vec<Session>> {
        // The manager owns its default interface. GetSessions and GetAt each
        // return an owned interface pointer that from_abi checks and adopts.
        unsafe {
            let vtable = &*manager.as_raw().cast::<*const ManagerVtable>().read();
            let mut raw_view = null_mut();
            (vtable.get_sessions)(manager.as_raw(), &mut raw_view).ok()?;
            let view = IInspectable::from_abi(raw_view)?;
            let vtable = &*view.as_raw().cast::<*const SessionViewVtable>().read();
            let mut count = 0;
            (vtable.size)(view.as_raw(), &mut count).ok()?;
            (0..count)
                .map(|index| {
                    let mut session = null_mut();
                    (vtable.get_at)(view.as_raw(), index, &mut session).ok()?;
                    Session::from_abi(session)
                })
                .collect()
        }
    }

    fn update_sessions(
        tracked: &mut Vec<TrackedSession>,
        sessions: Vec<Session>,
        next_id: &mut u64,
    ) {
        let mut sessions: Vec<_> = sessions
            .into_iter()
            .map(|session| {
                let identity = session.cast::<IUnknown>().ok();
                (session, identity)
            })
            .collect();
        // Preserve the published order when Windows changes its enumeration order.
        tracked.retain_mut(|row| {
            let Some(index) = sessions.iter().position(|(session, identity)| {
                row.session.as_raw() == session.as_raw()
                    || row
                        .identity
                        .as_ref()
                        .zip(identity.as_ref())
                        .is_some_and(|(old, new)| old.as_raw() == new.as_raw())
            }) else {
                return false;
            };
            (row.session, row.identity) = sessions.remove(index);
            true
        });
        for (session, identity) in sessions {
            let id = format!("s{next_id:x}");
            *next_id += 1;
            tracked.push(TrackedSession {
                session,
                identity,
                summary: MediaSessionSummary {
                    id,
                    ..Default::default()
                },
                deadline: None,
                last_props_at: None,
                last_playing: false,
            });
        }
    }

    pub(super) fn run(runtime: SharedRuntime, receiver: Receiver<MediaCommand>) {
        let Ok(_apartment) = crate::Apartment::enter() else {
            return;
        };
        let mut manager = None;
        let mut previous = (MediaSnapshot::default(), MediaPositionSample::default());
        let mut previous_id = String::new();
        let mut thumb_retries: u8 = 0;
        let mut enum_failures: u32 = 0;
        let mut sessions: Vec<TrackedSession> = Vec::new();
        let mut next_id = 1;
        let mut active_index = 0;
        let mut manually_selected = None;
        let mut seek_hold: Option<(Instant, f64)> = None;
        let mut command = None;
        loop {
            match command {
                Some(MediaCommand::SelectSession(index)) => {
                    if let Some(index) = clamp_session_index(index, sessions.len()) {
                        manually_selected = Some(sessions[index].summary.id.clone());
                    }
                }
                Some(MediaCommand::CycleSession(delta)) => {
                    if let Some(index) = cycle_session_index(active_index, delta, sessions.len()) {
                        manually_selected = Some(sessions[index].summary.id.clone());
                    }
                }
                Some(command) => {
                    if let Some(row) = sessions.get_mut(active_index) {
                        match command {
                            MediaCommand::SetSleepTimer(seconds) => {
                                row.deadline = seconds.and_then(|seconds| {
                                    Instant::now()
                                        .checked_add(Duration::from_secs(u64::from(seconds)))
                                });
                                if let Ok(mut snapshot) = runtime.lock() {
                                    snapshot.sleep_timer_remaining_sec = seconds;
                                }
                            }
                            MediaCommand::ActivateSourceApp => {
                                activate_source_app(&row.summary.source_app)
                            }
                            MediaCommand::Seek(seconds) if seconds.is_finite() => {
                                let clamped = seconds.max(0.0);
                                let ok = apply(&row.session, MediaCommand::Seek(clamped))
                                    .unwrap_or(false);
                                if ok {
                                    let now_seek = Instant::now();
                                    let dur = previous.0.duration_sec;
                                    let target = if dur > 0.0 { clamped.min(dur) } else { clamped };
                                    previous.0.position_sec = target;
                                    previous.1.position_sampled_at = Some(now_seek);
                                    seek_hold =
                                        Some((now_seek + Duration::from_millis(1200), target));
                                    if let Ok(mut snapshot) = runtime.lock() {
                                        snapshot.media.position_sec = target;
                                        snapshot.system.media_position.position_sampled_at =
                                            Some(now_seek);
                                    }
                                }
                            }
                            _ => {
                                let _ = apply(&row.session, command);
                            }
                        }
                    }
                }
                None => {}
            }
            if manager.is_none() {
                manager = Manager::RequestAsync()
                    .ok()
                    .and_then(|op| await_op_timeout(op, Duration::from_millis(1200)));
            }
            if let Some(res) = manager.as_ref().map(enumerate) {
                match res {
                    Ok(current) => {
                        enum_failures = 0;
                        update_sessions(&mut sessions, current, &mut next_id);
                    }
                    Err(_) => {
                        enum_failures = enum_failures.saturating_add(1);
                        if enum_failures >= 3 {
                            manager = None;
                            enum_failures = 0;
                            // SMTC 异常重置时清空旧会话，防止持续发布陈旧曲目
                            sessions.clear();
                            manually_selected = None;
                        }
                    }
                }
            }

            for row in &mut sessions {
                if row
                    .deadline
                    .is_some_and(|deadline| deadline <= Instant::now())
                {
                    row.deadline = None;
                    let paused = row
                        .session
                        .TryPauseAsync()
                        .ok()
                        .and_then(|op| await_op_timeout(op, Duration::from_millis(800)))
                        .unwrap_or(false);
                    if !paused && is_playing(&row.session) {
                        let _ = row
                            .session
                            .TryTogglePlayPauseAsync()
                            .ok()
                            .and_then(|op| await_op_timeout(op, Duration::from_millis(800)));
                    }
                }
            }
            // 第一遍：仅轻量读取全部会话的播放态与来源应用，避免后台挂起会话阻塞主循环
            let poll_now = Instant::now();
            for row in &mut sessions {
                let session = &row.session;
                row.summary.is_playing = is_playing(session);
                if row.summary.source_app.is_empty() || row.summary.is_playing != row.last_playing {
                    if let Ok(source) = session.SourceAppUserModelId() {
                        row.summary.source_app = source.to_string_lossy();
                    }
                }
            }

            let selected = manually_selected
                .as_ref()
                .and_then(|id| sessions.iter().position(|row| row.summary.id == *id));
            if selected.is_none() {
                manually_selected = None;
            }
            let selected_is_playing = selected
                .and_then(|idx| sessions.get(idx))
                .is_some_and(|row| row.summary.is_playing);
            let previous_index = sessions
                .iter()
                .position(|row| row.summary.id == previous_id);
            let preferred_playing =
                select_preferred_playing_session(&sessions, previous_index, |row| {
                    (row.summary.is_playing, row.summary.source_app.as_str())
                });
            let current_session = manager
                .as_ref()
                .and_then(|m| m.GetCurrentSession().ok())
                .and_then(|cur| cur.cast::<IUnknown>().ok())
                .and_then(|cur| {
                    sessions.iter().position(|row| {
                        row.identity
                            .as_ref()
                            .is_some_and(|id| id.as_raw() == cur.as_raw())
                    })
                });
            let (resolved_idx, release_manual) = resolve_active_session_index(
                selected,
                selected_is_playing,
                preferred_playing,
                current_session,
                previous_index,
            );
            if release_manual {
                manually_selected = None;
            }
            active_index = resolved_idx;

            // 第二遍：活跃会话每轮实时读取属性；非活跃静态会话降频至每 5s 刷新（且缩短超时防阻塞）
            let mut active_properties: Option<Properties> = None;
            for (idx, row) in sessions.iter_mut().enumerate() {
                let is_active = idx == active_index;
                let state_flipped = row.summary.is_playing != row.last_playing;
                row.last_playing = row.summary.is_playing;
                let bg_due = row.last_props_at.is_none_or(|t| {
                    poll_now.saturating_duration_since(t) >= Duration::from_secs(5)
                });
                if is_active || state_flipped || bg_due {
                    let timeout = if is_active {
                        Duration::from_millis(600)
                    } else {
                        Duration::from_millis(200)
                    };
                    let props = row
                        .session
                        .TryGetMediaPropertiesAsync()
                        .ok()
                        .and_then(|op| await_op_timeout(op, timeout));
                    // 仅当成功拿到属性或此前已有标题时才进入 5s 冷却，首次超时不惩罚 5 秒空白
                    if props.is_some() || !row.summary.title.is_empty() {
                        row.last_props_at = Some(poll_now);
                    }
                    if let Some(properties) = &props {
                        row.summary.title =
                            properties.Title().unwrap_or_default().to_string_lossy();
                        row.summary.artist =
                            properties.Artist().unwrap_or_default().to_string_lossy();
                    }
                    if is_active {
                        active_properties = props;
                    }
                }
            }
            let active = sessions.get(active_index);
            let (mut next, mut position_sample) = match active {
                Some(row) => {
                    let previous = (row.summary.id == previous_id).then_some(&previous);
                    read_session(
                        row,
                        active_properties.as_ref(),
                        previous,
                        &mut thumb_retries,
                    )
                }
                None => {
                    thumb_retries = 0;
                    Default::default()
                }
            };
            let now = Instant::now();
            if let Some((until, target)) = seek_hold {
                if now < until && active.is_some_and(|row| row.summary.id == previous_id) {
                    if (next.position_sec - target).abs() > 1.5 {
                        next.position_sec = target;
                        position_sample.position_sampled_at = Some(now);
                    } else {
                        seek_hold = None;
                    }
                } else {
                    seek_hold = None;
                }
            }
            let remaining = active
                .and_then(|row| row.deadline)
                .map(|deadline| remaining_seconds(deadline, now));
            let summaries = sessions.iter().map(|row| row.summary.clone()).collect();
            {
                let Ok(mut snapshot) = runtime.lock() else {
                    return;
                };
                if snapshot.media != next {
                    snapshot.media.clone_from(&next);
                }
                snapshot.system.media_position = position_sample;
                snapshot.media_sessions = summaries;
                snapshot.active_media_session = active_index;
                snapshot.sleep_timer_remaining_sec = remaining;
                if !next.is_playing {
                    snapshot.audio_peak = 0.0;
                }
            }
            previous = (next, position_sample);
            previous_id = active.map_or_else(String::new, |row| row.summary.id.clone());
            let wait = sessions
                .iter()
                .filter_map(|row| row.deadline)
                .map(|deadline| deadline.saturating_duration_since(now))
                .min()
                .unwrap_or(Duration::MAX)
                .min(Duration::from_millis(650));
            command = match receiver.recv_timeout(wait) {
                Ok(command) => Some(command),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
        }
    }

    fn apply(session: &Session, cmd: MediaCommand) -> Result<bool> {
        let timeout = Duration::from_millis(800);
        match cmd {
            MediaCommand::TogglePlayPause => {
                Ok(await_op_timeout(session.TryTogglePlayPauseAsync()?, timeout).unwrap_or(false))
            }
            MediaCommand::Next => {
                Ok(await_op_timeout(session.TrySkipNextAsync()?, timeout).unwrap_or(false))
            }
            MediaCommand::Previous => {
                Ok(await_op_timeout(session.TrySkipPreviousAsync()?, timeout).unwrap_or(false))
            }
            MediaCommand::Seek(seconds) if seconds.is_finite() => {
                let timeline = session.GetTimelineProperties()?;
                let start = timeline.StartTime()?.Duration;
                let end = timeline.EndTime()?.Duration.max(start);
                let position = start.saturating_add((seconds.max(0.0) * TICKS).round() as i64);
                Ok(await_op_timeout(
                    session.TryChangePlaybackPositionAsync(position.clamp(start, end))?,
                    timeout,
                )
                .unwrap_or(false))
            }
            MediaCommand::Seek(_)
            | MediaCommand::SelectSession(_)
            | MediaCommand::CycleSession(_)
            | MediaCommand::SetSleepTimer(_)
            | MediaCommand::ActivateSourceApp => Ok(false),
        }
    }

    fn is_playing(session: &Session) -> bool {
        session
            .GetPlaybackInfo()
            .and_then(|info| info.PlaybackStatus())
            .is_ok_and(|status| status == Status::Playing)
    }

    fn activate_source_app(source: &str) {
        use windows::{
            core::PWSTR,
            Win32::{
                Foundation::{CloseHandle, BOOL, HWND, LPARAM},
                Storage::Packaging::Appx::GetApplicationUserModelId,
                System::Threading::{
                    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
                    PROCESS_QUERY_LIMITED_INFORMATION,
                },
                UI::WindowsAndMessaging::{
                    EnumWindows, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
                    SetForegroundWindow, ShowWindowAsync, SW_RESTORE,
                },
            },
        };

        struct Search<'a> {
            source: &'a str,
            window: HWND,
        }

        unsafe extern "system" fn find_window(window: HWND, data: LPARAM) -> BOOL {
            if !IsWindowVisible(window).as_bool() {
                return true.into();
            }
            let search = &mut *(data.0 as *mut Search<'_>);
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return true.into();
            };
            let mut app_id = [0u16; 256];
            let mut length = app_id.len() as u32;
            let has_app_id =
                GetApplicationUserModelId(process, &mut length, PWSTR(app_id.as_mut_ptr())).is_ok();
            let mut path = [0u16; 1024];
            length = path.len() as u32;
            let has_path = QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(path.as_mut_ptr()),
                &mut length,
            )
            .is_ok();
            let _ = CloseHandle(process);
            let matches_id = has_app_id
                && String::from_utf16_lossy(&app_id)
                    .trim_end_matches('\0')
                    .eq_ignore_ascii_case(search.source);
            let matches_exe = has_path && !search.source.contains('!') && {
                let path =
                    String::from_utf16_lossy(path.get(..length as usize).unwrap_or_default());
                let exe = path.rsplit('\\').next().unwrap_or(&path);
                let source = search
                    .source
                    .rsplit(['\\', '/'])
                    .next()
                    .unwrap_or(search.source);
                exe.eq_ignore_ascii_case(source)
                    || exe
                        .to_ascii_lowercase()
                        .strip_suffix(".exe")
                        .is_some_and(|stem| {
                            stem.eq_ignore_ascii_case(source)
                                || source
                                    .rsplit('.')
                                    .next()
                                    .is_some_and(|name| stem.eq_ignore_ascii_case(name))
                        })
            };
            if matches_id || matches_exe {
                search.window = window;
                return false.into();
            }
            true.into()
        }

        if source.is_empty() {
            return;
        }
        let mut search = Search {
            source,
            window: HWND::default(),
        };
        unsafe {
            let _ = EnumWindows(
                Some(find_window),
                LPARAM((&mut search as *mut Search<'_>) as isize),
            );
            if !search.window.0.is_null() {
                if IsIconic(search.window).as_bool() {
                    let _ = ShowWindowAsync(search.window, SW_RESTORE);
                }
                let _ = SetForegroundWindow(search.window);
            }
        }
    }

    fn read_artwork(
        same_track: Option<&MediaSnapshot>,
        retries: &mut u8,
        read: impl FnOnce() -> Vec<u8>,
    ) -> (std::sync::Arc<[u8]>, u64) {
        if let Some(old) = same_track.filter(|old| !old.thumbnail_bytes.is_empty()) {
            *retries = 0;
            let hash = if old.artwork_hash == 0 {
                xz_core::fnv1a_64(&old.thumbnail_bytes)
            } else {
                old.artwork_hash
            };
            return (std::sync::Arc::clone(&old.thumbnail_bytes), hash);
        }
        if same_track.is_none() {
            *retries = 0;
        } else if *retries >= 12 {
            return (std::sync::Arc::from([]), 0);
        } else {
            *retries += 1;
        }
        let bytes = read();
        if bytes.is_empty() {
            (std::sync::Arc::from([]), 0)
        } else {
            *retries = 0;
            let hash = xz_core::fnv1a_64(&bytes);
            (std::sync::Arc::from(bytes), hash)
        }
    }

    #[cfg(test)]
    #[test]
    fn artwork_resets_for_new_sessions_and_recovers_on_the_twelfth_retry() {
        let mut retries = 12;
        assert_eq!(
            read_artwork(None, &mut retries, Vec::new),
            (std::sync::Arc::from([]), 0)
        );
        assert_eq!(retries, 0);
        let old = MediaSnapshot::default();
        retries = 11;
        let bytes = vec![1u8, 2, 3];
        let hash = xz_core::fnv1a_64(&bytes);
        let arc_bytes: std::sync::Arc<[u8]> = std::sync::Arc::from(bytes.clone());
        assert_eq!(
            read_artwork(Some(&old), &mut retries, || bytes.clone()),
            (std::sync::Arc::clone(&arc_bytes), hash)
        );
        let old = MediaSnapshot {
            thumbnail_bytes: std::sync::Arc::clone(&arc_bytes),
            ..old
        };
        assert_eq!(
            read_artwork(Some(&old), &mut retries, || panic!()),
            (arc_bytes, hash)
        );
    }

    #[cfg(test)]
    #[test]
    fn manual_selection_releases_when_paused_and_another_source_plays() {
        // 手选会话 0 已暂停，而高优会话 1（如 QQ 音乐）正在播放 -> 自动释放手选锁死并切到 1
        assert_eq!(
            resolve_active_session_index(Some(0), false, Some(1), Some(0), Some(0)),
            (1, true)
        );
        // 手选会话 0 仍在播放 -> 尊重用户手选
        assert_eq!(
            resolve_active_session_index(Some(0), true, Some(1), Some(0), Some(0)),
            (0, false)
        );
        // 手选会话 0 已暂停且无其他播放源 -> 保持展示该暂停会话
        assert_eq!(
            resolve_active_session_index(Some(0), false, None, Some(0), Some(0)),
            (0, false)
        );
    }

    fn read_session(
        row: &TrackedSession,
        properties: Option<&Properties>,
        previous: Option<&(MediaSnapshot, MediaPositionSample)>,
        thumb_retries: &mut u8,
    ) -> (MediaSnapshot, MediaPositionSample) {
        let session = &row.session;
        let mut snapshot = MediaSnapshot {
            title: row.summary.title.clone(),
            artist: row.summary.artist.clone(),
            source_app: row.summary.source_app.clone(),
            is_playing: row.summary.is_playing,
            ..Default::default()
        };
        // 仅在 TryGetMediaPropertiesAsync 超时(None) 且曲目核心标识未变时沿用旧专辑名；切歌后不再串旧专辑名
        let same_core = previous.filter(|(old, _)| {
            old.title == snapshot.title
                && old.artist == snapshot.artist
                && old.source_app == snapshot.source_app
        });
        snapshot.album = match properties {
            Some(props) => props
                .AlbumTitle()
                .ok()
                .map(|album| album.to_string_lossy())
                .unwrap_or_default(),
            None => same_core.map_or_else(String::new, |(old, _)| old.album.clone()),
        };
        let same_track = same_core.filter(|(old, _)| old.album == snapshot.album);
        // 若 TryGetMediaPropertiesAsync 超时返回 None，保留旧封面且绝不消耗 thumb_retries
        (snapshot.thumbnail_bytes, snapshot.artwork_hash) = if let Some(props) = properties {
            read_artwork(same_track.map(|(old, _)| old), thumb_retries, || {
                read_thumbnail(props).unwrap_or_default()
            })
        } else if let Some((old, _)) = same_track {
            let hash = if old.artwork_hash == 0 && !old.thumbnail_bytes.is_empty() {
                xz_core::fnv1a_64(&old.thumbnail_bytes)
            } else {
                old.artwork_hash
            };
            (std::sync::Arc::clone(&old.thumbnail_bytes), hash)
        } else {
            (std::sync::Arc::from([]), 0)
        };
        let position_sample = match read_timeline(session, snapshot.is_playing) {
            Ok((position, duration, sample)) => {
                snapshot.position_sec = position;
                snapshot.duration_sec = duration;
                sample
            }
            Err(_) => match same_track {
                Some((old, sample)) if old.is_playing == snapshot.is_playing => {
                    snapshot.position_sec = old.position_sec;
                    snapshot.duration_sec = old.duration_sec;
                    *sample
                }
                Some((old, sample)) => {
                    snapshot.position_sec =
                        sample.interpolated_position_ms(old, Instant::now(), 0) as f64 / 1000.0;
                    snapshot.duration_sec = old.duration_sec;
                    MediaPositionSample::default()
                }
                None => MediaPositionSample::default(),
            },
        };
        (snapshot, position_sample)
    }

    fn read_timeline(
        session: &Session,
        is_playing: bool,
    ) -> Result<(f64, f64, MediaPositionSample)> {
        let playback_rate = session
            .GetPlaybackInfo()
            .and_then(|playback| playback.PlaybackRate())
            .and_then(|rate| rate.Value())
            .ok()
            .filter(|rate| rate.is_finite())
            .unwrap_or(1.0);
        let timeline = session.GetTimelineProperties()?;
        let start = timeline.StartTime()?.Duration;
        let duration_sec = timeline.EndTime()?.Duration.saturating_sub(start).max(0) as f64 / TICKS;
        let position_sec = timeline.Position()?.Duration.saturating_sub(start) as f64 / TICKS;
        let updated = timeline.LastUpdatedTime()?.UniversalTime;
        let sample = MediaPositionSample {
            position_sampled_at: Some(Instant::now()),
            playback_rate,
        };
        let age = if is_playing && updated > 0 {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64();
            let raw_age = (now + 11_644_473_600.0 - updated as f64 / TICKS).max(0.0);
            let max_plausible_age = if duration_sec > 0.0 {
                (duration_sec + 30.0).min(3600.0)
            } else {
                3600.0
            };
            if raw_age <= max_plausible_age {
                raw_age
            } else {
                0.0
            }
        } else {
            0.0
        };
        Ok((
            timeline_position(position_sec, duration_sec, age, playback_rate),
            duration_sec,
            sample,
        ))
    }

    fn read_thumbnail(properties: &Properties) -> Option<Vec<u8>> {
        const MAX_ARTWORK_BYTES: usize = 8 * 1024 * 1024;
        const CHUNK_SIZE: u32 = 64 * 1024;

        let stream = await_op_timeout(
            properties.Thumbnail().ok()?.OpenReadAsync().ok()?,
            Duration::from_millis(800),
        )?;
        let declared_size = stream.Size().ok().unwrap_or(0) as usize;
        if declared_size > MAX_ARTWORK_BYTES {
            return None;
        }
        let input = stream.GetInputStreamAt(0).ok()?;
        let reader = DataReader::CreateDataReader(&input).ok()?;
        let _ =
            reader.SetInputStreamOptions(windows::Storage::Streams::InputStreamOptions::Partial);
        let mut bytes = Vec::with_capacity(declared_size.min(512 * 1024));
        loop {
            let remaining = if declared_size > 0 {
                declared_size.saturating_sub(bytes.len())
            } else {
                MAX_ARTWORK_BYTES.saturating_sub(bytes.len())
            };
            if remaining == 0 {
                break;
            }
            let want = (remaining as u32).min(CHUNK_SIZE);
            let loaded = await_op_timeout(
                reader
                    .LoadAsync(want)
                    .ok()?
                    .cast::<IAsyncOperation<u32>>()
                    .ok()?,
                Duration::from_millis(800),
            )? as usize;
            if loaded == 0 {
                break;
            }
            let start = bytes.len();
            if start.saturating_add(loaded) > MAX_ARTWORK_BYTES {
                return None;
            }
            bytes.resize(start + loaded, 0);
            reader.ReadBytes(&mut bytes[start..]).ok()?;
        }
        (!bytes.is_empty()).then_some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn clamps_and_cycles_session_indices() {
        assert_eq!(clamp_session_index(0, 0), None);
        assert_eq!(clamp_session_index(2, 3), Some(2));
        assert_eq!(clamp_session_index(usize::MAX, 3), Some(2));
        assert_eq!(cycle_session_index(0, 1, 0), None);
        assert_eq!(cycle_session_index(0, -1, 3), Some(2));
        assert_eq!(cycle_session_index(2, 1, 3), Some(0));
        assert_eq!(cycle_session_index(0, 7, 3), Some(1));
        assert_eq!(cycle_session_index(0, -7, 3), Some(2));
        assert_eq!(cycle_session_index(usize::MAX, isize::MIN, 1), Some(0));
        assert_eq!(cycle_session_index(1, isize::MAX, 2), Some(0));
    }

    #[test]
    fn timeline_sample_applies_playback_rate_and_duration_bounds() {
        assert_eq!(timeline_position(25.0, 60.0, 2.0, 1.5), 28.0);
        assert_eq!(timeline_position(25.0, 60.0, 0.0, 1.5), 25.0);
        assert_eq!(timeline_position(25.0, 60.0, 100.0, 1.5), 60.0);
        assert_eq!(timeline_position(25.0, 0.0, 100.0, 1.5), 175.0);
        assert_eq!(timeline_position(25.0, 60.0, 100.0, -1.0), 0.0);
    }

    #[test]
    fn sleep_timer_rounds_up_and_expires_at_deadline() {
        let start = Instant::now();
        let deadline = start + Duration::from_secs(2);
        assert_eq!(remaining_seconds(deadline, start), 2);
        assert_eq!(
            remaining_seconds(deadline, start + Duration::from_millis(1001)),
            1
        );
        assert_eq!(
            remaining_seconds(deadline, deadline - Duration::from_nanos(1)),
            1
        );
        assert_eq!(remaining_seconds(deadline, deadline), 0);
        assert_eq!(
            remaining_seconds(deadline, deadline + Duration::from_secs(1)),
            0
        );
    }
}

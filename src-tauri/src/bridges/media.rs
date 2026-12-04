use tauri::AppHandle;

use crate::{
    contract::IslandSnapshot,
    state::{sample_track, AppState, TRACK_COUNT},
};

pub(crate) enum Action {
    Toggle,
    Next,
    Previous,
    Seek(f64),
}

fn fallback(app: &AppHandle, state: &AppState, action: Action) -> IslandSnapshot {
    state.update(app, |inner| {
        let media = &mut inner.snapshot.media;
        match action {
            Action::Toggle => media.is_playing = !media.is_playing,
            Action::Seek(seconds) if seconds.is_finite() => {
                media.position_sec = seconds.clamp(0.0, media.duration_sec);
            }
            Action::Next | Action::Previous => {
                let step = if matches!(action, Action::Next) {
                    1
                } else {
                    TRACK_COUNT - 1
                };
                inner.track_index = (inner.track_index + step) % TRACK_COUNT;
                *media = sample_track(inner.track_index);
            }
            Action::Seek(_) => {}
        }
    })
}

#[cfg(windows)]
pub(crate) use native::{control, start};

#[cfg(not(windows))]
pub(crate) async fn control(app: AppHandle, state: AppState, action: Action) -> IslandSnapshot {
    fallback(&app, &state, action)
}

#[cfg(windows)]
mod native {
    use std::{
        sync::mpsc::{self, RecvTimeoutError},
        thread,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };

    use base64::{engine::general_purpose::STANDARD, Engine};
    use tauri::{async_runtime, Manager};
    use windows::{
        core::Result,
        Media::Control::{
            GlobalSystemMediaTransportControlsSession as Session,
            GlobalSystemMediaTransportControlsSessionManager as SessionManager,
            GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
            GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
        },
        Storage::Streams::DataReader,
    };

    use super::*;
    use crate::{bridges::ComApartment, contract::MediaSessionSnapshot};

    const TICKS_PER_SECOND: f64 = 10_000_000.0;
    const POLL_INTERVAL: Duration = Duration::from_secs(1);

    type Request = (Action, async_runtime::Sender<IslandSnapshot>);

    pub(crate) fn start(app: AppHandle, state: AppState) {
        let (send, receive) = mpsc::sync_channel::<Request>(16);
        app.manage(send);
        thread::spawn(move || {
            let apartment = ComApartment::enter().ok();
            let mut manager = None;
            let mut native_session = false;
            let mut next_poll = Instant::now();

            loop {
                let request = match receive
                    .recv_timeout(next_poll.saturating_duration_since(Instant::now()))
                {
                    Ok(request) => Some(request),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                };

                if manager.is_none() && apartment.is_some() {
                    manager = SessionManager::RequestAsync().and_then(|op| op.get()).ok();
                }
                let session = manager
                    .as_ref()
                    .and_then(|manager| manager.GetCurrentSession().ok());
                if session.is_none() && native_session {
                    state.update(&app, |inner| {
                        inner.snapshot.media = sample_track(inner.track_index)
                    });
                }
                native_session = session.is_some();

                if let Some((action, reply)) = request {
                    let snapshot = if let Some(session) = &session {
                        let _ = apply_action(session, action);
                        refresh_media(&app, &state, session);
                        state.lock().snapshot.clone()
                    } else {
                        fallback(&app, &state, action)
                    };
                    let _ = reply.try_send(snapshot);
                } else if let Some(session) = &session {
                    refresh_media(&app, &state, session);
                }

                if Instant::now() >= next_poll {
                    next_poll = Instant::now() + POLL_INTERVAL;
                }
            }
        });
    }

    pub(crate) async fn control(app: AppHandle, state: AppState, action: Action) -> IslandSnapshot {
        let sender = app.state::<mpsc::SyncSender<Request>>();
        let (send, mut receive) = async_runtime::channel(1);
        match sender.try_send((action, send)) {
            Ok(()) => {
                if let Some(snapshot) = receive.recv().await {
                    return snapshot;
                }
            }
            Err(mpsc::TrySendError::Disconnected((action, _))) => {
                return fallback(&app, &state, action);
            }
            Err(mpsc::TrySendError::Full(_)) => {}
        }
        state.lock().snapshot.clone()
    }

    fn apply_action(session: &Session, action: Action) -> Result<bool> {
        match action {
            Action::Toggle => session.TryTogglePlayPauseAsync()?.get(),
            Action::Next => session.TrySkipNextAsync()?.get(),
            Action::Previous => session.TrySkipPreviousAsync()?.get(),
            Action::Seek(seconds) if seconds.is_finite() => {
                let timeline = session.GetTimelineProperties()?;
                let start = timeline.StartTime()?.Duration;
                let end = timeline.EndTime()?.Duration.max(start);
                let target =
                    start.saturating_add((seconds.max(0.0) * TICKS_PER_SECOND).round() as i64);
                session
                    .TryChangePlaybackPositionAsync(target.clamp(start, end))?
                    .get()
            }
            Action::Seek(_) => Ok(false),
        }
    }

    fn refresh_media(app: &AppHandle, state: &AppState, session: &Session) {
        let previous = state.lock().snapshot.media.clone();
        if let Ok(media) = read_session(session, &previous) {
            state.update_if_changed(app, |inner| {
                let changed = inner.snapshot.media != media;
                inner.snapshot.media = media;
                changed
            });
        }
    }

    fn read_session(
        session: &Session,
        previous: &MediaSessionSnapshot,
    ) -> Result<MediaSessionSnapshot> {
        let properties = session.TryGetMediaPropertiesAsync()?.get()?;
        let source_app = session.SourceAppUserModelId()?.to_string_lossy();
        let title = properties.Title()?.to_string_lossy();
        let artist = properties.Artist()?.to_string_lossy();
        let album = properties.AlbumTitle()?.to_string_lossy();
        let playback = session.GetPlaybackInfo()?;
        let is_playing = playback.PlaybackStatus()? == PlaybackStatus::Playing;
        let timeline = session.GetTimelineProperties()?;
        let start = timeline.StartTime()?.Duration;
        let end = timeline.EndTime()?.Duration;
        let duration_sec = end.saturating_sub(start).max(0) as f64 / TICKS_PER_SECOND;
        let position =
            timeline.Position()?.Duration.saturating_sub(start) as f64 / TICKS_PER_SECOND;
        let updated = timeline.LastUpdatedTime()?.UniversalTime;
        let rate = playback
            .PlaybackRate()
            .and_then(|rate| rate.Value())
            .unwrap_or(1.0);
        let elapsed = if is_playing && updated > 0 && rate.is_finite() {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64();
            let updated_unix = updated as f64 / TICKS_PER_SECOND - 11_644_473_600.0;
            (now - updated_unix).max(0.0) * rate
        } else {
            0.0
        };
        let position_sec = (position + elapsed).max(0.0);
        let position_sec = if duration_sec > 0.0 {
            position_sec.min(duration_sec)
        } else {
            position_sec
        };
        let artwork_url = if previous.source_app == source_app
            && previous.title == title
            && previous.artist == artist
            && previous.album == album
            && !previous.artwork_url.is_empty()
        {
            previous.artwork_url.clone()
        } else {
            read_thumbnail(&properties).unwrap_or_default()
        };

        Ok(MediaSessionSnapshot {
            is_playing,
            title,
            artist,
            album,
            source_app,
            duration_sec,
            position_sec,
            artwork_url,
            accent_hex: "#3B82F6".into(),
        })
    }

    fn read_thumbnail(properties: &Properties) -> Option<String> {
        let stream = properties
            .Thumbnail()
            .ok()?
            .OpenReadAsync()
            .ok()?
            .get()
            .ok()?;
        let len = u32::try_from(stream.Size().ok()?).ok()?;
        if !(1..=1_048_576).contains(&len) {
            return None;
        }
        let mime = stream.ContentType().ok()?.to_string_lossy();
        let mime = match mime.as_str() {
            "image/jpeg" | "image/png" | "image/webp" | "image/gif" | "image/bmp" => mime.as_str(),
            _ => return None,
        };
        let input = stream.GetInputStreamAt(0).ok()?;
        let reader = DataReader::CreateDataReader(&input).ok()?;
        if reader.LoadAsync(len).ok()?.get().ok()? != len {
            return None;
        }
        let mut bytes = vec![0; len as usize];
        reader.ReadBytes(&mut bytes).ok()?;
        Some(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
    }
}

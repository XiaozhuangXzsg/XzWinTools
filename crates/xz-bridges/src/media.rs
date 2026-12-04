use crate::{MediaCommand, SharedRuntime};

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

#[cfg(windows)]
mod native {
    use super::*;
    use std::{
        sync::mpsc::{Receiver, RecvTimeoutError},
        time::{Duration, SystemTime, UNIX_EPOCH},
    };
    use windows::{
        core::Result,
        Media::Control::{
            GlobalSystemMediaTransportControlsSession as Session,
            GlobalSystemMediaTransportControlsSessionManager as Manager,
            GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
            GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
        },
        Storage::Streams::DataReader,
    };
    use xz_core::MediaSnapshot;

    const TICKS: f64 = 10_000_000.0;

    pub(super) fn run(runtime: SharedRuntime, receiver: Receiver<MediaCommand>) {
        let Ok(_apartment) = crate::Apartment::enter() else {
            return;
        };
        let mut manager = None;
        let mut previous = MediaSnapshot::default();
        let mut previous_session = None;
        let mut command = None;
        loop {
            if manager.is_none() {
                manager = Manager::RequestAsync().and_then(|op| op.get()).ok();
            }
            let session = manager
                .as_ref()
                .and_then(|manager| manager.GetCurrentSession().ok());
            let next = match &session {
                Some(session) => {
                    if let Some(command) = command {
                        let _ = apply(session, command);
                    }
                    read_session(
                        session,
                        (previous_session.as_ref() == Some(session)).then_some(&previous),
                    )
                }
                None => Ok(MediaSnapshot::default()),
            };
            if let Ok(next) = next {
                if next != previous {
                    let Ok(mut snapshot) = runtime.lock() else {
                        return;
                    };
                    snapshot.media.clone_from(&next);
                } else if session.is_none() {
                    let Ok(mut snapshot) = runtime.lock() else {
                        return;
                    };
                    if snapshot.media != next {
                        snapshot.media.clone_from(&next);
                    }
                }
                previous = next;
                previous_session = session;
            }
            command = match receiver.recv_timeout(Duration::from_millis(650)) {
                Ok(command) => Some(command),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
        }
    }

    fn apply(session: &Session, cmd: MediaCommand) -> Result<bool> {
        match cmd {
            MediaCommand::TogglePlayPause => session.TryTogglePlayPauseAsync()?.get(),
            MediaCommand::Next => session.TrySkipNextAsync()?.get(),
            MediaCommand::Previous => session.TrySkipPreviousAsync()?.get(),
            MediaCommand::Seek(seconds) if seconds.is_finite() => {
                let timeline = session.GetTimelineProperties()?;
                let start = timeline.StartTime()?.Duration;
                let end = timeline.EndTime()?.Duration.max(start);
                let position = start.saturating_add((seconds.max(0.0) * TICKS).round() as i64);
                session
                    .TryChangePlaybackPositionAsync(position.clamp(start, end))?
                    .get()
            }
            MediaCommand::Seek(_) => Ok(false),
        }
    }

    fn read_session(session: &Session, previous: Option<&MediaSnapshot>) -> Result<MediaSnapshot> {
        let properties = session.TryGetMediaPropertiesAsync()?.get()?;
        let title = properties.Title()?.to_string_lossy();
        let artist = properties.Artist()?.to_string_lossy();
        let album = properties.AlbumTitle()?.to_string_lossy();
        let source_app = session.SourceAppUserModelId()?.to_string_lossy();
        let playback = session.GetPlaybackInfo()?;
        let is_playing = playback.PlaybackStatus()? == Status::Playing;
        let timeline = session.GetTimelineProperties()?;
        let start = timeline.StartTime()?.Duration;
        let duration_sec = timeline.EndTime()?.Duration.saturating_sub(start).max(0) as f64 / TICKS;
        let mut position_sec = timeline.Position()?.Duration.saturating_sub(start) as f64 / TICKS;
        let updated = timeline.LastUpdatedTime()?.UniversalTime;
        if is_playing && updated > 0 {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64();
            let rate = playback
                .PlaybackRate()
                .and_then(|rate| rate.Value())
                .unwrap_or(1.0);
            if rate.is_finite() {
                position_sec += (now + 11_644_473_600.0 - updated as f64 / TICKS).max(0.0) * rate;
            }
        }
        position_sec = if duration_sec > 0.0 {
            position_sec.clamp(0.0, duration_sec)
        } else {
            position_sec.max(0.0)
        };
        let thumbnail_bytes = previous
            .filter(|old| {
                old.title == title
                    && old.artist == artist
                    && old.album == album
                    && old.source_app == source_app
            })
            .map_or_else(
                || read_thumbnail(&properties).unwrap_or_default(),
                |old| old.thumbnail_bytes.clone(),
            );
        Ok(MediaSnapshot {
            is_playing,
            title,
            artist,
            album,
            source_app,
            duration_sec,
            position_sec,
            thumbnail_bytes,
        })
    }

    fn read_thumbnail(properties: &Properties) -> Option<Vec<u8>> {
        let stream = properties
            .Thumbnail()
            .ok()?
            .OpenReadAsync()
            .ok()?
            .get()
            .ok()?;
        let length = u32::try_from(stream.Size().ok()?).ok()?;
        if !(1..=1_048_576).contains(&length) {
            return None;
        }
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0).ok()?).ok()?;
        if reader.LoadAsync(length).ok()?.get().ok()? != length {
            return None;
        }
        let mut bytes = vec![0; length as usize];
        reader.ReadBytes(&mut bytes).ok()?;
        Some(bytes)
    }
}

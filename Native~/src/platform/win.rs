//! Windows 10 1809+ : GlobalSystemMediaTransportControls (le même système que l'overlay média de Windows).

use std::time::{SystemTime, UNIX_EPOCH};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

use super::{MediaBackend, MAX_THUMBNAIL_BYTES};
use crate::model::{Command, MediaSession, PlaybackStatus};

/// Écart entre l'époque Windows (1601) et Unix (1970), en ticks de 100 ns.
const WINDOWS_EPOCH_OFFSET_TICKS: i64 = 116_444_736_000_000_000;

struct Backend {
    manager: Manager,
}

pub async fn new_backend() -> Result<Box<dyn MediaBackend>, String> {
    // MTA: lets every WinRT call be awaited without any apartment deadlock.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let manager = Manager::RequestAsync()
        .map_err(|e| format!("GSMTC indisponible: {e}"))?
        .await
        .map_err(|e| format!("GSMTC indisponible: {e}"))?;
    Ok(Box::new(Backend { manager }))
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl Backend {
    async fn find(&self, id: &str) -> windows::core::Result<Option<Session>> {
        for s in self.manager.GetSessions()? {
            if s.SourceAppUserModelId()?.to_string() == id {
                return Ok(Some(s));
            }
        }
        Ok(None)
    }

    async fn poll_inner(&self) -> windows::core::Result<Vec<MediaSession>> {
        let current = self
            .manager
            .GetCurrentSession()
            .ok()
            .and_then(|s| s.SourceAppUserModelId().ok())
            .map(|h| h.to_string());

        let mut out = Vec::new();
        for s in self.manager.GetSessions()? {
            if let Ok(mut m) = read_session(&s).await {
                m.is_current = current.as_deref() == Some(m.id.as_str());
                out.push(m);
            }
        }
        Ok(out)
    }

    async fn thumbnail_inner(&self, id: &str) -> windows::core::Result<Option<Vec<u8>>> {
        let Some(s) = self.find(id).await? else {
            return Ok(None);
        };
        let props = s.TryGetMediaPropertiesAsync()?.await?;
        let thumb = props.Thumbnail()?; // Err si l'app n'en fournit pas
        let stream = thumb.OpenReadAsync()?.await?;
        let size = stream.Size()?;
        if size == 0 || size > MAX_THUMBNAIL_BYTES {
            return Ok(None);
        }
        let size = size as u32;
        let input = stream.GetInputStreamAt(0)?;
        let reader = DataReader::CreateDataReader(&input)?;
        reader.LoadAsync(size)?.await?;
        let mut buf = vec![0u8; size as usize];
        reader.ReadBytes(&mut buf)?;
        Ok(Some(buf))
    }

    async fn command_inner(&self, id: &str, cmd: Command) -> windows::core::Result<Option<bool>> {
        let Some(s) = self.find(id).await? else {
            return Ok(None);
        };
        let ok = match cmd {
            Command::Play => s.TryPlayAsync()?.await?,
            Command::Pause => s.TryPauseAsync()?.await?,
            Command::Toggle => s.TryTogglePlayPauseAsync()?.await?,
            Command::Stop => s.TryStopAsync()?.await?,
            Command::Next => s.TrySkipNextAsync()?.await?,
            Command::Previous => s.TrySkipPreviousAsync()?.await?,
            Command::Seek(ms) => match seek_position(&s, ms) {
                Some(target) => s.TryChangePlaybackPositionAsync(target)?.await?,
                None => return Ok(Some(false)),
            },
        };
        Ok(Some(ok))
    }
}

/// Absolute position in 100 ns ticks, clamped to the session timeline.
///
/// Returns `None` when the player exposes no usable timeline (media loading, ad transition, live
/// without DVR). Sending a seek during that window makes some players (Chrome/YouTube) reload the
/// media and restart at 0 instead of seeking, so the command is dropped instead.
fn seek_position(s: &Session, ms: i64) -> Option<i64> {
    let timeline = s.GetTimelineProperties().ok()?;
    let start = timeline.StartTime().ok().map(|d| d.Duration).unwrap_or(0);
    let end = timeline.EndTime().ok().map(|d| d.Duration).unwrap_or(0);
    let duration = end - start;
    if duration <= 0 {
        return None;
    }
    Some((ms.max(0) * 10_000).clamp(0, duration))
}

async fn read_session(s: &Session) -> windows::core::Result<MediaSession> {
    let id = s.SourceAppUserModelId()?.to_string();
    let app_name = id.trim_end_matches(".exe").to_owned();

    // Certaines sessions n'exposent pas leurs propriétés : on garde la session quand même.
    let props = match s.TryGetMediaPropertiesAsync() {
        Ok(operation) => operation.await.ok(),
        Err(_) => None,
    };
    let (title, artist, album) = match &props {
        Some(p) => (
            p.Title().map(|h| h.to_string()).unwrap_or_default(),
            p.Artist().map(|h| h.to_string()).unwrap_or_default(),
            p.AlbumTitle().map(|h| h.to_string()).unwrap_or_default(),
        ),
        None => Default::default(),
    };

    let info = s.GetPlaybackInfo()?;
    let st = info.PlaybackStatus()?;
    let status = if st == Status::Playing {
        PlaybackStatus::Playing
    } else if st == Status::Paused {
        PlaybackStatus::Paused
    } else if st == Status::Stopped {
        PlaybackStatus::Stopped
    } else if st == Status::Changing {
        PlaybackStatus::Changing
    } else {
        PlaybackStatus::Unknown
    };
    let playing = status == PlaybackStatus::Playing;

    let rate = info
        .PlaybackRate()
        .and_then(|r| r.Value())
        .ok()
        .filter(|r| *r > 0.0)
        .unwrap_or(1.0);

    let mut position_ms = 0i64;
    let mut duration_ms = 0i64;
    if let Ok(t) = s.GetTimelineProperties() {
        let start = t.StartTime().map(|d| d.Duration).unwrap_or(0);
        let end = t.EndTime().map(|d| d.Duration).unwrap_or(0);
        duration_ms = ((end - start) / 10_000).max(0);
        position_ms = t.Position().map(|d| d.Duration).unwrap_or(0) / 10_000;

        // La position est celle de la dernière mise à jour : on extrapole si ça joue.
        if playing {
            if let Ok(updated) = t.LastUpdatedTime() {
                let now_ticks = now_unix_ms() * 10_000 + WINDOWS_EPOCH_OFFSET_TICKS;
                let elapsed_ms = ((now_ticks - updated.UniversalTime) / 10_000).max(0);
                position_ms += (elapsed_ms as f64 * rate) as i64;
            }
        }
        if duration_ms > 0 {
            position_ms = position_ms.min(duration_ms);
        }
    }

    let (can_play, can_pause, can_next, can_previous, can_seek) = match info.Controls() {
        Ok(c) => (
            c.IsPlayEnabled().unwrap_or(false),
            c.IsPauseEnabled().unwrap_or(false),
            c.IsNextEnabled().unwrap_or(false),
            c.IsPreviousEnabled().unwrap_or(false),
            c.IsPlaybackPositionEnabled().unwrap_or(false),
        ),
        Err(_) => (false, false, false, false, false),
    };

    Ok(MediaSession {
        id,
        app_name,
        title,
        artist,
        album,
        status,
        position_ms,
        duration_ms,
        can_play,
        can_pause,
        can_next,
        can_previous,
        can_seek,
        ..Default::default()
    })
}

#[async_trait::async_trait(?Send)]
impl MediaBackend for Backend {
    async fn poll(&mut self) -> Result<Vec<MediaSession>, String> {
        self.poll_inner().await.map_err(|e| e.to_string())
    }

    async fn thumbnail(&mut self, id: &str) -> Option<Vec<u8>> {
        self.thumbnail_inner(id).await.ok().flatten()
    }

    async fn command(&mut self, id: &str, cmd: Command) -> Result<(), String> {
        match self.command_inner(id, cmd).await {
            Ok(Some(true)) => Ok(()),
            Ok(Some(false)) => Err("commande refusée par l'application".into()),
            Ok(None) => Err("session introuvable".into()),
            Err(e) => Err(e.to_string()),
        }
    }
}

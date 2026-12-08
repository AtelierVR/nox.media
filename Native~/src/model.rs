use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackStatus {
    Playing,
    Paused,
    Stopped,
    /// Construit uniquement par le backend Windows (état « Changing » de GSMTC).
    #[allow(dead_code)]
    Changing,
    #[default]
    Unknown,
}

/// A media session (an app/player that is playing or last played something).
/// Serialized in camelCase to match the C# fields (JsonUtility); equality is by value so the
/// worker can tell whether a snapshot really changed.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaSession {
    /// Windows : AppUserModelId. Linux : nom de bus MPRIS (org.mpris.MediaPlayer2.xxx).
    pub id: String,
    pub app_name: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub status: PlaybackStatus,
    pub position_ms: i64,
    pub duration_ms: i64,
    /// Linux uniquement (mpris:artUrl). Vide sous Windows.
    pub art_url: String,
    pub has_thumbnail: bool,
    /// Incrémenté à chaque fois que l'image change : permet de ne recharger la texture que si besoin.
    pub thumbnail_rev: u32,
    pub can_play: bool,
    pub can_pause: bool,
    pub can_next: bool,
    pub can_previous: bool,
    pub can_seek: bool,
    pub is_current: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub sessions: Vec<MediaSession>,
    pub timestamp_ms: i64,
    pub error: String,
}

impl Snapshot {
    pub fn new(sessions: Vec<MediaSession>, error: String) -> Self {
        Self {
            sessions,
            timestamp_ms: now_ms(),
            error,
        }
    }

    /// Keeps the timestamp of the last content change: the C# side uses it to know when to
    /// re-parse the JSON and restart its position interpolation.
    pub fn at(sessions: Vec<MediaSession>, error: String, timestamp_ms: i64) -> Self {
        Self {
            sessions,
            timestamp_ms,
            error,
        }
    }

    pub fn empty(error: &str) -> Self {
        Self::new(Vec::new(), error.to_owned())
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self)
            .unwrap_or_else(|_| r#"{"sessions":[],"timestampMs":0,"error":"serialize"}"#.into())
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Play,
    Pause,
    Toggle,
    Stop,
    Next,
    Previous,
    /// Position cible en millisecondes.
    Seek(i64),
}

impl Command {
    /// Codes partagés avec le C# (enum MediaCommand).
    pub fn from_code(code: i32, arg: i64) -> Option<Self> {
        Some(match code {
            0 => Command::Play,
            1 => Command::Pause,
            2 => Command::Toggle,
            3 => Command::Stop,
            4 => Command::Next,
            5 => Command::Previous,
            6 => Command::Seek(arg),
            _ => return None,
        })
    }
}

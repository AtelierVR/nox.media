//! Linux : MPRIS2 sur le bus de session D-Bus (Spotify, VLC, Firefox, Chrome, mpv-mpris, etc.).

use std::collections::HashMap;

use zbus::fdo::DBusProxy;
use zbus::zvariant::OwnedValue;
use zbus::{Connection, Proxy};

use super::{MediaBackend, MAX_THUMBNAIL_BYTES};
use crate::model::{Command, MediaSession, PlaybackStatus};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT_IFACE: &str = "org.mpris.MediaPlayer2";
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";

type Metadata = HashMap<String, OwnedValue>;

struct Backend {
    conn: Connection,
}

pub async fn new_backend() -> Result<Box<dyn MediaBackend>, String> {
    let conn = Connection::session().await.map_err(|e| format!("bus D-Bus de session indisponible: {e}"))?;
    Ok(Box::new(Backend { conn }))
}

impl Backend {
    async fn proxy(&self, bus_name: &str, iface: &'static str) -> zbus::Result<Proxy<'static>> {
        Proxy::new_owned(self.conn.clone(), bus_name.to_owned(), PATH, iface).await
    }

    async fn player_names(&self) -> zbus::Result<Vec<String>> {
        let dbus = DBusProxy::new(&self.conn).await?;
        let mut names: Vec<String> = dbus
            .list_names()
            .await?
            .into_iter()
            .map(|n| n.as_str().to_owned())
            .filter(|n| n.starts_with(PREFIX))
            .collect();
        names.sort();
        Ok(names)
    }

    async fn metadata(&self, bus_name: &str) -> zbus::Result<Metadata> {
        self.proxy(bus_name, PLAYER_IFACE).await?.get_property("Metadata").await
    }

    async fn read_player(&self, bus_name: &str) -> zbus::Result<MediaSession> {
        let p = self.proxy(bus_name, PLAYER_IFACE).await?;

        let status_str: String = p.get_property("PlaybackStatus").await?;
        let status = match status_str.as_str() {
            "Playing" => PlaybackStatus::Playing,
            "Paused" => PlaybackStatus::Paused,
            "Stopped" => PlaybackStatus::Stopped,
            _ => PlaybackStatus::Unknown,
        };

        let meta: Metadata = p.get_property("Metadata").await.unwrap_or_default();
        let position_us: i64 = p.get_property("Position").await.unwrap_or(0);
        let can_play = p.get_property::<bool>("CanPlay").await.unwrap_or(false);
        let can_pause = p.get_property::<bool>("CanPause").await.unwrap_or(false);
        let can_next = p.get_property::<bool>("CanGoNext").await.unwrap_or(false);
        let can_previous = p.get_property::<bool>("CanGoPrevious").await.unwrap_or(false);
        let can_seek = p.get_property::<bool>("CanSeek").await.unwrap_or(false);

        let app_name = match self.proxy(bus_name, ROOT_IFACE).await {
            Ok(root) => root.get_property::<String>("Identity").await.unwrap_or_else(|_| bus_name.trim_start_matches(PREFIX).to_owned()),
            Err(_) => bus_name.trim_start_matches(PREFIX).to_owned(),
        };

        let mut artist = meta_strings(&meta, "xesam:artist").join(", ");
        if artist.is_empty() {
            artist = meta_string(&meta, "xesam:artist");
        }
        let duration_us = meta_i64(&meta, "mpris:length").unwrap_or(0).max(0);

        Ok(MediaSession {
            id: bus_name.to_owned(),
            app_name,
            title: meta_string(&meta, "xesam:title"),
            artist,
            album: meta_string(&meta, "xesam:album"),
            status,
            position_ms: position_us.max(0) / 1000,
            duration_ms: duration_us / 1000,
            art_url: meta_string(&meta, "mpris:artUrl"),
            can_play,
            can_pause,
            can_next,
            can_previous,
            can_seek,
            ..Default::default()
        })
    }

    async fn command_inner(&self, id: &str, cmd: Command) -> zbus::Result<()> {
        // On n'accepte que des noms de bus MPRIS.
        if !id.starts_with(PREFIX) {
            return Err(zbus::Error::Failure("identifiant de session invalide".into()));
        }
        let p = self.proxy(id, PLAYER_IFACE).await?;
        match cmd {
            Command::Play => {
                p.call_method("Play", &()).await?;
            }
            Command::Pause => {
                p.call_method("Pause", &()).await?;
            }
            Command::Toggle => {
                p.call_method("PlayPause", &()).await?;
            }
            Command::Stop => {
                p.call_method("Stop", &()).await?;
            }
            Command::Next => {
                p.call_method("Next", &()).await?;
            }
            Command::Previous => {
                p.call_method("Previous", &()).await?;
            }
            Command::Seek(ms) => {
                // Seek() est relatif (µs) : plus universel que SetPosition() qui exige le trackid.
                let current_us: i64 = p.get_property("Position").await?;
                let offset_us = ms.max(0) * 1000 - current_us;
                p.call_method("Seek", &(offset_us,)).await?;
            }
        }
        Ok(())
    }
}

fn meta_string(m: &Metadata, key: &str) -> String {
    m.get(key)
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| String::try_from(v).ok())
        .unwrap_or_default()
}

fn meta_strings(m: &Metadata, key: &str) -> Vec<String> {
    m.get(key)
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| Vec::<String>::try_from(v).ok())
        .unwrap_or_default()
}

/// mpris:length est censé être un int64, mais certains lecteurs envoient un uint64.
fn meta_i64(m: &Metadata, key: &str) -> Option<i64> {
    let v = m.get(key)?.try_clone().ok()?;
    i64::try_from(v.try_clone().ok()?)
        .ok()
        .or_else(|| u64::try_from(v).ok().map(|x| x as i64))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok();
            if let Some(byte) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[async_trait::async_trait(?Send)]
impl MediaBackend for Backend {
    async fn poll(&mut self) -> Result<Vec<MediaSession>, String> {
        let names = self.player_names().await.map_err(|e| e.to_string())?;
        let mut out: Vec<MediaSession> = Vec::with_capacity(names.len());
        for name in &names {
            if let Ok(session) = self.read_player(name).await {
                out.push(session);
            }
        }

        // Ceux qui jouent d'abord ; le premier devient la session « courante ».
        out.sort_by_key(|s| s.status != PlaybackStatus::Playing);
        if let Some(first) = out.first_mut() {
            first.is_current = true;
        }
        Ok(out)
    }

    /// Seules les images locales (file://) sont lues ici ; pour http(s), utiliser `artUrl` côté Unity.
    async fn thumbnail(&mut self, id: &str) -> Option<Vec<u8>> {
        if !id.starts_with(PREFIX) {
            return None;
        }
        let meta = self.metadata(id).await.ok()?;
        let url = meta_string(&meta, "mpris:artUrl");
        let path = percent_decode(url.strip_prefix("file://")?);

        let len = tokio::fs::metadata(&path).await.ok()?.len();
        if len == 0 || len > MAX_THUMBNAIL_BYTES {
            return None;
        }
        tokio::fs::read(path).await.ok()
    }

    async fn command(&mut self, id: &str, cmd: Command) -> Result<(), String> {
        self.command_inner(id, cmd).await.map_err(|e| e.to_string())
    }
}

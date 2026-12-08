//! macOS : AppleScript (osascript) pour Apple Music et Spotify.
//!
//! Pourquoi pas MediaRemote (le « Now Playing » système) ? Depuis macOS 15.4, `mediaremoted` refuse
//! l'accès aux processus tiers. AppleScript reste autorisé, mais ne couvre que les lecteurs scriptables.
//! Pour du générique (navigateurs, VLC, etc.), il faudrait embarquer mediaremote-adapter (helper Perl).
//!
//! Au premier appel, macOS demande à l'utilisateur d'autoriser le contrôle de Music / Spotify
//! (Réglages Système > Confidentialité > Automatisation). Une app compilée doit déclarer
//! NSAppleEventsUsageDescription dans son Info.plist.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use tokio::process::Command;
use tokio::time::timeout;

use super::MediaBackend;
use crate::model::{Command as MediaCmd, MediaSession, PlaybackStatus};

const SEP: char = '\u{1f}'; // ASCII 31, utilisé côté AppleScript : ASCII character 31

/// An AppleScript (or pgrep) that never returns must not stall the worker.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(3);
/// Each poll spawns helper processes: do not do it more than once a second.
const MIN_INTERVAL: Duration = Duration::from_millis(900);

struct Player {
    id: &'static str,
    /// Nom d'application AppleScript ET nom de processus (pgrep -x).
    app: &'static str,
}

const PLAYERS: [Player; 2] = [
    Player { id: "com.spotify.client", app: "Spotify" },
    Player { id: "com.apple.Music", app: "Music" },
];

struct Backend {
    /// Last result and when it was read, to avoid spawning AppleScript on every 500 ms poll.
    last: Option<(Instant, Vec<MediaSession>)>,
}

pub async fn new_backend() -> Result<Box<dyn MediaBackend>, String> {
    Ok(Box::new(Backend { last: None }))
}

/// One `pgrep` for every player: avoids launching an app by mistake (unlike `tell application`).
async fn running_players() -> Vec<&'static Player> {
    let pattern = PLAYERS.iter().map(|p| p.app).collect::<Vec<_>>().join("|");
    let output = timeout(SCRIPT_TIMEOUT, Command::new("pgrep").args(["-l", "-x", &pattern]).output()).await;
    let Ok(Ok(output)) = output else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }

    let running: HashSet<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1).map(str::to_owned))
        .collect();

    PLAYERS.iter().filter(|p| running.contains(p.app)).collect()
}

async fn osascript(script: &str) -> Result<String, String> {
    let output = timeout(
        SCRIPT_TIMEOUT,
        Command::new("osascript").arg("-e").arg(script).output(),
    )
    .await;

    match output {
        Err(_) => Err("osascript expiré".into()),
        Ok(Err(e)) => Err(format!("osascript introuvable : {e}")),
        Ok(Ok(out)) if out.status.success() => Ok(String::from_utf8_lossy(&out.stdout)
            .trim_end_matches(|c| c == '\n' || c == '\r')
            .to_string()),
        Ok(Ok(out)) => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
    }
}

fn player_by_id(id: &str) -> Option<&'static Player> {
    PLAYERS.iter().find(|p| p.id == id)
}

/// Ne contient que des noms d'app issus de la table PLAYERS : aucune donnée externe n'entre dans le script.
fn query_script(app: &str) -> String {
    // Spotify : durée en ms + URL de pochette. Music : durée en secondes, pas d'URL.
    let (duration, art) = if app == "Spotify" {
        ("duration of current track", "artwork url of current track")
    } else {
        ("round ((duration of current track) * 1000)", "\"\"")
    };
    format!(
        r#"set US to ASCII character 31
tell application "{app}"
	set st to (player state as text)
	set tn to name of current track
	set ar to artist of current track
	set al to album of current track
	set pos to round ((player position) * 1000)
	set dur to {duration}
	set art to {art}
	return st & US & tn & US & ar & US & al & US & pos & US & dur & US & art
end tell"#
    )
}

async fn read_player(p: &Player) -> Result<MediaSession, String> {
    // Erreur si aucune piste n'est chargée : la session est alors ignorée.
    let raw = osascript(&query_script(p.app)).await?;
    let f: Vec<&str> = raw.split(SEP).collect();
    if f.len() < 7 {
        return Err("réponse AppleScript inattendue".into());
    }

    let st = f[0].to_lowercase();
    let status = if st.contains("play") {
        PlaybackStatus::Playing
    } else if st.contains("paus") {
        PlaybackStatus::Paused
    } else if st.contains("stop") {
        PlaybackStatus::Stopped
    } else {
        PlaybackStatus::Unknown
    };

    Ok(MediaSession {
        id: p.id.to_owned(),
        app_name: p.app.to_owned(),
        title: f[1].to_owned(),
        artist: f[2].to_owned(),
        album: f[3].to_owned(),
        status,
        position_ms: f[4].trim().parse().unwrap_or(0),
        duration_ms: f[5].trim().parse().unwrap_or(0),
        art_url: f[6].to_owned(),
        can_play: true,
        can_pause: true,
        can_next: true,
        can_previous: true,
        can_seek: true,
        ..Default::default()
    })
}

#[async_trait::async_trait(?Send)]
impl MediaBackend for Backend {
    async fn poll(&mut self) -> Result<Vec<MediaSession>, String> {
        if let Some((at, sessions)) = &self.last {
            if at.elapsed() < MIN_INTERVAL {
                return Ok(sessions.clone());
            }
        }

        let mut out: Vec<MediaSession> = Vec::new();
        for player in running_players().await {
            if let Ok(session) = read_player(player).await {
                out.push(session);
            }
        }

        out.sort_by_key(|s| s.status != PlaybackStatus::Playing);
        if let Some(first) = out.first_mut() {
            first.is_current = true;
        }

        self.last = Some((Instant::now(), out.clone()));
        Ok(out)
    }

    /// Pas de miniature native sous macOS : pour Spotify, utiliser `artUrl` côté Unity.
    async fn thumbnail(&mut self, _id: &str) -> Option<Vec<u8>> {
        None
    }

    async fn command(&mut self, id: &str, cmd: MediaCmd) -> Result<(), String> {
        let p = player_by_id(id).ok_or("session inconnue")?;
        if running_players().await.iter().all(|running| running.id != p.id) {
            return Err(format!("{} n'est pas lancé", p.app));
        }

        let verb = match cmd {
            MediaCmd::Play => "play".to_owned(),
            MediaCmd::Pause => "pause".to_owned(),
            MediaCmd::Toggle => "playpause".to_owned(),
            // Spotify n'a pas de « stop » : on met en pause.
            MediaCmd::Stop => (if p.app == "Music" { "stop" } else { "pause" }).to_owned(),
            MediaCmd::Next => "next track".to_owned(),
            MediaCmd::Previous => "previous track".to_owned(),
            // Division en AppleScript : évite tout souci de séparateur décimal selon la langue.
            MediaCmd::Seek(ms) => format!("set player position to ({} / 1000)", ms.max(0)),
        };

        osascript(&format!(r#"tell application "{}" to {}"#, p.app, verb))
            .await
            .map(|_| ())?;

        // The cache would otherwise hide the change for the next MIN_INTERVAL.
        self.last = None;
        Ok(())
    }
}

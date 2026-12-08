//! Background worker: every OS call runs on an async runtime, never on the thread Unity uses
//! to read the cached snapshot.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::time::{timeout, MissedTickBehavior};

use crate::model::{now_ms, Command, MediaSession, PlaybackStatus, Snapshot};
use crate::platform::{self, MediaBackend};

/// A backend that never answers must not freeze the loop (nor `unity_media_stop`).
const START_TIMEOUT: Duration = Duration::from_secs(10);
const POLL_TIMEOUT: Duration = Duration::from_secs(10);
const THUMBNAIL_TIMEOUT: Duration = Duration::from_secs(10);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
/// Unity interpolates the position itself: a snapshot only needs a fresh baseline every so often.
const RESYNC_INTERVAL_MS: i64 = 2_000;
/// How long a seek request is considered in flight before the player's value wins.
const SEEK_HOLD: Duration = Duration::from_secs(5);
const SEEK_CONFIRM_MS: i64 = 2_000;

enum Msg {
    Command { id: String, cmd: Command },
    Stop,
}

struct Shared {
    snapshot_json: Mutex<String>,
    thumbnails: Mutex<HashMap<String, Arc<Vec<u8>>>>,
}

pub struct Worker {
    tx: UnboundedSender<Msg>,
    shared: Arc<Shared>,
    handle: Option<JoinHandle<()>>,
}

impl Worker {
    pub fn start(poll: Duration) -> Self {
        let shared = Arc::new(Shared {
            snapshot_json: Mutex::new(Snapshot::empty("").to_json()),
            thumbnails: Mutex::new(HashMap::new()),
        });
        let (tx, rx) = unbounded_channel();
        let thread_shared = Arc::clone(&shared);
        let handle = thread::Builder::new()
            .name("unity_media".into())
            .spawn(move || {
                // Single-threaded runtime: the backend stays on this thread, which also keeps the
                // COM apartment initialized by the Windows backend.
                let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    Ok(runtime) => runtime,
                    Err(e) => {
                        publish(&thread_shared, &Snapshot::empty(&format!("runtime indisponible: {e}")));
                        return;
                    }
                };
                runtime.block_on(run(rx, thread_shared, poll));
            })
            .ok();
        Worker { tx, shared, handle }
    }

    pub fn snapshot_json(&self) -> String {
        self.shared.snapshot_json.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn thumbnail(&self, id: &str) -> Option<Arc<Vec<u8>>> {
        self.shared.thumbnails.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned()
    }

    pub fn send_command(&self, id: String, cmd: Command) {
        let _ = self.tx.send(Msg::Command { id, cmd });
    }

    /// Signals the worker then waits for it. Every awaited call has a timeout, so the join is
    /// bounded: a stuck AppleScript or GSMTC request cannot hang Unity's main thread for long.
    pub fn stop(mut self) {
        let _ = self.tx.send(Msg::Stop);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

struct ThumbEntry {
    key: String,
    attempts: u8,
    rev: u32,
    data: Option<Arc<Vec<u8>>>,
}

async fn run(rx: UnboundedReceiver<Msg>, shared: Arc<Shared>, poll: Duration) {
    let backend = match timeout(START_TIMEOUT, platform::new_backend()).await {
        Ok(Ok(backend)) => backend,
        Ok(Err(e)) => {
            publish(&shared, &Snapshot::empty(&e));
            return idle(rx).await;
        }
        Err(_) => {
            publish(&shared, &Snapshot::empty("délai dépassé à l'initialisation du backend média"));
            return idle(rx).await;
        }
    };
    run_loop(backend, rx, shared, poll).await;
}

/// Backend unavailable: only wait for the stop signal.
async fn idle(mut rx: UnboundedReceiver<Msg>) {
    while let Some(msg) = rx.recv().await {
        if matches!(msg, Msg::Stop) {
            return;
        }
    }
}

async fn run_loop(
    mut backend: Box<dyn MediaBackend>,
    mut rx: UnboundedReceiver<Msg>,
    shared: Arc<Shared>,
    poll: Duration,
) {
    let mut ticker = tokio::time::interval(poll.max(Duration::from_millis(100)));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    ticker.tick().await; // the first tick is immediate, consume it here

    let mut thumbs: HashMap<String, ThumbEntry> = HashMap::new();
    let mut current_id = String::new();
    let mut last_sessions: Vec<MediaSession> = Vec::new();
    let mut last_error = String::new();
    let mut last_ts = now_ms();
    // Seeks in flight (requested position + deadline) and the local clock (position, sampled at)
    // used for sessions whose OS timeline reports nothing.
    let mut seeks: HashMap<String, (i64, Instant)> = HashMap::new();
    let mut clocks: HashMap<String, (i64, i64)> = HashMap::new();

    loop {
        tokio::select! {
            biased;
            msg = rx.recv() => match msg {
                None | Some(Msg::Stop) => break,
                Some(Msg::Command { id, cmd }) => {
                    let target = if id.is_empty() { current_id.clone() } else { id };
                    if target.is_empty() {
                        continue;
                    }
                    if let Command::Seek(ms) = cmd {
                        seeks.insert(target.clone(), (ms.max(0), Instant::now() + SEEK_HOLD));
                        clocks.insert(target.clone(), (ms.max(0), now_ms()));
                    }
                    match timeout(COMMAND_TIMEOUT, backend.command(&target, cmd)).await {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => eprintln!("[unity_media] commande refusée ({target}): {e}"),
                        Err(_) => eprintln!("[unity_media] commande expirée ({target})"),
                    }
                }
            },
            _ = ticker.tick() => {
                match timeout(POLL_TIMEOUT, backend.poll()).await {
                    Ok(Ok(mut sessions)) => {
                        update_thumbnails(backend.as_mut(), &mut sessions, &mut thumbs).await;

                        let smoothed = smooth(&mut sessions, &last_sessions, &mut seeks, &mut clocks);

                        current_id = sessions
                            .iter()
                            .find(|s| s.is_current)
                            .map(|s| s.id.clone())
                            .unwrap_or_default();

                        publish_thumbnails(&shared, &thumbs);

                        // Position drift is not a change: Unity keeps interpolating from the
                        // previous baseline, so the JSON (and its timestamp) only move when the
                        // track, the status or the artwork really change, plus a periodic resync.
                        let now = now_ms();
                        let changed = smoothed
                            || content_changed(&sessions, &last_sessions)
                            || seeks_backwards(&sessions, &last_sessions)
                            || !last_error.is_empty()
                            || (now - last_ts >= RESYNC_INTERVAL_MS && !sessions.is_empty());

                        if changed {
                            last_ts = now;
                            last_error.clear();
                            last_sessions = sessions;
                        }
                        publish(&shared, &Snapshot::at(last_sessions.clone(), String::new(), last_ts));
                    }
                    Ok(Err(e)) => {
                        last_error = e;
                        last_sessions.clear();
                        last_ts = now_ms();
                        publish(&shared, &Snapshot::at(Vec::new(), last_error.clone(), last_ts));
                    }
                    Err(_) => {
                        last_error = "délai dépassé pendant l'interrogation des médias".into();
                        last_sessions.clear();
                        last_ts = now_ms();
                        publish(&shared, &Snapshot::at(Vec::new(), last_error.clone(), last_ts));
                    }
                }
            }
        }
    }
}

/// Fetches the artwork only when the track changes, retrying a few times while it is produced.
async fn update_thumbnails(
    backend: &mut dyn MediaBackend,
    sessions: &mut [MediaSession],
    cache: &mut HashMap<String, ThumbEntry>,
) {
    const MAX_ATTEMPTS: u8 = 5;

    let alive: HashSet<String> = sessions.iter().map(|s| s.id.clone()).collect();
    cache.retain(|id, _| alive.contains(id));

    for session in sessions.iter_mut() {
        let key = format!("{}|{}|{}", session.title, session.artist, session.album);
        let entry = cache.entry(session.id.clone()).or_insert_with(|| ThumbEntry {
            key: String::new(),
            attempts: 0,
            rev: 0,
            data: None,
        });

        if entry.key != key {
            entry.key = key;
            entry.attempts = 0;
            entry.data = None;
        }

        if entry.data.is_none() && entry.attempts < MAX_ATTEMPTS {
            entry.attempts += 1;
            if let Ok(Some(bytes)) = timeout(THUMBNAIL_TIMEOUT, backend.thumbnail(&session.id)).await {
                if !bytes.is_empty() {
                    entry.data = Some(Arc::new(bytes));
                    entry.rev += 1;
                }
            }
        }

        session.has_thumbnail = entry.data.is_some();
        session.thumbnail_rev = entry.rev;
    }
}

/// Players are unreliable around two things: they drop the timeline while loading/buffering, and
/// they report position 0 while a seek is being applied. Both are smoothed here so the Unity side
/// only mirrors the snapshot.
fn smooth(
	sessions: &mut [MediaSession],
	previous: &[MediaSession],
	seeks: &mut HashMap<String, (i64, Instant)>,
	clocks: &mut HashMap<String, (i64, i64)>,
) -> bool {
	let now = Instant::now();
	let stamp = now_ms();
	let mut changed = false;

	seeks.retain(|id, (_, until)| now < *until && sessions.iter().any(|s| &s.id == id));
	clocks.retain(|id, _| sessions.iter().any(|s| &s.id == id));

	for session in sessions.iter_mut() {
		let prev = previous.iter().find(|p| p.id == session.id);

		// Empty timeline during a load/ad transition: keep the duration we already knew.
		if session.duration_ms <= 0 {
			if let Some(p) = prev.filter(|p| p.duration_ms > 0) {
				session.duration_ms = p.duration_ms;
				changed = true;
			}
		}

		// Seek in flight: show the requested position until the player confirms it (or times out).
		if let Some((target, until)) = seeks.get(&session.id).copied() {
			if (session.position_ms - target).abs() <= SEEK_CONFIRM_MS || now >= until {
				seeks.remove(&session.id);
				changed = true;
			} else {
				session.position_ms = target;
				clocks.insert(session.id.clone(), (target, stamp));
				changed = true;
				continue;
			}
		}

		// Windows has nothing usable for this session: either no timeline at all, or a position 0
		// republished while the same track was already further along (Firefox does this on a seek).
		// Keep our own clock so the bar does not rewind.
		let reset = session.position_ms <= 0
			&& prev.map_or(false, |p| {
				p.position_ms > 5_000 && p.title == session.title && p.artist == session.artist
			});
		let dead = reset || (session.position_ms <= 0 && session.duration_ms <= 0);

		if dead {
			let fallback = prev.map(|p| p.position_ms).unwrap_or(0);
			let (base, at) = clocks.get(&session.id).copied().unwrap_or((fallback, stamp));
			let pos = if session.status == PlaybackStatus::Playing {
				base + (stamp - at).max(0)
			} else {
				base
			};

			session.position_ms = pos;
			clocks.insert(session.id.clone(), (pos, stamp));
			changed = true;
			continue;
		}

		// A jump too large for normal playback is a seek done in the player itself.
		if prev.map_or(false, |p| session.position_ms > p.position_ms + 3_000) {
			changed = true;
		}

		// Keep the last readable position: a source that loses its timeline later must resume from
		// it instead of restarting the bar at 0.
		clocks.insert(session.id.clone(), (session.position_ms, stamp));
	}

	changed
}

/// Everything that is not the position: the position is expected to drift on every poll.
fn content_changed(next: &[MediaSession], previous: &[MediaSession]) -> bool {
    next.len() != previous.len()
        || next.iter().zip(previous).any(|(a, b)| {
            a.id != b.id
                || a.app_name != b.app_name
                || a.title != b.title
                || a.artist != b.artist
                || a.album != b.album
                || a.status != b.status
                || a.duration_ms != b.duration_ms
                || a.art_url != b.art_url
                || a.has_thumbnail != b.has_thumbnail
                || a.thumbnail_rev != b.thumbnail_rev
                || a.can_play != b.can_play
                || a.can_pause != b.can_pause
                || a.can_next != b.can_next
                || a.can_previous != b.can_previous
                || a.can_seek != b.can_seek
                || a.is_current != b.is_current
        })
}

/// A seek is the one position change interpolation cannot guess: the baseline must move at once.
fn seeks_backwards(next: &[MediaSession], previous: &[MediaSession]) -> bool {
    next.iter()
        .zip(previous)
        .any(|(a, b)| a.id == b.id && a.position_ms + 1_000 < b.position_ms)
}

fn publish(shared: &Shared, snapshot: &Snapshot) {
    *shared.snapshot_json.lock().unwrap_or_else(|e| e.into_inner()) = snapshot.to_json();
}

fn publish_thumbnails(shared: &Shared, cache: &HashMap<String, ThumbEntry>) {
    let mut map = shared.thumbnails.lock().unwrap_or_else(|e| e.into_inner());
    map.clear();
    for (id, entry) in cache {
        if let Some(data) = &entry.data {
            map.insert(id.clone(), Arc::clone(data));
        }
    }
}

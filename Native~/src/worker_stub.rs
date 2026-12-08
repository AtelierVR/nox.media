//! Mobile stub: the native library loads but media sessions cannot be read there (Android needs a
//! `NotificationListenerService`, iOS/visionOS are sandboxed). No async runtime is pulled in on
//! those targets.

use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::model::{Command, Snapshot};

enum Msg {
    Stop,
}

fn reason() -> &'static str {
    if cfg!(target_os = "android") {
        "Android : la lecture des sessions média exige un NotificationListenerService côté Java, absent de la lib native"
    } else if cfg!(any(target_os = "ios", target_os = "visionos")) {
        "iOS/visionOS : le sandbox interdit de lire les médias des autres applications"
    } else {
        "plateforme non supportée"
    }
}

pub struct Worker {
    tx: Sender<Msg>,
    snapshot_json: Arc<Mutex<String>>,
    handle: Option<JoinHandle<()>>,
}

impl Worker {
    pub fn start(_poll: Duration) -> Self {
        let snapshot_json = Arc::new(Mutex::new(Snapshot::empty(reason()).to_json()));
        let (tx, rx) = channel();
        let handle = thread::Builder::new()
            .name("unity_media".into())
            .spawn(move || {
                let _ = rx.recv();
            })
            .ok();
        Worker { tx, snapshot_json, handle }
    }

    pub fn snapshot_json(&self) -> String {
        self.snapshot_json.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn thumbnail(&self, _id: &str) -> Option<Arc<Vec<u8>>> {
        None
    }

    pub fn send_command(&self, _id: String, _cmd: Command) {}

    pub fn stop(mut self) {
        let _ = self.tx.send(Msg::Stop);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

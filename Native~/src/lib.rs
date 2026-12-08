//! unity_media : interface C (FFI) consommée par le wrapper C# d'Unity.
//!
//! Modèle : `unity_media_start` lance un thread qui interroge l'OS de façon asynchrone ;
//! Unity lit ensuite un snapshot JSON en cache (appel quasi instantané, jamais bloquant).

mod model;

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod platform;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod worker;

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
#[path = "worker_stub.rs"]
mod worker;

use std::ffi::{c_char, CStr, CString};
use std::ptr;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use model::{Command, Snapshot};
use worker::Worker;

static WORKER: Mutex<Option<Worker>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Worker>> {
    WORKER.lock().unwrap_or_else(|e| e.into_inner())
}

unsafe fn cstr_to_string(p: *const c_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    CStr::from_ptr(p).to_str().ok().map(str::to_owned)
}

/// Version of the C ABI. Bumped whenever the behaviour of the worker changes so the Unity log
/// shows which native build is actually loaded (a stale plugin is otherwise easy to miss).
#[no_mangle]
pub extern "C" fn unity_media_version() -> i32 {
    7
}

/// Démarre le thread de surveillance. Retourne 0 = démarré, 1 = déjà démarré.
#[no_mangle]
pub extern "C" fn unity_media_start(poll_interval_ms: u32) -> i32 {
    let mut guard = lock();
    if guard.is_some() {
        return 1;
    }
    let ms = poll_interval_ms.clamp(100, 10_000) as u64;
    *guard = Some(Worker::start(Duration::from_millis(ms)));
    0
}

/// Arrête le thread et libère les ressources. Sans danger si non démarré.
#[no_mangle]
pub extern "C" fn unity_media_stop() {
    let worker = lock().take();
    if let Some(w) = worker {
        w.stop();
    }
}

/// Snapshot JSON UTF-8 (à libérer avec `unity_media_free_string`).
#[no_mangle]
pub extern "C" fn unity_media_get_snapshot() -> *mut c_char {
    let json = match lock().as_ref() {
        Some(w) => w.snapshot_json(),
        None => Snapshot::empty("not started").to_json(),
    };
    CString::new(json).map(CString::into_raw).unwrap_or(ptr::null_mut())
}

#[no_mangle]
pub unsafe extern "C" fn unity_media_free_string(s: *mut c_char) {
    if !s.is_null() {
        drop(CString::from_raw(s));
    }
}

/// Image de la session (JPEG/PNG selon la source). Retourne NULL si aucune.
/// Le buffer doit être libéré avec `unity_media_free_bytes(ptr, len)`.
#[no_mangle]
pub unsafe extern "C" fn unity_media_get_thumbnail(session_id: *const c_char, out_len: *mut i32) -> *mut u8 {
    if !out_len.is_null() {
        *out_len = 0;
    }
    let Some(id) = cstr_to_string(session_id) else {
        return ptr::null_mut();
    };
    let data = match lock().as_ref() {
        Some(w) => w.thumbnail(&id),
        None => None,
    };
    let Some(data) = data else {
        return ptr::null_mut();
    };

    let boxed: Box<[u8]> = data.as_slice().to_vec().into_boxed_slice();
    let len = boxed.len();
    if !out_len.is_null() {
        *out_len = len as i32;
    }
    Box::into_raw(boxed) as *mut u8
}

#[no_mangle]
pub unsafe extern "C" fn unity_media_free_bytes(p: *mut u8, len: i32) {
    if p.is_null() || len <= 0 {
        return;
    }
    drop(Box::from_raw(ptr::slice_from_raw_parts_mut(p, len as usize)));
}

/// Envoie une commande (0 play, 1 pause, 2 toggle, 3 stop, 4 next, 5 previous, 6 seek(arg = ms)).
/// `session_id` NULL ou vide = session courante.
/// Retour : 0 = envoyée, -1 = non démarré, -2 = commande inconnue.
#[no_mangle]
pub unsafe extern "C" fn unity_media_command(session_id: *const c_char, command: i32, arg: i64) -> i32 {
    let id = cstr_to_string(session_id).unwrap_or_default();
    let Some(cmd) = Command::from_code(command, arg) else {
        return -2;
    };
    match lock().as_ref() {
        Some(w) => {
            w.send_command(id, cmd);
            0
        }
        None => -1,
    }
}

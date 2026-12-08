use crate::model::{Command, MediaSession};

/// Contract shared by the OS backends. Every method is asynchronous: the worker can run a poll,
/// a command and a thumbnail fetch without any of them blocking the others. Futures are `?Send`
/// because WinRT objects must stay on the worker's single thread.
#[async_trait::async_trait(?Send)]
pub trait MediaBackend {
    async fn poll(&mut self) -> Result<Vec<MediaSession>, String>;
    async fn thumbnail(&mut self, id: &str) -> Option<Vec<u8>>;
    async fn command(&mut self, id: &str, cmd: Command) -> Result<(), String>;
}

/// Largest accepted image size (guard against a malicious or broken source).
pub const MAX_THUMBNAIL_BYTES: u64 = 16 * 1024 * 1024;

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::new_backend;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::new_backend;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::new_backend;

//! Everything that differs between operating systems, behind small interfaces
//! (PLAN.md §6.6 portability rules): where files go, where secrets are kept, and the OS
//! media controls (media keys, now playing).
//! Only Linux is implemented for now; macOS and Windows follow in Phase 13. Later
//! additions: system tray, autostart, removable drives.
//!
//! Other crates must not use `directories`, `keyring`, or OS-specific paths directly.

pub mod media;
pub mod paths;
pub mod secrets;

pub use media::{
    MediaControls, MediaError, MediaEvent, MediaState, NoMediaControls, NowPlaying,
    system_media_controls,
};
pub use paths::Paths;
pub use secrets::{MemoryStore, PrivateFileStore, SecretError, SecretStore, system_keychain};

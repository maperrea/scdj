//! Everything that differs between operating systems, behind small interfaces
//! (PLAN.md §6.6 portability rules): where files go, where secrets are kept, the OS
//! media controls (media keys, now playing), and which drive a folder is on.
//! Only Linux is implemented for now; macOS and Windows follow in Phase 13. Later
//! additions: system tray, autostart.
//!
//! Other crates must not use `directories`, `keyring`, or OS-specific paths directly.

pub mod drives;
pub mod media;
pub mod paths;
pub mod secrets;

pub use drives::{COMPUTER_KEY, Mounts, Volume, VolumeKind, file_system_id, wake};
pub use media::{
    MediaControls, MediaError, MediaEvent, MediaState, NowPlaying, system_media_controls,
};
pub use paths::Paths;
pub use secrets::{PrivateFileStore, SecretError, SecretStore, system_keychain};

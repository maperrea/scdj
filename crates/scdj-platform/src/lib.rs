//! Everything that differs between operating systems, behind small interfaces
//! (PLAN.md §6.6 portability rules): where files go, and where secrets are kept.
//! Only Linux is implemented for now; macOS and Windows follow in Phase 13. Later
//! additions: system tray, autostart, removable drives, media controls.
//!
//! Other crates must not use `directories`, `keyring`, or OS-specific paths directly.

pub mod paths;
pub mod secrets;

pub use paths::Paths;
pub use secrets::{MemoryStore, PrivateFileStore, SecretError, SecretStore, system_keychain};

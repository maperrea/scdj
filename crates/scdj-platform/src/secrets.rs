//! Keeping secrets (the SoundCloud session token) out of plain config files.
//!
//! [`system_keychain`] is the OS keychain: on Linux the Secret Service (KWallet or GNOME
//! Keyring). [`PrivateFileStore`] keeps secrets in files only the user can read; it's the
//! fallback when no keychain is running.

use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("the system keychain is not available: {0}")]
    Unavailable(String),
    #[error("could not access the secret file: {0}")]
    Io(#[from] std::io::Error),
}

/// A place to keep named secrets.
pub trait SecretStore: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<String>, SecretError>;
    fn set(&self, name: &str, value: &str) -> Result<(), SecretError>;
    /// Deleting something that isn't there is not an error.
    fn delete(&self, name: &str) -> Result<(), SecretError>;
}

/// The OS keychain, with secrets filed under `service`.
pub fn system_keychain(service: &str) -> Box<dyn SecretStore> {
    #[cfg(target_os = "linux")]
    return Box::new(linux::SecretService {
        service: service.to_string(),
    });
    #[cfg(not(target_os = "linux"))]
    {
        let _ = service;
        Box::new(Unsupported)
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{SecretError, SecretStore};

    /// The freedesktop Secret Service over D-Bus (KWallet, GNOME Keyring).
    pub(super) struct SecretService {
        pub(super) service: String,
    }

    impl SecretService {
        fn entry(&self, name: &str) -> Result<keyring::Entry, SecretError> {
            keyring::Entry::new(&self.service, name).map_err(unavailable)
        }
    }

    fn unavailable(e: keyring::Error) -> SecretError {
        SecretError::Unavailable(e.to_string())
    }

    impl SecretStore for SecretService {
        fn get(&self, name: &str) -> Result<Option<String>, SecretError> {
            match self.entry(name)?.get_password() {
                Ok(value) => Ok(Some(value)),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(e) => Err(unavailable(e)),
            }
        }

        fn set(&self, name: &str, value: &str) -> Result<(), SecretError> {
            self.entry(name)?.set_password(value).map_err(unavailable)
        }

        fn delete(&self, name: &str) -> Result<(), SecretError> {
            match self.entry(name)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(unavailable(e)),
            }
        }
    }
}

/// Placeholder until the macOS/Windows keychains are wired up (Phase 13).
#[cfg(not(target_os = "linux"))]
struct Unsupported;

#[cfg(not(target_os = "linux"))]
impl SecretStore for Unsupported {
    fn get(&self, _: &str) -> Result<Option<String>, SecretError> {
        Err(SecretError::Unavailable(
            "not supported on this OS yet".into(),
        ))
    }
    fn set(&self, _: &str, _: &str) -> Result<(), SecretError> {
        Err(SecretError::Unavailable(
            "not supported on this OS yet".into(),
        ))
    }
    fn delete(&self, _: &str) -> Result<(), SecretError> {
        Ok(())
    }
}

/// Secrets as files in `dir`, one per name, readable only by the user (mode 0600).
/// Not encrypted: the protection is the file permissions.
pub struct PrivateFileStore {
    dir: PathBuf,
}

impl PrivateFileStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

impl SecretStore for PrivateFileStore {
    fn get(&self, name: &str) -> Result<Option<String>, SecretError> {
        match std::fs::read_to_string(self.path(name)) {
            Ok(value) => Ok(Some(value)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn set(&self, name: &str, value: &str) -> Result<(), SecretError> {
        write_private_file(&self.path(name), value)?;
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<(), SecretError> {
        match std::fs::remove_file(self.path(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

fn write_private_file(path: &Path, contents: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Written beside it and renamed over it, so a failed write can't leave an empty file.
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".{}.tmp", std::process::id()));
    let temporary = PathBuf::from(temporary);
    // One left by a crash would keep its own permissions.
    let _ = std::fs::remove_file(&temporary);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let write = || {
        let mut file = options.open(&temporary)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&temporary, path)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&temporary);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_files_round_trip_with_owner_only_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let store = PrivateFileStore::new(dir.path().join("nested"));
        assert_eq!(store.get("token").unwrap(), None);
        store.set("token", "secret").unwrap();
        assert_eq!(store.get("token").unwrap().as_deref(), Some("secret"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(store.path("token"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        store.delete("token").unwrap();
        store.delete("token").unwrap(); // twice is fine
        assert_eq!(store.get("token").unwrap(), None);
    }
}

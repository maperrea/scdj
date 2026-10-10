//! Stores the session token in the system keychain, or in a private file when no
//! keychain is available (both from `scdj-platform`).

use std::fmt;
use std::path::{Path, PathBuf};

use scdj_platform::{PrivateFileStore, SecretStore, system_keychain};
use tracing::{debug, warn};

use crate::{Result, SessionToken};

/// Keychain service and entry name (unchanged since the first version, so saved
/// sessions keep working).
const KEYCHAIN_SERVICE: &str = "scdj";
const SECRET_NAME: &str = "soundcloud-session";
/// Name of the fallback file in the config folder.
const FALLBACK_FILE: &str = "session";

/// Where a token is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    Keychain,
    File(PathBuf),
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Location::Keychain => f.write_str("the system keychain"),
            Location::File(path) => write!(f, "{} (no system keychain available)", path.display()),
        }
    }
}

pub struct SessionStore {
    keychain: Box<dyn SecretStore>,
    fallback: PrivateFileStore,
}

impl SessionStore {
    /// The system keychain, with `<config_dir>/session` as fallback.
    pub fn new(config_dir: &Path) -> Self {
        Self::with_stores(
            system_keychain(KEYCHAIN_SERVICE),
            PrivateFileStore::new(config_dir),
        )
    }

    /// Custom stores (tests use an in-memory or unavailable keychain).
    pub fn with_stores(keychain: Box<dyn SecretStore>, fallback: PrivateFileStore) -> Self {
        Self { keychain, fallback }
    }

    fn fallback_path(&self) -> PathBuf {
        self.fallback.path(FALLBACK_FILE)
    }

    pub fn load(&self) -> Result<Option<(SessionToken, Location)>> {
        match self.keychain.get(SECRET_NAME) {
            Ok(Some(token)) => return Ok(SessionToken::new(token).map(|t| (t, Location::Keychain))),
            Ok(None) => {}
            Err(e) => debug!(error = %e, "keychain not available, checking the session file"),
        }
        Ok(self
            .fallback
            .get(FALLBACK_FILE)?
            .and_then(SessionToken::new)
            .map(|t| (t, Location::File(self.fallback_path()))))
    }

    /// Saves to the keychain if possible, otherwise to a file only the user can read.
    pub fn save(&self, token: &SessionToken) -> Result<Location> {
        match self.keychain.set(SECRET_NAME, token.expose()) {
            Ok(()) => {
                // Don't leave an older copy in the fallback file.
                self.fallback.delete(FALLBACK_FILE)?;
                Ok(Location::Keychain)
            }
            Err(e) => {
                warn!(error = %e, "could not use the system keychain, saving to a private file");
                self.fallback.set(FALLBACK_FILE, token.expose())?;
                Ok(Location::File(self.fallback_path()))
            }
        }
    }

    /// Removes the token from the keychain and the file.
    pub fn clear(&self) -> Result<()> {
        if let Err(e) = self.keychain.delete(SECRET_NAME) {
            debug!(error = %e, "could not clear the keychain entry");
        }
        self.fallback.delete(FALLBACK_FILE)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use scdj_platform::MemoryStore;

    use super::*;

    fn token(value: &str) -> SessionToken {
        SessionToken::new(value).unwrap()
    }

    #[test]
    fn uses_the_keychain_when_it_works() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::with_stores(
            Box::new(MemoryStore::default()),
            PrivateFileStore::new(dir.path()),
        );
        assert!(store.load().unwrap().is_none());
        assert_eq!(store.save(&token("2-42-abc")).unwrap(), Location::Keychain);
        assert_eq!(
            store.load().unwrap(),
            Some((token("2-42-abc"), Location::Keychain))
        );
        assert!(
            !dir.path().join(FALLBACK_FILE).exists(),
            "no copy in a file"
        );
        store.clear().unwrap();
        assert!(store.load().unwrap().is_none());
    }

    #[test]
    fn falls_back_to_a_private_file_without_a_keychain() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::with_stores(
            Box::new(MemoryStore::unavailable()),
            PrivateFileStore::new(dir.path().join("nested")),
        );
        let path = dir.path().join("nested").join(FALLBACK_FILE);
        assert_eq!(
            store.save(&token("2-42-abc")).unwrap(),
            Location::File(path.clone())
        );
        assert_eq!(
            store.load().unwrap(),
            Some((token("2-42-abc"), Location::File(path.clone())))
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        store.clear().unwrap();
        assert!(store.load().unwrap().is_none());
        store.clear().unwrap(); // clearing twice is fine
    }

    #[test]
    fn saving_to_the_keychain_removes_an_older_file_copy() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FALLBACK_FILE), "old-token").unwrap();
        let store = SessionStore::with_stores(
            Box::new(MemoryStore::default()),
            PrivateFileStore::new(dir.path()),
        );
        // Before saving, the old file is still found.
        assert_eq!(store.load().unwrap().unwrap().0, token("old-token"));
        store.save(&token("new-token")).unwrap();
        assert!(!dir.path().join(FALLBACK_FILE).exists());
        assert_eq!(
            store.load().unwrap(),
            Some((token("new-token"), Location::Keychain))
        );
    }
}

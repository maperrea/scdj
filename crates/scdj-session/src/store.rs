//! Stores the session token in the system keychain, or in a private file when no
//! keychain is available (both from `scdj-platform`).
//!
//! The file is readable only by the user (0600) but not encrypted: without a keychain,
//! a key would have to be stored next to it. Firefox keeps the same cookie unencrypted
//! in its profile anyway. A token found in the file moves into the keychain as soon as
//! one is available.

use std::fmt;
use std::path::{Path, PathBuf};

use scdj_platform::{PrivateFileStore, SecretStore, system_keychain};
use tracing::{debug, info, warn};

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

impl Location {
    /// What to tell the user when the token isn't in a keychain.
    pub fn warning(&self) -> Option<String> {
        match self {
            Location::Keychain => None,
            Location::File(path) => Some(format!(
                "No system keychain (GNOME Keyring or KWallet) is running, so your SoundCloud \
                 login is saved in {}, a file only you can read but not encrypted. Start a \
                 keychain and ScDJ moves the login there the next time it starts.",
                path.display()
            )),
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

    fn with_stores(keychain: Box<dyn SecretStore>, fallback: PrivateFileStore) -> Self {
        Self { keychain, fallback }
    }

    fn file_location(&self) -> Location {
        Location::File(self.fallback.path(FALLBACK_FILE))
    }

    /// The saved token and where it is. The file only exists when the keychain couldn't be
    /// used, so it is newer than what the keychain has: it is moved there as soon as one is
    /// available. An empty file stands for a logout.
    pub fn load(&self) -> Result<Option<(SessionToken, Location)>> {
        // An unreadable file must not hide a good token in the keychain.
        let saved = self.fallback.get(FALLBACK_FILE).unwrap_or_else(|e| {
            warn!(error = %e, "could not read the session file, ignoring it");
            None
        });
        let Some(saved) = saved else {
            return Ok(match self.keychain.get(SECRET_NAME) {
                Ok(token) => token
                    .and_then(SessionToken::new)
                    .map(|token| (token, Location::Keychain)),
                Err(e) => {
                    debug!(error = %e, "keychain not available");
                    None
                }
            });
        };
        let token = SessionToken::new(saved);
        let moved = match &token {
            Some(token) => self.keychain.set(SECRET_NAME, token.expose()),
            None => self.keychain.delete(SECRET_NAME),
        };
        let location = match moved {
            Ok(()) => {
                self.fallback.delete(FALLBACK_FILE)?;
                info!("moved the session file into the system keychain");
                Location::Keychain
            }
            Err(e) => {
                debug!(error = %e, "keychain not available, using the session file");
                self.file_location()
            }
        };
        Ok(token.map(|token| (token, location)))
    }

    /// Saves to the keychain if possible, otherwise to a file only the user can read.
    pub fn save(&self, token: &SessionToken) -> Result<Location> {
        match self.keychain.set(SECRET_NAME, token.expose()) {
            Ok(()) => {
                self.fallback.delete(FALLBACK_FILE)?;
                Ok(Location::Keychain)
            }
            Err(e) => {
                warn!(error = %e, "could not use the system keychain, saving to a private file");
                self.fallback.set(FALLBACK_FILE, token.expose())?;
                Ok(self.file_location())
            }
        }
    }

    /// Removes the token. If the keychain can't be reached, an empty file is left so that
    /// [`Self::load`] ignores and later removes what the keychain may still have.
    pub fn clear(&self) -> Result<()> {
        match self.keychain.delete(SECRET_NAME) {
            Ok(()) => self.fallback.delete(FALLBACK_FILE)?,
            Err(e) => {
                debug!(error = %e, "could not clear the keychain entry");
                self.fallback.set(FALLBACK_FILE, "")?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    use scdj_platform::SecretError;

    use super::*;

    /// A keychain in memory that can be locked.
    #[derive(Clone, Default)]
    struct FakeKeychain {
        secret: Arc<Mutex<Option<String>>>,
        locked: Arc<AtomicBool>,
    }

    impl FakeKeychain {
        fn lock(&self, locked: bool) {
            self.locked.store(locked, Ordering::Relaxed);
        }

        fn access(&self, f: impl FnOnce(&mut Option<String>)) -> Result<(), SecretError> {
            if self.locked.load(Ordering::Relaxed) {
                return Err(SecretError::Unavailable("locked".into()));
            }
            f(&mut self.secret.lock().unwrap());
            Ok(())
        }
    }

    impl SecretStore for FakeKeychain {
        fn get(&self, _: &str) -> Result<Option<String>, SecretError> {
            let mut value = None;
            self.access(|secret| value = secret.clone())?;
            Ok(value)
        }
        fn set(&self, _: &str, value: &str) -> Result<(), SecretError> {
            self.access(|secret| *secret = Some(value.into()))
        }
        fn delete(&self, _: &str) -> Result<(), SecretError> {
            self.access(|secret| *secret = None)
        }
    }

    struct Fixture {
        dir: tempfile::TempDir,
        keychain: FakeKeychain,
        store: SessionStore,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let keychain = FakeKeychain::default();
            let store = SessionStore::with_stores(
                Box::new(keychain.clone()),
                PrivateFileStore::new(dir.path()),
            );
            Self {
                dir,
                keychain,
                store,
            }
        }

        fn file(&self) -> PathBuf {
            self.dir.path().join(FALLBACK_FILE)
        }

        fn load(&self) -> Option<(String, Location)> {
            let loaded = self.store.load().unwrap();
            loaded.map(|(token, location)| (token.expose().to_string(), location))
        }
    }

    fn token(value: &str) -> SessionToken {
        SessionToken::new(value).unwrap()
    }

    #[test]
    fn uses_the_keychain_when_it_works() {
        let f = Fixture::new();
        assert_eq!(f.load(), None);
        assert_eq!(f.store.save(&token("a")).unwrap(), Location::Keychain);
        assert_eq!(f.load(), Some(("a".into(), Location::Keychain)));
        assert!(!f.file().exists(), "no copy in a file");
        f.store.clear().unwrap();
        assert_eq!(f.load(), None);
    }

    #[test]
    fn a_file_token_moves_into_the_keychain_once_one_is_available() {
        let f = Fixture::new();
        f.keychain.lock(true);
        let location = f.store.save(&token("a")).unwrap();
        assert_eq!(location, Location::File(f.file()));
        assert!(location.warning().unwrap().contains("not encrypted"));
        assert_eq!(f.load(), Some(("a".into(), location)));

        f.keychain.lock(false);
        assert_eq!(f.load(), Some(("a".into(), Location::Keychain)));
        assert!(!f.file().exists());
        assert_eq!(f.load(), Some(("a".into(), Location::Keychain)));
    }

    #[test]
    fn a_login_while_the_keychain_is_locked_replaces_the_older_one() {
        let f = Fixture::new();
        f.store.save(&token("old")).unwrap();
        f.keychain.lock(true);
        f.store.save(&token("new")).unwrap();
        f.keychain.lock(false);
        assert_eq!(f.load(), Some(("new".into(), Location::Keychain)));
        assert_eq!(f.keychain.get("").unwrap().as_deref(), Some("new"));
    }

    #[test]
    fn a_logout_while_the_keychain_is_locked_lasts() {
        let f = Fixture::new();
        f.store.save(&token("a")).unwrap();
        f.keychain.lock(true);
        f.store.clear().unwrap();
        assert_eq!(f.load(), None);
        f.keychain.lock(false);
        assert_eq!(f.load(), None);
        assert_eq!(f.keychain.get("").unwrap(), None);
        assert!(!f.file().exists());
    }

    #[test]
    fn an_unreadable_file_does_not_hide_the_keychain_token() {
        let f = Fixture::new();
        f.store.save(&token("a")).unwrap();
        std::fs::write(f.file(), [0xff, 0xfe]).unwrap();
        assert_eq!(f.load(), Some(("a".into(), Location::Keychain)));
    }

    #[test]
    fn saving_to_the_keychain_removes_an_older_file_copy() {
        let f = Fixture::new();
        std::fs::write(f.file(), "old").unwrap();
        f.store.save(&token("new")).unwrap();
        assert!(!f.file().exists());
        assert_eq!(f.load(), Some(("new".into(), Location::Keychain)));
    }
}

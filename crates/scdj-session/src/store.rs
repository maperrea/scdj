//! Stores the session token in the system keychain (Secret Service: KWallet or
//! GNOME Keyring), or in a private file when no keychain is available.

use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};

use tracing::{debug, warn};

use crate::{Result, SessionToken};

const KEYCHAIN_SERVICE: &str = "scdj";
const KEYCHAIN_USER: &str = "soundcloud-session";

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
    fallback_file: PathBuf,
    use_keychain: bool,
}

impl SessionStore {
    /// Keychain first, `<config_dir>/session` as fallback.
    pub fn new(config_dir: &Path) -> Self {
        Self {
            fallback_file: config_dir.join("session"),
            use_keychain: true,
        }
    }

    /// Only the file, never the keychain (for tests).
    pub fn file_only(path: PathBuf) -> Self {
        Self {
            fallback_file: path,
            use_keychain: false,
        }
    }

    pub fn load(&self) -> Result<Option<(SessionToken, Location)>> {
        if self.use_keychain {
            match keychain_entry().and_then(|e| e.get_password()) {
                Ok(token) => return Ok(SessionToken::new(token).map(|t| (t, Location::Keychain))),
                Err(keyring::Error::NoEntry) => {}
                Err(e) => debug!(error = %e, "keychain not available, checking the session file"),
            }
        }
        match std::fs::read_to_string(&self.fallback_file) {
            Ok(token) => {
                Ok(SessionToken::new(token)
                    .map(|t| (t, Location::File(self.fallback_file.clone()))))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Saves to the keychain if possible, otherwise to a file only the user can read.
    pub fn save(&self, token: &SessionToken) -> Result<Location> {
        if self.use_keychain {
            match keychain_entry().and_then(|e| e.set_password(token.expose())) {
                Ok(()) => {
                    // Don't leave an older copy in the fallback file.
                    remove_if_exists(&self.fallback_file)?;
                    return Ok(Location::Keychain);
                }
                Err(e) => {
                    warn!(error = %e, "could not use the system keychain, saving to a private file")
                }
            }
        }
        write_private_file(&self.fallback_file, token.expose())?;
        Ok(Location::File(self.fallback_file.clone()))
    }

    /// Removes the token from the keychain and the file.
    pub fn clear(&self) -> Result<()> {
        if self.use_keychain {
            match keychain_entry().and_then(|e| e.delete_credential()) {
                Ok(()) | Err(keyring::Error::NoEntry) => {}
                Err(e) => debug!(error = %e, "could not clear the keychain entry"),
            }
        }
        remove_if_exists(&self.fallback_file)
    }
}

fn keychain_entry() -> keyring::Result<keyring::Entry> {
    keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_USER)
}

fn remove_if_exists(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

fn write_private_file(path: &Path, contents: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(contents.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_store_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/session");
        let store = SessionStore::file_only(path.clone());
        assert!(store.load().unwrap().is_none());

        let token = SessionToken::new("2-42-abc").unwrap();
        assert_eq!(store.save(&token).unwrap(), Location::File(path.clone()));
        let (loaded, location) = store.load().unwrap().unwrap();
        assert_eq!(loaded, token);
        assert_eq!(location, Location::File(path.clone()));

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
}

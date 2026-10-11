//! SoundCloud session handling: finding the login of a browser the user is already
//! signed in with, and storing the session token safely.
//!
//! The session token (the `oauth_token` cookie of soundcloud.com) gives full access to
//! the account. It is wrapped in [`SessionToken`] so it never shows up in logs or
//! `Debug` output.

pub mod browser;
pub mod login;
pub mod store;

use std::fmt;

pub use browser::{FoundSession, find_soundcloud_sessions};
pub use login::{LoginError, LoginEvent, LoginOptions, SIGNIN_URL, find_logged_in_accounts};
pub use store::{Location, SessionStore};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("could not read the browser's cookie database: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("could not store the secret: {0}")]
    Secret(#[from] scdj_platform::SecretError),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A SoundCloud session token. Its `Debug` output is redacted.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SessionToken(String);

impl SessionToken {
    /// `None` for empty or whitespace-only input.
    pub fn new(token: impl Into<String>) -> Option<Self> {
        let token = token.into().trim().to_string();
        (!token.is_empty()).then_some(Self(token))
    }

    /// The raw token, for the `Authorization` header and secure storage only.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionToken(<redacted>)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_redacted_in_debug_output() {
        let token = SessionToken::new("2-123456-secret").unwrap();
        assert_eq!(format!("{token:?}"), "SessionToken(<redacted>)");
        assert_eq!(token.expose(), "2-123456-secret");
    }

    #[test]
    fn empty_tokens_are_rejected() {
        assert!(SessionToken::new("  ").is_none());
        assert_eq!(SessionToken::new(" abc\n").unwrap().expose(), "abc");
    }
}

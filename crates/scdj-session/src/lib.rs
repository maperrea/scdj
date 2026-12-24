//! SoundCloud session handling: finding the login of a browser the user is already
//! signed in with, and storing the session token safely.
//!
//! The session token (the `oauth_token` cookie of soundcloud.com) gives full access to
//! the account. It is wrapped in [`SessionToken`] so it never shows up in logs or
//! `Debug` output.

mod browser;
mod login;
mod store;

use std::fmt;

pub use browser::FoundSession;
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

/// Environment variable holding a session token; overrides the saved login. (Not a
/// command-line flag, so the token never ends up in shell history.)
pub const TOKEN_ENV: &str = "SCDJ_SC_OAUTH_TOKEN";

/// A SoundCloud session token. Its `Debug` output is redacted.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SessionToken(String);

impl SessionToken {
    /// `None` for empty or whitespace-only input.
    pub fn new(token: impl Into<String>) -> Option<Self> {
        let token = token.into().trim().to_string();
        (!token.is_empty()).then_some(Self(token))
    }

    /// The token in [`TOKEN_ENV`], if it is set.
    pub fn from_env() -> Option<Self> {
        std::env::var(TOKEN_ENV).ok().and_then(Self::new)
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

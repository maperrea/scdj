//! Finding a working SoundCloud login: first in the user's browsers, otherwise by opening
//! soundcloud.com and waiting until the user has logged in there.
//!
//! Checking whether a session works (asking SoundCloud who it belongs to) is up to the
//! caller, so this crate doesn't depend on the API client.

use std::collections::HashSet;
use std::fmt::Display;
use std::future::Future;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::SessionToken;
use crate::browser::{FoundSession, find_soundcloud_sessions};

pub const SIGNIN_URL: &str = "https://soundcloud.com/signin";

/// How often to look for a new login while waiting.
const POLL_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Debug, Clone)]
pub struct LoginOptions {
    /// Open soundcloud.com in the browser if no working login is found.
    pub open_browser: bool,
    /// How long to wait for a login in the browser.
    pub timeout: Duration,
}

impl Default for LoginOptions {
    fn default() -> Self {
        Self {
            open_browser: true,
            timeout: Duration::from_secs(300),
        }
    }
}

/// What the login flow is doing, for progress messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginEvent {
    /// Looking at the browsers' cookies.
    Searching,
    /// No working login found; soundcloud.com was opened in the browser.
    BrowserOpened,
    /// No working login found and the browser could not be opened.
    BrowserOpenFailed(String),
}

#[derive(Debug, thiserror::Error)]
pub enum LoginError {
    #[error(
        "no logged-in SoundCloud session found in a supported browser (Firefox and Firefox-based browsers)"
    )]
    NotFound,
    #[error(
        "timed out waiting for a SoundCloud login. Only Firefox and Firefox-based browsers are supported so far"
    )]
    TimedOut,
    /// It may well work, so there's no point in opening the browser or waiting on.
    #[error("found a SoundCloud login, but could not check it: {0}")]
    CheckFailed(String),
}

/// Finds the accounts logged in in the user's browsers, opening soundcloud.com and
/// waiting for a login if there is none.
///
/// `check` asks SoundCloud about a session and returns the account's id and data, or
/// `None` if the session doesn't work (expired, logged out); an error if it couldn't find
/// out. Accounts are returned without duplicates, most recently used browser profile first.
pub async fn find_logged_in_accounts<T, E, F, Fut>(
    home: &Path,
    options: &LoginOptions,
    mut check: F,
    on_event: impl Fn(LoginEvent),
) -> Result<Vec<(FoundSession, T)>, LoginError>
where
    F: FnMut(SessionToken) -> Fut,
    Fut: Future<Output = Result<Option<(u64, T)>, E>>,
    E: Display,
{
    on_event(LoginEvent::Searching);
    let found = find_soundcloud_sessions(home);
    let mut accounts = check_all(&found, &mut check).await?;
    if !accounts.is_empty() {
        return Ok(accounts);
    }
    if !options.open_browser {
        return Err(LoginError::NotFound);
    }

    let mut known: HashSet<SessionToken> = found.into_iter().map(|s| s.token).collect();
    match open::that_detached(SIGNIN_URL) {
        Ok(()) => on_event(LoginEvent::BrowserOpened),
        Err(e) => on_event(LoginEvent::BrowserOpenFailed(e.to_string())),
    }
    let deadline = Instant::now() + options.timeout;
    while accounts.is_empty() {
        if Instant::now() >= deadline {
            return Err(LoginError::TimedOut);
        }
        tokio::time::sleep(POLL_INTERVAL).await;
        let new: Vec<FoundSession> = find_soundcloud_sessions(home)
            .into_iter()
            .filter(|s| !known.contains(&s.token))
            .collect();
        if new.is_empty() {
            continue;
        }
        accounts = check_all(&new, &mut check).await?;
        // Don't try rejected sessions again.
        known.extend(new.into_iter().map(|s| s.token));
    }
    Ok(accounts)
}

/// The accounts of the sessions that work. Fails if there are none and a session couldn't
/// be checked.
async fn check_all<T, E, F, Fut>(
    sessions: &[FoundSession],
    check: &mut F,
) -> Result<Vec<(FoundSession, T)>, LoginError>
where
    F: FnMut(SessionToken) -> Fut,
    Fut: Future<Output = Result<Option<(u64, T)>, E>>,
    E: Display,
{
    let mut accounts: Vec<(FoundSession, T)> = Vec::new();
    let mut ids = HashSet::new();
    let mut failed = None;
    for session in sessions {
        match check(session.token.clone()).await {
            Ok(Some((id, account))) if ids.insert(id) => accounts.push((session.clone(), account)),
            Ok(_) => {}
            Err(e) => failed = Some(LoginError::CheckFailed(e.to_string())),
        }
    }
    match failed {
        Some(e) if accounts.is_empty() => Err(e),
        _ => Ok(accounts),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::tests::{FUTURE, make_profile};

    /// What `find_logged_in_accounts` finds in browsers with these tokens, without opening
    /// one. Everything but "expired" and "unknown" belongs to account 42.
    async fn find(tokens: &[&str]) -> Result<Vec<u64>, LoginError> {
        let home = tempfile::tempdir().unwrap();
        for (i, token) in tokens.iter().enumerate() {
            let cookie = ("oauth_token", *token, ".soundcloud.com", FUTURE, 1);
            let dir = format!("{i}.default");
            make_profile(home.path(), ".mozilla/firefox", &dir, &[cookie]);
        }
        let options = LoginOptions {
            open_browser: false,
            ..LoginOptions::default()
        };
        let check = |token: SessionToken| async move {
            match token.expose() {
                "expired" => Ok(None),
                "unknown" => Err("offline"),
                _ => Ok(Some((42, 42))),
            }
        };
        let accounts = find_logged_in_accounts(home.path(), &options, check, |_| {}).await?;
        Ok(accounts.into_iter().map(|(_, account)| account).collect())
    }

    #[tokio::test]
    async fn returns_working_accounts_without_duplicates() {
        let tokens = ["a", "b-same-account", "expired", "unknown"];
        assert_eq!(find(&tokens).await.unwrap(), [42]);
    }

    #[tokio::test]
    async fn a_login_that_could_not_be_checked_is_not_a_rejected_one() {
        assert!(matches!(
            find(&["expired"]).await,
            Err(LoginError::NotFound)
        ));
        assert!(matches!(
            find(&["expired", "unknown"]).await,
            Err(LoginError::CheckFailed(e)) if e == "offline"
        ));
    }
}

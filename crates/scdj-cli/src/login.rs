//! `scdj login`: finds the SoundCloud account you're logged in with in your browser,
//! or opens the browser so you can log in, then stores the session securely.

use std::collections::HashSet;
use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use scdj_session::{FoundSession, SessionStore, SessionToken, find_soundcloud_sessions};
use scdj_soundcloud::{Client, Config, User};
use tracing::debug;

const SIGNIN_URL: &str = "https://soundcloud.com/signin";
const POLL_INTERVAL: Duration = Duration::from_secs(3);

pub struct LoginOptions {
    /// Don't open a browser if no login is found.
    pub no_browser: bool,
    /// How long to wait for a login in the browser.
    pub timeout: Duration,
}

pub async fn login(
    client: &Client,
    base: &Config,
    store: &SessionStore,
    home: &Path,
    options: LoginOptions,
) -> Result<User> {
    // All probe clients share one client_id, so it's discovered at most once.
    let client_id = client.client_id().await?;
    let probe_config = Config {
        client_id: Some(client_id),
        raw_dump_dir: None,
        ..base.clone()
    };

    eprintln!(
        "Looking for a SoundCloud login in your browsers (only the soundcloud.com login cookie is read)…"
    );
    let found = find_soundcloud_sessions(home);
    let mut accounts = validate(&found, &probe_config).await;

    if accounts.is_empty() {
        if options.no_browser {
            bail!(
                "no logged-in SoundCloud session found in a supported browser (Firefox and Firefox-based browsers).\n\
                 Log in on soundcloud.com in Firefox and run `scdj login` again."
            );
        }
        let mut known: HashSet<SessionToken> = found.into_iter().map(|s| s.token).collect();
        eprintln!(
            "No logged-in SoundCloud session found. Opening {SIGNIN_URL} in your browser:\n\
             log in there (in Firefox or a Firefox-based browser) and this continues automatically.\n\
             If you're already logged in there, just reload the page. Press Ctrl+C to cancel."
        );
        if let Err(e) = open::that_detached(SIGNIN_URL) {
            eprintln!("Could not open a browser ({e}). Open {SIGNIN_URL} yourself.");
        }

        let deadline = Instant::now() + options.timeout;
        while accounts.is_empty() {
            if Instant::now() >= deadline {
                bail!(
                    "timed out waiting for a SoundCloud login. Only Firefox and Firefox-based browsers \
                     are supported so far; if you use another browser, set SCDJ_SC_OAUTH_TOKEN instead (see README)."
                );
            }
            tokio::time::sleep(POLL_INTERVAL).await;
            let new: Vec<FoundSession> = find_soundcloud_sessions(home)
                .into_iter()
                .filter(|s| !known.contains(&s.token))
                .collect();
            if new.is_empty() {
                continue;
            }
            accounts = validate(&new, &probe_config).await;
            // Don't try rejected tokens again.
            known.extend(new.into_iter().map(|s| s.token));
        }
    }

    let (session, user) = choose(accounts)?;
    let location = store
        .save(&session.token)
        .context("could not save the session")?;
    eprintln!(
        "Logged in as {} (found in {}, profile \"{}\"). Session saved in {location}.",
        crate::describe(&user),
        session.browser,
        session.profile,
    );
    Ok(user)
}

/// Checks each session with SoundCloud and returns the accounts that work,
/// without duplicates (the same account can be logged in in several profiles).
async fn validate(sessions: &[FoundSession], probe_config: &Config) -> Vec<(FoundSession, User)> {
    let mut accounts: Vec<(FoundSession, User)> = Vec::new();
    for session in sessions {
        let probe = Client::new(Config {
            oauth_token: Some(session.token.expose().to_string()),
            ..probe_config.clone()
        });
        match probe {
            Ok(probe) => match probe.me().await {
                Ok(user) if !accounts.iter().any(|(_, u)| u.id == user.id) => {
                    accounts.push((session.clone(), user));
                }
                Ok(_) => {}
                Err(e) => debug!(
                    browser = session.browser,
                    profile = %session.profile,
                    error = %e,
                    "SoundCloud did not accept this session (expired?)"
                ),
            },
            Err(e) => debug!(error = %e, "could not create a client"),
        }
    }
    accounts
}

/// Picks the account to use: the only one, or ask when there are several.
fn choose(mut accounts: Vec<(FoundSession, User)>) -> Result<(FoundSession, User)> {
    if accounts.len() == 1 || !std::io::stdin().is_terminal() {
        if accounts.len() > 1 {
            eprintln!("Several SoundCloud accounts found; using the most recently used one.");
        }
        return accounts.into_iter().next().context("no account");
    }
    eprintln!("Several SoundCloud accounts are logged in:");
    for (i, (session, user)) in accounts.iter().enumerate() {
        eprintln!(
            "  {}. {}  ({}, profile \"{}\")",
            i + 1,
            crate::describe(user),
            session.browser,
            session.profile
        );
    }
    loop {
        eprint!("Which one should scdj use? [1-{}] ", accounts.len());
        std::io::stderr().flush()?;
        let mut line = String::new();
        if std::io::stdin().lock().read_line(&mut line)? == 0 {
            bail!("no account chosen");
        }
        if let Ok(n) = line.trim().parse::<usize>()
            && (1..=accounts.len()).contains(&n)
        {
            return Ok(accounts.swap_remove(n - 1));
        }
    }
}

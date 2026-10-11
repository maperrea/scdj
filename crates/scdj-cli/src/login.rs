//! `scdj login`: finds the SoundCloud account you're logged in with in your browser,
//! or opens the browser so you can log in, then stores the session securely.

use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use scdj_session::login::SIGNIN_URL;
use scdj_session::{
    FoundSession, LoginError, LoginEvent, LoginOptions, SessionStore, find_logged_in_accounts,
};
use scdj_soundcloud::{Client, Config, ScUser, SoundCloudSource};

pub struct CliLoginOptions {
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
    options: CliLoginOptions,
) -> Result<ScUser> {
    // All probe clients share one client_id, so it's discovered at most once.
    let client_id = client.client_id().await?;
    let probe_config = Config {
        client_id: Some(client_id),
        raw_dump_dir: None,
        ..base.clone()
    };
    let login_options = LoginOptions {
        open_browser: !options.no_browser,
        timeout: options.timeout,
        ..LoginOptions::default()
    };

    let accounts = find_logged_in_accounts(
        home,
        &login_options,
        |token| {
            let config = Config {
                oauth_token: Some(token.expose().to_string()),
                ..probe_config.clone()
            };
            async move {
                let user = Client::new(config).ok()?.me().await.ok()?;
                Some((user.id, user))
            }
        },
        |event| match event {
            LoginEvent::Searching => eprintln!(
                "Looking for a SoundCloud login in your browsers (only the soundcloud.com login cookie is read)…"
            ),
            LoginEvent::BrowserOpened => eprintln!(
                "No logged-in SoundCloud session found. Opening {SIGNIN_URL} in your browser:\n\
                 log in there (in Firefox or a Firefox-based browser) and this continues automatically.\n\
                 If you're already logged in there, just reload the page. Press Ctrl+C to cancel."
            ),
            LoginEvent::BrowserOpenFailed(e) => {
                eprintln!("Could not open a browser ({e}). Open {SIGNIN_URL} yourself.")
            }
        },
    )
    .await
    .map_err(|e| match e {
        LoginError::NotFound => anyhow::anyhow!(
            "{e}.\nLog in on soundcloud.com in Firefox and run `scdj login` again."
        ),
        LoginError::TimedOut => anyhow::anyhow!(
            "{e}; if you use another browser, set SCDJ_SC_OAUTH_TOKEN instead (see README)."
        ),
    })?;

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
    if let Some(warning) = location.warning() {
        eprintln!("Note: {warning}");
    }
    Ok(user)
}

/// Picks the account to use: the only one, or ask when there are several.
fn choose(mut accounts: Vec<(FoundSession, ScUser)>) -> Result<(FoundSession, ScUser)> {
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

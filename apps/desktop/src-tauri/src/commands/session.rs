//! Session commands: login state, login, logout.

use scdj_session::{LoginEvent, LoginOptions, SessionToken, find_logged_in_accounts};
use scdj_soundcloud::{Client, ScUser, SoundCloudSource};
use tauri::{AppHandle, Emitter, State};
use tracing::info;

use super::{CmdResult, err};
use crate::dto::{Account, LoginMethod, LoginProgress, SessionState};
use crate::login_window;
use crate::state::{AppState, lock};

#[tauri::command]
pub async fn session_state(state: State<'_, AppState>) -> CmdResult<SessionState> {
    let client = state.client();
    if !client.is_signed_in() {
        return Ok(SessionState {
            account: None,
            from_env: false,
            problem: None,
            storage_warning: None,
            offline: false,
        });
    }
    let result = client.me().await;
    state.remember_client_id().await;
    Ok(match result {
        Ok(user) => {
            let account = Account::from(&user);
            state.remember_session_account(Some(&account));
            SessionState {
                account: Some(account),
                from_env: state.from_env,
                problem: None,
                storage_warning: state.token_warning(),
                offline: false,
            }
        }
        // Offline: keep the login, and show who it belongs to from last time.
        Err(e) if e.is_network() => {
            info!(error = %e, "SoundCloud can't be reached; using the remembered account");
            SessionState {
                account: state.session_account(),
                from_env: state.from_env,
                problem: None,
                storage_warning: state.token_warning(),
                offline: true,
            }
        }
        Err(e) => SessionState {
            account: None,
            from_env: state.from_env,
            problem: Some(format!(
                "Your saved SoundCloud session no longer works (expired or logged out?): {e}"
            )),
            storage_warning: None,
            offline: false,
        },
    })
}

/// The account of the saved login as remembered on this device, without asking
/// SoundCloud (so it shows at once, also offline); `session_state` confirms it.
#[tauri::command]
pub fn remembered_account(state: State<'_, AppState>) -> Option<Account> {
    if state.client().is_signed_in() {
        state.session_account()
    } else {
        None
    }
}

/// Logs in through the ScDJ login window, or with the login of a Firefox-family browser
/// (which opens soundcloud.com there and waits up to 5 minutes if needed). Sends
/// `login-progress` events. Closing the login window cancels: no account, no error.
#[tauri::command]
pub async fn login(
    app: AppHandle,
    state: State<'_, AppState>,
    method: LoginMethod,
) -> CmdResult<SessionState> {
    // Discover the client_id once, so the probe clients share it.
    state.client().client_id().await.map_err(err)?;
    let probe = state.config_with(None).await;
    let account_of = |token: SessionToken| {
        let config = scdj_soundcloud::Config {
            oauth_token: Some(token.expose().to_string()),
            ..probe.clone()
        };
        async move { Client::new(config).ok()?.me().await.ok() }
    };

    let (token, user, source) = match method {
        LoginMethod::Window => {
            let _ = app.emit("login-progress", LoginProgress::WindowOpened);
            match login_window::sign_in(&app, account_of).await? {
                Some((token, user)) => (token, user, "the login window"),
                None => return Ok(signed_out()),
            }
        }
        LoginMethod::Browser => {
            let home = scdj_platform::Paths::detect()
                .ok_or("could not find your home directory")?
                .home;
            let accounts = find_logged_in_accounts(
                &home,
                &LoginOptions::default(),
                |token: SessionToken| {
                    let user = account_of(token);
                    async move { user.await.map(|user| (user.id, user)) }
                },
                |event| {
                    let progress = match event {
                        LoginEvent::Searching => LoginProgress::Searching,
                        LoginEvent::BrowserOpened => LoginProgress::BrowserOpened,
                        LoginEvent::BrowserOpenFailed(error) => {
                            LoginProgress::BrowserOpenFailed { error }
                        }
                    };
                    let _ = app.emit("login-progress", progress);
                },
            )
            .await
            .map_err(err)?;
            // Several accounts: use the most recently used browser profile.
            let (session, user): (_, ScUser) =
                accounts.into_iter().next().ok_or("no account found")?;
            (session.token, user, session.browser)
        }
    };

    let location = state.store.save(&token).map_err(err)?;
    info!(%location, %source, "logged in");
    *lock(&state.token_location) = Some(location);
    state.set_session(Some(&token)).await?;
    clear_caches(&state);
    let account = Account::from(&user);
    state.remember_session_account(Some(&account));
    Ok(SessionState {
        account: Some(account),
        from_env: false,
        problem: None,
        storage_warning: state.token_warning(),
        offline: false,
    })
}

fn signed_out() -> SessionState {
    SessionState {
        account: None,
        from_env: false,
        problem: None,
        storage_warning: None,
        offline: false,
    }
}

#[tauri::command]
pub async fn logout(state: State<'_, AppState>) -> CmdResult<SessionState> {
    state.store.clear().map_err(err)?;
    *lock(&state.token_location) = None;
    state.remember_session_account(None);
    state.set_session(None).await?;
    clear_caches(&state);
    Ok(SessionState {
        account: None,
        from_env: false,
        problem: None,
        storage_warning: None,
        offline: false,
    })
}

fn clear_caches(state: &AppState) {
    lock(&state.tracks).clear();
    lock(&state.playlists).clear();
}

/// The profile given, or the logged-in account.
pub(super) async fn target_user(client: &Client, profile: Option<&str>) -> CmdResult<ScUser> {
    match profile.map(str::trim).filter(|p| !p.is_empty()) {
        Some(profile) => client.resolve_user(profile).await.map_err(err),
        None if client.is_signed_in() => client.me().await.map_err(err),
        None => Err("Log in, or enter a profile to browse.".into()),
    }
}

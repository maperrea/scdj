//! Session commands: login state, login, logout.

use scdj_core::SessionAccount;
use scdj_session::{LoginEvent, LoginOptions, SessionToken, find_logged_in_accounts};
use scdj_soundcloud::{Client, ScUser, SoundCloudSource};
use tauri::{AppHandle, Emitter, State};
use tracing::info;

use super::{CmdResult, err};
use crate::dto::{LoginMethod, LoginProgress, SessionState};
use crate::login_window;
use crate::state::{AppState, lock};

#[tauri::command]
pub async fn session_state(state: State<'_, AppState>) -> CmdResult<SessionState> {
    let client = state.client();
    if !client.is_signed_in() {
        return Ok(SessionState::default());
    }
    let result = client.me().await;
    state.remember_client_id().await;
    let session = SessionState {
        from_env: state.from_env,
        storage_warning: state.token_warning(),
        ..Default::default()
    };
    Ok(match result {
        Ok(user) => {
            let account = SessionAccount::from(&user);
            state.remember_session_account(Some(&account));
            SessionState {
                account: Some(account),
                ..session
            }
        }
        Err(e) if e.is_auth() => SessionState {
            problem: Some(format!(
                "Your saved SoundCloud session no longer works (expired or logged out?): {e}"
            )),
            storage_warning: None,
            ..session
        },
        // Not the session's fault: keep the login, and show who it belongs to from last time.
        Err(e) => {
            info!(error = %e, "could not check the session; using the remembered account");
            let offline = e.is_network();
            SessionState {
                account: state.session_account(),
                problem: (!offline).then(|| format!("Couldn't check your SoundCloud session: {e}")),
                offline,
                ..session
            }
        }
    })
}

/// The account of the saved login as remembered on this device, without asking
/// SoundCloud (so it shows at once, also offline); `session_state` confirms it.
#[tauri::command]
pub fn remembered_account(state: State<'_, AppState>) -> Option<SessionAccount> {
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
    let client = state.client();
    let account_of = |token: SessionToken| {
        let client = client.clone();
        async move { client.account_of(token.expose()).await }
    };

    let (token, user, source) = match method {
        LoginMethod::Window => {
            // Without one no login can be checked: say so before opening the window.
            client.client_id().await.map_err(err)?;
            let _ = app.emit("login-progress", LoginProgress::WindowOpened);
            match login_window::sign_in(&app, account_of).await? {
                Some((token, user)) => (token, user, "the login window"),
                None => return Ok(SessionState::default()),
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
                    async move { user.await.map(|user| user.map(|user| (user.id, user))) }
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
    state.set_session(Some(&token));
    clear_caches(&state);
    let account = SessionAccount::from(&user);
    state.remember_session_account(Some(&account));
    Ok(SessionState {
        account: Some(account),
        storage_warning: state.token_warning(),
        ..Default::default()
    })
}

#[tauri::command]
pub async fn logout(state: State<'_, AppState>) -> CmdResult<SessionState> {
    state.store.clear().map_err(err)?;
    *lock(&state.token_location) = None;
    state.remember_session_account(None);
    state.set_session(None);
    clear_caches(&state);
    Ok(SessionState::default())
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

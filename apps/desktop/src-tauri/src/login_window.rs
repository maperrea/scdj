//! Logging in through a ScDJ window that shows soundcloud.com's sign-in page (PLAN.md
//! Phase 2, account linking). Works the same for every user, whatever browser they use.
//!
//! - The window is **incognito**: SoundCloud's cookies stay in memory and are gone when it
//!   closes, so the only saved copy of the token is the one in the session store.
//! - ScDJ reads only the `oauth_token` cookie, and only from soundcloud.com.
//! - The page is remote content, so the window gets no access to ScDJ's commands: the
//!   capabilities (`capabilities/default.json`) only cover the main window.

use std::future::Future;
use std::time::Duration;

use scdj_session::{SIGNIN_URL, SessionToken};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tracing::{debug, info, warn};

const LABEL: &str = "soundcloud-login";
/// The cookie is set for `.soundcloud.com`.
const COOKIE_URL: &str = "https://soundcloud.com/";
const TOKEN_COOKIE: &str = "oauth_token";
const POLL_INTERVAL: Duration = Duration::from_secs(1);
/// Before checking a login again when SoundCloud couldn't be asked about it.
const RETRY_PAUSE: Duration = Duration::from_secs(5);
/// Failed checks in a row after which logging in is given up.
const MAX_CHECK_FAILURES: u32 = 3;

/// Opens the login window and waits until a token from it passes `check` (which returns
/// what it found out, e.g. the account; `None` if the token doesn't work, an error if it
/// couldn't be checked). `Ok(None)` if the user closed the window; an error when the
/// checks keep failing or SoundCloud limits requests.
pub async fn sign_in<T, F, Fut>(
    app: &AppHandle,
    check: F,
) -> Result<Option<(SessionToken, T)>, String>
where
    F: Fn(SessionToken) -> Fut,
    Fut: Future<Output = scdj_soundcloud::Result<Option<T>>>,
{
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.set_focus();
        return Err("The login window is already open.".into());
    }
    open(app)?;
    info!("opened the SoundCloud login window");

    // The last cookie value that didn't work, so it isn't checked again every second.
    let mut rejected: Option<String> = None;
    let mut failures = 0;
    loop {
        tokio::time::sleep(POLL_INTERVAL).await;
        let Some(window) = app.get_webview_window(LABEL) else {
            info!("login window closed without logging in");
            return Ok(None);
        };
        let Some(value) = token_cookie(window.clone()).await else {
            continue;
        };
        if rejected.as_deref() == Some(value.as_str()) {
            continue;
        }
        let Some(token) = SessionToken::new(value.clone()) else {
            continue;
        };
        match check(token.clone()).await {
            Ok(Some(found)) => {
                let _ = window.destroy();
                info!("logged in through the login window");
                return Ok(Some((token, found)));
            }
            Ok(None) => {
                debug!("the login cookie doesn't work (yet), waiting");
                failures = 0;
                rejected = Some(value);
            }
            Err(e) => {
                failures += 1;
                if e.is_rate_limited() || failures >= MAX_CHECK_FAILURES {
                    let _ = window.destroy();
                    return Err(format!("Couldn't check the login: {e}"));
                }
                warn!(error = %e, "could not check the login, trying again");
                tokio::time::sleep(RETRY_PAUSE).await;
            }
        }
    }
}

fn open(app: &AppHandle) -> Result<WebviewWindow, String> {
    let url: Url = SIGNIN_URL.parse().map_err(|e| format!("{e}"))?;
    let mut builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External(url))
        .title("Log in to SoundCloud")
        .inner_size(1000.0, 800.0)
        .center()
        .incognito(true)
        .on_navigation(allowed_navigation);
    if let Some(main) = app.get_webview_window("main") {
        builder = builder.parent(&main).map_err(|e| e.to_string())?;
    }
    builder
        .build()
        .map_err(|e| format!("Couldn't open the login window: {e}"))
}

/// Sign-in pages (SoundCloud, Google, Apple, Facebook) are all https. The filter also
/// sees frames inside the page, so the schemes pages use for those must pass: SoundCloud's
/// bot check (DataDome) uses `about:srcdoc` frames and fails ("Verification Required")
/// without them.
fn allowed_navigation(url: &Url) -> bool {
    let allowed = matches!(url.scheme(), "https" | "about" | "blob" | "data");
    if !allowed {
        debug!(scheme = url.scheme(), "login window: blocked a navigation");
    }
    allowed
}

/// The `oauth_token` cookie of the window, if SoundCloud has set it.
async fn token_cookie(window: WebviewWindow) -> Option<String> {
    let url: Url = COOKIE_URL.parse().ok()?;
    // Reading cookies waits for the main thread (WebKitGTK), so not on a runtime thread.
    let cookies = tokio::task::spawn_blocking(move || window.cookies_for_url(url))
        .await
        .ok()?
        .map_err(|e| debug!(error = %e, "could not read the login window's cookies"))
        .ok()?;
    cookies
        .into_iter()
        .find(|c| c.name() == TOKEN_COOKIE && !c.value().is_empty())
        .map(|c| c.value().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lets_sign_in_pages_and_their_frames_load() {
        for url in [
            "https://secure.soundcloud.com/web-auth",
            "https://accounts.google.com/",
            "about:blank",
            "about:srcdoc",
            "blob:https://soundcloud.com/1234",
            "data:text/html,hi",
        ] {
            assert!(allowed_navigation(&url.parse().unwrap()), "{url}");
        }
        for url in [
            "http://soundcloud.com/",
            "file:///etc/passwd",
            "tauri://localhost/",
        ] {
            assert!(!allowed_navigation(&url.parse().unwrap()), "{url}");
        }
    }
}

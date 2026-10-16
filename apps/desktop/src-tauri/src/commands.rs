//! Commands the UI calls (`invoke`), and the playback ticker that sends `playback` events.

use std::fmt::Display;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use scdj_acquire::{AudioProvider, Availability, SoundCloudDownloadProvider};
use scdj_core::feed::{FeedMode, fetch_feed};
use scdj_core::hlc::wall_clock_ms;
use scdj_core::import::{ImportProgress, ImportSummary, fetch_account, fetch_changes};
use scdj_core::settings::default_download_dir;
use scdj_core::{JobHandle, JobKind, JobSpec, setting_keys};
use scdj_player::{Container, FreshStream, PlayOptions, StreamKind, StreamRefresher, StreamSource};
use scdj_session::{LoginEvent, LoginOptions, SessionToken, find_logged_in_accounts};
use scdj_soundcloud::{
    Client, ScResolved, ScTrack, ScUser, SoundCloudSource, StreamCodec, StreamInfo, StreamProtocol,
    artwork, parse_tag_list,
};
use tauri::{AppHandle, Emitter, Manager, State};
use tracing::{debug, info, warn};

use crate::dto::{
    Account, AppSettings, DownloadResult, ImportResult, JobInfo, LibraryInfo, LibraryScope,
    LinkedAccount, LoginMethod, LoginProgress, PlayRecorded, PlaybackState, PlaybackStatus,
    PlaylistRef, PlaylistRow, Playlists, ResolvedKind, SearchResults, SessionState, TrackDetails,
    TrackPage, TrackRow, TrackSortDto, UserRow,
};
use crate::login_window;
use crate::media;
use crate::state::{
    ActivePlayback, AppState, Listening, PlayerSlot, PreloadEntry, Preloaded, lock,
};

pub(crate) type CmdResult<T> = Result<T, String>;

pub(crate) fn err(e: impl Display) -> String {
    e.to_string()
}

// ---- Session --------------------------------------------------------------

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
async fn target_user(client: &Client, profile: Option<&str>) -> CmdResult<ScUser> {
    match profile.map(str::trim).filter(|p| !p.is_empty()) {
        Some(profile) => client.resolve_user(profile).await.map_err(err),
        None if client.is_signed_in() => client.me().await.map_err(err),
        None => Err("Log in, or enter a profile to browse.".into()),
    }
}

// ---- Local library (scdj-core) -------------------------------------------------

/// Imports an account's likes and playlists into the library as a job: the logged-in
/// account, or `profile`. A running sync finishes first. The library belongs to the
/// first account imported; others are refused. `None` if the job was cancelled.
#[tauri::command]
pub async fn import_library(
    app: AppHandle,
    state: State<'_, AppState>,
    profile: Option<String>,
) -> CmdResult<Option<ImportResult>> {
    let state = &*state;
    let spec = JobSpec::new(JobKind::Import, "Import from SoundCloud");
    let result = state
        .jobs
        .run(spec, |job| async move {
            // Check the library first, so a broken one fails before the downloads.
            drop(state.library()?);
            let client = state.client();
            job.step("Looking up the account…");
            let user = target_user(&client, profile.as_deref()).await?;
            job.title(format!("Import {}", user.username));
            // Without a profile, `user` is the logged-in account.
            let signed_in_as_user = client.is_signed_in()
                && (profile.is_none() || state.session_account().is_some_and(|a| a.id == user.id));
            let progress = |p: ImportProgress| report_import(&job, p);
            let snapshot = fetch_account(client.as_ref(), user.clone(), &progress)
                .await
                .map_err(err)?;
            state.remember_client_id().await;
            progress(ImportProgress::Saving);
            let mut summary = state.library()?.import(&snapshot).map_err(err)?;
            update_feed(
                state,
                &client,
                &user,
                signed_in_as_user,
                &progress,
                &mut summary,
            )
            .await;
            info!(?summary, "imported");
            job.outcome(if summary.changed() {
                summary.changes()
            } else {
                "Up to date".into()
            });
            Ok(ImportResult::from(summary))
        })
        .await;
    if matches!(result, Ok(Some(_))) {
        prewarm_artwork(&app);
    }
    result
}

/// Fills the feed with what's new, after an import or sync of `user`, the library's
/// account (from the feed if signed in as it, else from the accounts it follows). A
/// failure is only logged: the import itself is kept.
async fn update_feed(
    state: &AppState,
    client: &Client,
    user: &ScUser,
    signed_in_as_user: bool,
    progress: &(dyn Fn(ImportProgress) + Send + Sync),
    summary: &mut ImportSummary,
) {
    let result = async {
        let known = state.library()?.feed_state().map_err(err)?;
        let mode = FeedMode::for_account(signed_in_as_user);
        let now = wall_clock_ms() as i64;
        let snapshot = fetch_feed(client, user, mode, &known, now, progress)
            .await
            .map_err(err)?;
        progress(ImportProgress::Saving);
        let mut library = state.library()?;
        let feed = library.import_feed(&snapshot).map_err(err)?;
        Ok::<_, String>((
            feed,
            library
                .track_count(None, scdj_core::TrackScope::All)
                .map_err(err)?,
        ))
    }
    .await;
    match result {
        Ok((feed, tracks)) => summary.add_feed(&feed, tracks),
        Err(e) => warn!(error = %e, "could not update the feed"),
    }
}

/// Shows an import's progress in its job.
fn report_import(job: &JobHandle, progress: ImportProgress) {
    job.step(progress.to_string());
    if let ImportProgress::PlaylistTracks { done, total, .. } = progress {
        job.progress(done as u64, Some(total as u64));
    }
}

/// Number of tracks in the local library, optionally only those matching `query`.
#[tauri::command]
pub async fn library_count(
    state: State<'_, AppState>,
    query: Option<String>,
    scope: Option<LibraryScope>,
) -> CmdResult<u64> {
    let library = state.library()?;
    library
        .track_count(query.as_deref(), scope.unwrap_or_default().into())
        .map_err(err)
}

/// A mark of the play history now, for "not heard" lists that must not shift.
#[tauri::command]
pub async fn play_history_mark(state: State<'_, AppState>) -> CmdResult<i64> {
    state.library()?.play_history_mark().map_err(err)
}

/// A mark of the time now, for "untagged" lists that must not shift while tagging.
#[tauri::command]
pub async fn tag_mark(state: State<'_, AppState>) -> CmdResult<i64> {
    Ok(state.library()?.tag_mark())
}

/// A page of the local library, newest first unless `sort` is given; the table asks
/// only for what's visible.
#[tauri::command]
pub async fn library_page(
    state: State<'_, AppState>,
    query: Option<String>,
    scope: Option<LibraryScope>,
    sort: Option<TrackSortDto>,
    offset: u64,
    limit: u64,
) -> CmdResult<Vec<TrackRow>> {
    let library = state.library()?;
    let tracks = library
        .tracks(
            query.as_deref(),
            scope.unwrap_or_default().into(),
            sort.map(Into::into),
            offset,
            limit.min(1_000),
        )
        .map_err(err)?;
    Ok(tracks.iter().map(|t| state.library_row(t)).collect())
}

/// The whole listing as a snapshot: the ids of all tracks matching `query` and `scope`
/// in the order of `sort`. A sorted list pages from it (see `library_rows`), so rows
/// don't skip or repeat when their sort values change while it is shown.
#[tauri::command]
pub async fn library_order(
    state: State<'_, AppState>,
    query: Option<String>,
    scope: Option<LibraryScope>,
    sort: Option<TrackSortDto>,
) -> CmdResult<Vec<i64>> {
    state
        .library()?
        .track_order(
            query.as_deref(),
            scope.unwrap_or_default().into(),
            sort.map(Into::into),
        )
        .map_err(err)
}

/// The rows for ids from `library_order`, in the order given.
#[tauri::command]
pub async fn library_rows(state: State<'_, AppState>, ids: Vec<i64>) -> CmdResult<Vec<TrackRow>> {
    if ids.len() > 1_000 {
        return Err("Too many rows at once".to_string());
    }
    let library = state.library()?;
    let tracks = library.tracks_by_rowids(&ids).map_err(err)?;
    Ok(tracks.iter().map(|t| state.library_row(t)).collect())
}

/// First automatic sync after start (lets the UI and the login check go first), then
/// every few minutes (PLAN.md Phase 2, incremental re-sync).
const FIRST_SYNC_DELAY: Duration = Duration::from_secs(10);
const SYNC_INTERVAL: Duration = Duration::from_secs(10 * 60);

/// Keeps the library up to date with the linked SoundCloud account: a quick sync (only
/// what changed, a few requests) shortly after start and then every few minutes. Sends
/// `library-synced` when something changed. Quiet when offline.
pub async fn library_sync_ticker(app: AppHandle) {
    tokio::time::sleep(FIRST_SYNC_DELAY).await;
    loop {
        let state = app.state::<AppState>();
        match quick_sync(&state).await {
            Ok(Some(summary)) if summary.changed() => {
                info!(?summary, "synced from SoundCloud");
                let _ = app.emit("library-synced", ImportResult::from(summary));
            }
            Ok(_) => debug!("sync: nothing new"),
            Err(e) => info!(error = %e, "sync skipped"),
        }
        // Also after a sync that found nothing: catches up on artwork missed while offline.
        prewarm_artwork(&app);
        tokio::time::sleep(SYNC_INTERVAL).await;
    }
}

/// One quick sync of the linked account, as a quiet job (listed afterwards only if it
/// changed something); `None` if there's nothing to sync (no import yet, an import or
/// sync already waiting or running, or cancelled).
async fn quick_sync(state: &AppState) -> CmdResult<Option<ImportSummary>> {
    if state.jobs.library_busy() {
        return Ok(None);
    }
    let Some(linked) = state.library()?.linked_account().map_err(err)? else {
        return Ok(None);
    };
    let spec = JobSpec::new(JobKind::Sync, format!("Sync {}", linked.username)).quiet();
    state
        .jobs
        .run(spec, |job| async move {
            let known = state.library()?.sync_state().map_err(err)?;
            let client = state.client();
            // The logged-in account if it's the linked one (private likes too), otherwise
            // the linked account's public profile.
            let signed_in_as_linked = client.is_signed_in()
                && state
                    .session_account()
                    .is_some_and(|a| a.id == linked.sc_user_id);
            let user = if signed_in_as_linked {
                client.me().await.map_err(err)?
            } else {
                let profile = linked.permalink_url.as_deref().unwrap_or(&linked.username);
                client.resolve_user(profile).await.map_err(err)?
            };
            let progress = |p: ImportProgress| report_import(&job, p);
            let snapshot = fetch_changes(client.as_ref(), user.clone(), &known, &progress)
                .await
                .map_err(err)?;
            state.remember_client_id().await;
            progress(ImportProgress::Saving);
            let mut summary = state.library()?.import(&snapshot).map_err(err)?;
            update_feed(
                state,
                &client,
                &user,
                signed_in_as_linked,
                &progress,
                &mut summary,
            )
            .await;
            if summary.changed() {
                job.outcome(summary.changes());
            }
            Ok(summary)
        })
        .await
}

// ---- Waveform -------------------------------------------------------------

/// The waveform of a track for the player bar: peak heights 0..=255. `None` when the
/// track has no waveform (or SoundCloud doesn't have it any more); an error only when
/// trying again later may work.
#[tauri::command]
pub async fn waveform(state: State<'_, AppState>, track_id: u64) -> CmdResult<Option<Vec<u8>>> {
    // The URL is already known for most tracks: the list rows in memory, or the library.
    // Only a track outside both (e.g. a search result after a restart) is fetched.
    let cached = lock(&state.tracks).get(&track_id).cloned();
    let known = match cached {
        Some(track) if !track.stub => Some(track.waveform_url),
        _ => state
            .library()?
            .waveform_url(track_id)
            .map_err(err)?
            .map(Some),
    };
    let url = match known {
        Some(url) => url,
        None => full_track(&state, track_id).await?.waveform_url,
    };
    let Some(url) = url else {
        return Ok(None);
    };
    match state.waveforms.get(&url).await {
        Ok(waveform) => Ok(Some(waveform.samples)),
        Err(e) if e.is_permanent() => {
            debug!(error = %e, "waveform unavailable");
            Ok(None)
        }
        Err(e) => Err(err(e)),
    }
}

// ---- Artwork --------------------------------------------------------------

/// Pause between artwork downloads when pre-warming: SoundCloud's image CDN, not the
/// API, but a library has thousands of covers, so stay gentle (at most 4 per second).
const PREWARM_PAUSE: Duration = Duration::from_millis(250);
/// Pre-warming stops after this many failures in a row (offline, or the CDN refuses).
const PREWARM_MAX_FAILURES: usize = 5;

/// Answers an `artwork://localhost/<encoded image URL>` request from the UI (see
/// `imageSrc` in `packages/backend/src/tauri.ts`): the image from the disk cache, or
/// downloaded and cached. 404 when it can't be had (the UI then hides the image).
pub async fn artwork_response(app: &AppHandle, path: &str) -> tauri::http::Response<Vec<u8>> {
    let response = tauri::http::Response::builder();
    let url =
        percent_encoding::percent_decode_str(path.trim_start_matches('/')).decode_utf8_lossy();
    match app.state::<AppState>().artwork.get(&url).await {
        Ok(image) => response
            .header(tauri::http::header::CONTENT_TYPE, image.content_type)
            // A URL's image never changes.
            .header(
                tauri::http::header::CACHE_CONTROL,
                "max-age=31536000, immutable",
            )
            .body(image.bytes),
        Err(e) => {
            debug!(error = %e, "artwork unavailable");
            response.status(404).body(Vec::new())
        }
    }
    .unwrap_or_default()
}

/// Downloads the list-size artwork of library tracks that isn't cached yet, as a quiet
/// background job (listed afterwards only if it saved something), so the whole library
/// shows artwork offline. If it's already running, it goes another round afterwards
/// (so tracks just imported are included).
fn prewarm_artwork(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        state.prewarm_again.store(true, Ordering::SeqCst);
        // Checking again after the flag is released catches a request that arrived
        // just as the last round ended.
        while state.prewarm_again.load(Ordering::SeqCst) {
            if state.prewarming.swap(true, Ordering::SeqCst) {
                return;
            }
            let _running = ClearOnDrop(&state.prewarming);
            while state.prewarm_again.swap(false, Ordering::SeqCst) {
                if let Err(e) = run_artwork_prewarm(&state).await {
                    info!(error = %e, "artwork pre-warming stopped");
                }
            }
        }
    });
}

/// Clears a flag when dropped, also if the task panics.
struct ClearOnDrop<'a>(&'a AtomicBool);

impl Drop for ClearOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

async fn run_artwork_prewarm(state: &AppState) -> CmdResult<()> {
    let urls = state.library()?.artwork_urls().map_err(err)?;
    let unavailable = lock(&state.artwork_unavailable).clone();
    let cache = state.artwork.clone();
    // A file check per track: off the async runtime.
    let missing: Vec<String> = tokio::task::spawn_blocking(move || {
        urls.iter()
            .map(|url| artwork::sized(url, artwork::LIST_SIZE))
            .filter(|url| !unavailable.contains(url) && !cache.is_cached(url))
            .collect()
    })
    .await
    .map_err(err)?;
    if missing.is_empty() {
        return Ok(());
    }
    let spec = JobSpec::new(JobKind::Artwork, "Cache artwork").quiet();
    state
        .jobs
        .run(spec, |job| async move {
            let total = missing.len() as u64;
            let (mut saved, mut failures) = (0u64, 0);
            for (done, url) in missing.iter().enumerate() {
                job.progress(done as u64, Some(total));
                match state.artwork.get(url).await {
                    Ok(_) => {
                        saved += 1;
                        failures = 0;
                    }
                    Err(e) if e.is_permanent() => {
                        debug!(error = %e, "artwork unavailable");
                        lock(&state.artwork_unavailable).insert(url.clone());
                    }
                    Err(e) => {
                        debug!(error = %e, "could not cache artwork");
                        failures += 1;
                        if failures >= PREWARM_MAX_FAILURES {
                            break;
                        }
                    }
                }
                tokio::time::sleep(PREWARM_PAUSE).await;
            }
            let stopped = failures >= PREWARM_MAX_FAILURES;
            if saved > 0 {
                let covers = if saved == 1 { "cover" } else { "covers" };
                job.outcome(if stopped {
                    format!("Saved {saved} {covers} for offline use, then lost the connection")
                } else {
                    format!("Saved {saved} {covers} for offline use")
                });
            } else if stopped {
                return Err(format!(
                    "stopped after {failures} failed downloads in a row"
                ));
            }
            Ok(())
        })
        .await
        .map(|_| ())
}

/// Details of a track for the detail panel: what the library has, plus what tracks
/// loaded from SoundCloud this session add (description, play counts). Never asks
/// SoundCloud, so it works offline.
#[tauri::command]
pub async fn track_details(state: State<'_, AppState>, track_id: u64) -> CmdResult<TrackDetails> {
    let live = lock(&state.tracks)
        .get(&track_id)
        .cloned()
        .filter(|t| !t.stub);
    let (stored, extras) = match state.library() {
        Ok(library) => (
            library
                .track(&scdj_core::ids::track_id_for_soundcloud(track_id))
                .map_err(err)?,
            library.track_extras(track_id).map_err(err)?,
        ),
        Err(_) => (None, None),
    };
    let extras = extras.unwrap_or_default();
    let mut details = TrackDetails {
        id: track_id,
        in_library: stored.is_some(),
        uploader: stored.as_ref().and_then(|t| t.sc_user_name.clone()),
        tags: extras
            .sc_tag_list
            .as_deref()
            .map(parse_tag_list)
            .unwrap_or_default(),
        label: extras.sc_label_name.clone(),
        released: extras.sc_release_year.map(|y| y.to_string()),
        bpm: stored.as_ref().and_then(|t| t.effective_bpm()),
        liked_at: extras.liked_at.clone(),
        playlists: extras
            .playlists
            .iter()
            .map(|(id, title)| PlaylistRef {
                id: *id,
                title: title.clone(),
            })
            .collect(),
        ..TrackDetails::default()
    };
    // SoundCloud's data as loaded this session is fresher and has more.
    if let Some(track) = live {
        if let Some(uploader) = &track.uploader {
            details.uploader = Some(uploader.username.clone());
            details.uploader_url = uploader.permalink_url.clone();
        }
        if let Some(tags) = track.tag_list.as_deref() {
            details.tags = parse_tag_list(tags);
        }
        details.label = track.label_name.clone().or(details.label);
        details.released = track.release_date.clone().or(details.released);
        details.uploaded_at = track.created_at.clone();
        details.description = track.description.clone();
        details.plays = track.playback_count;
        details.likes = track.likes_count;
    }
    Ok(details)
}

/// Tracks per search page.
const SEARCH_TRACKS: usize = 50;
/// People and playlists shown for a search.
const SEARCH_OTHERS: usize = 20;

/// Searches SoundCloud for tracks, people, and playlists. A pasted soundcloud.com link
/// is resolved instead: the result says what it pointed to.
#[tauri::command]
pub async fn search_soundcloud(
    state: State<'_, AppState>,
    query: String,
) -> CmdResult<SearchResults> {
    let query = query.trim();
    if query.is_empty() {
        return Err("Type something to search for.".into());
    }
    let client = state.client();
    let mut results = SearchResults {
        tracks: Vec::new(),
        more_tracks: false,
        users: Vec::new(),
        playlists: Vec::new(),
        resolved: None,
    };
    if let Some(url) = soundcloud_link(query) {
        match client.resolve_url(&url).await.map_err(err)? {
            ScResolved::Track(track) => {
                results.tracks = search_rows(&state, std::slice::from_ref(&track));
                results.resolved = Some(ResolvedKind::Track);
            }
            ScResolved::User(user) => {
                results.users.push(UserRow::from(&user));
                results.resolved = Some(ResolvedKind::User);
            }
            ScResolved::Playlist(playlist) => {
                results.playlists.push(PlaylistRow::new(&playlist, None));
                lock(&state.playlists).insert(playlist.id, playlist);
                results.resolved = Some(ResolvedKind::Playlist);
            }
        }
    } else {
        let tracks = client
            .search_tracks(query, 0, SEARCH_TRACKS)
            .await
            .map_err(err)?;
        results.tracks = search_rows(&state, &tracks.items);
        results.more_tracks = tracks.more;
        // People and playlists are extras: a failure there doesn't fail the search.
        match client.search_users(query, SEARCH_OTHERS).await {
            Ok(users) => results.users = users.iter().map(UserRow::from).collect(),
            Err(e) => warn!(error = %e, "searching people failed"),
        }
        match client.search_playlists(query, SEARCH_OTHERS).await {
            Ok(playlists) => {
                results.playlists = playlists
                    .iter()
                    .map(|p| PlaylistRow::new(p, None))
                    .collect();
                let mut cache = lock(&state.playlists);
                for playlist in playlists {
                    cache.insert(playlist.id, playlist);
                }
            }
            Err(e) => warn!(error = %e, "searching playlists failed"),
        }
    }
    state.remember_client_id().await;
    Ok(results)
}

/// The next page of tracks of a search (`offset`: how many are shown already).
#[tauri::command]
pub async fn search_more_tracks(
    state: State<'_, AppState>,
    query: String,
    offset: usize,
) -> CmdResult<TrackPage> {
    let page = state
        .client()
        .search_tracks(query.trim(), offset, SEARCH_TRACKS)
        .await
        .map_err(err)?;
    Ok(TrackPage {
        tracks: search_rows(&state, &page.items),
        more: page.more,
    })
}

/// Rows for tracks found on SoundCloud, remembered for playing, downloading, and the
/// detail panel, and marked when they're in the library already.
fn search_rows(state: &AppState, tracks: &[ScTrack]) -> Vec<TrackRow> {
    state.remember_tracks(tracks);
    let ids: Vec<u64> = tracks.iter().map(|t| t.id).collect();
    let (in_library, stats) = match state.library() {
        Ok(library) => (
            library.in_library(&ids).unwrap_or_default(),
            library.play_stats_for(&ids).unwrap_or_default(),
        ),
        Err(_) => Default::default(),
    };
    let mut rows: Vec<TrackRow> = tracks
        .iter()
        .map(|track| {
            let (play_count, last_played_at) = stats.get(&track.id).copied().unwrap_or_default();
            TrackRow {
                in_library: in_library.contains(&track.id),
                play_count,
                last_played_at,
                ..state.track_row(track, None)
            }
        })
        .collect();
    crate::track_meta::fill_user_fields(state, &mut rows);
    rows
}

/// A soundcloud.com link in `query`, with `https://` added if it was left out.
fn soundcloud_link(query: &str) -> Option<String> {
    let lower = query.to_ascii_lowercase();
    let bare = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .unwrap_or(&lower);
    let bare = bare
        .strip_prefix("www.")
        .or_else(|| bare.strip_prefix("m."))
        .unwrap_or(bare);
    if query.contains(char::is_whitespace) || !bare.starts_with("soundcloud.com/") {
        return None;
    }
    let path = &query[query.len() - bare.len() + "soundcloud.com".len()..];
    Some(format!("https://soundcloud.com{path}"))
}

/// The SoundCloud account the library belongs to, if anything was imported yet.
#[tauri::command]
pub async fn library_info(state: State<'_, AppState>) -> CmdResult<LibraryInfo> {
    let library = state.library()?;
    let account = library.linked_account().map_err(err)?;
    Ok(LibraryInfo {
        account: account.map(|a| LinkedAccount {
            id: a.sc_user_id,
            username: a.username,
            permalink_url: a.permalink_url,
        }),
        feed_unseen: library.feed_unseen_count().map_err(err)?,
    })
}

/// Most feed tracks listed at once.
const FEED_LIMIT: u64 = 2_000;

/// The feed, most recently posted first: what's not seen yet, or with `all`, everything
/// (no network needed).
#[tauri::command]
pub async fn library_feed(state: State<'_, AppState>, all: bool) -> CmdResult<Vec<TrackRow>> {
    let feed = state.library()?.feed(!all, FEED_LIMIT).map_err(err)?;
    Ok(feed
        .into_iter()
        .map(|(track, entry)| TrackRow {
            feed: Some(entry.into()),
            ..state.library_row(&track)
        })
        .collect())
}

/// Puts tracks (e.g. from the feed) into the library. Returns how many tracks the
/// library has now.
#[tauri::command]
pub async fn add_to_library(state: State<'_, AppState>, track_ids: Vec<u64>) -> CmdResult<u64> {
    // Tracks found this session (search, links) may not be stored yet.
    let found: Vec<ScTrack> = {
        let cache = lock(&state.tracks);
        track_ids
            .iter()
            .filter_map(|id| cache.get(id).cloned())
            .collect()
    };
    let mut library = state.library()?;
    library.add_sc_tracks_to_library(&found).map_err(err)?;
    library.add_to_library(&track_ids).map_err(err)?;
    library
        .track_count(None, scdj_core::TrackScope::All)
        .map_err(err)
}

/// Marks feed tracks seen (or new again). Returns how many are left unseen.
#[tauri::command]
pub async fn set_feed_seen(
    state: State<'_, AppState>,
    track_ids: Vec<u64>,
    seen: bool,
) -> CmdResult<u64> {
    let mut library = state.library()?;
    library.mark_feed_seen(&track_ids, seen).map_err(err)?;
    library.feed_unseen_count().map_err(err)
}

/// The imported likes, newest first (no network needed).
#[tauri::command]
pub async fn library_likes(state: State<'_, AppState>) -> CmdResult<Vec<TrackRow>> {
    let liked = state.library()?.liked_tracks().map_err(err)?;
    Ok(liked
        .iter()
        .map(|(track, liked_at)| TrackRow {
            liked_at: liked_at.clone(),
            ..state.library_row(track)
        })
        .collect())
}

/// The imported playlist mirrors: own ones, then liked ones (a liked own playlist is
/// listed once, as own).
#[tauri::command]
pub async fn library_playlists(state: State<'_, AppState>) -> CmdResult<Playlists> {
    let playlists = state.library()?.sc_playlists().map_err(err)?;
    Ok(Playlists {
        own: playlists
            .iter()
            .filter(|p| p.is_own)
            .map(PlaylistRow::from_library)
            .collect(),
        liked: playlists
            .iter()
            .filter(|p| p.is_liked && !p.is_own)
            .map(PlaylistRow::from_library)
            .collect(),
    })
}

/// The tracks of an imported playlist, in order (by SoundCloud playlist id).
#[tauri::command]
pub async fn library_playlist_tracks(
    state: State<'_, AppState>,
    playlist_id: u64,
) -> CmdResult<Vec<TrackRow>> {
    let tracks = state
        .library()?
        .sc_playlist_tracks(playlist_id)
        .map_err(err)?;
    Ok(tracks.iter().map(|t| state.library_row(t)).collect())
}

// ---- SoundCloud library ------------------------------------------------------

#[tauri::command]
pub async fn load_likes(
    state: State<'_, AppState>,
    profile: Option<String>,
) -> CmdResult<Vec<TrackRow>> {
    let client = state.client();
    let user = target_user(&client, profile.as_deref()).await?;
    let likes = client.track_likes(user.id, None).await.map_err(err)?;
    state.remember_client_id().await;
    state.remember_tracks(likes.iter().map(|l| &l.track));
    let mut rows: Vec<TrackRow> = likes
        .iter()
        .map(|like| state.track_row(&like.track, like.liked_at.clone()))
        .collect();
    crate::track_meta::fill_user_fields(&state, &mut rows);
    Ok(rows)
}

#[tauri::command]
pub async fn load_playlists(
    state: State<'_, AppState>,
    profile: Option<String>,
) -> CmdResult<Playlists> {
    let client = state.client();
    let user = target_user(&client, profile.as_deref()).await?;
    let own = client.user_playlists(user.id).await.map_err(err)?;
    let liked = client.playlist_likes(user.id).await.map_err(err)?;
    {
        let mut cache = lock(&state.playlists);
        for playlist in own.iter().chain(liked.iter().map(|l| &l.playlist)) {
            cache.insert(playlist.id, playlist.clone());
        }
    }
    Ok(Playlists {
        own: own.iter().map(|p| PlaylistRow::new(p, None)).collect(),
        liked: liked
            .iter()
            .map(|l| PlaylistRow::new(&l.playlist, l.liked_at.clone()))
            .collect(),
    })
}

#[tauri::command]
pub async fn load_playlist_tracks(
    state: State<'_, AppState>,
    playlist_id: u64,
) -> CmdResult<Vec<TrackRow>> {
    let client = state.client();
    let cached = lock(&state.playlists).get(&playlist_id).cloned();
    let mut playlist = match cached {
        Some(playlist) => playlist,
        None => client.playlist(playlist_id).await.map_err(err)?,
    };
    playlist.tracks = client.playlist_tracks(&playlist).await.map_err(err)?;
    state.remember_tracks(playlist.tracks.iter());
    let mut rows: Vec<TrackRow> = playlist
        .tracks
        .iter()
        .map(|t| state.track_row(t, None))
        .collect();
    crate::track_meta::fill_user_fields(&state, &mut rows);
    lock(&state.playlists).insert(playlist.id, playlist);
    Ok(rows)
}

/// A fully loaded track by id.
async fn full_track(state: &AppState, track_id: u64) -> CmdResult<ScTrack> {
    let cached = lock(&state.tracks).get(&track_id).cloned();
    if let Some(track) = cached
        && !track.stub
    {
        return Ok(track);
    }
    let track = state.client().track(track_id).await.map_err(err)?;
    state.remember_tracks([&track]);
    Ok(track)
}

// ---- Playback -------------------------------------------------------------

fn stream_expiry(stream: &scdj_soundcloud::StreamInfo) -> Option<std::time::SystemTime> {
    stream
        .expires_at
        .map(|secs| std::time::UNIX_EPOCH + Duration::from_secs(secs))
}

fn stream_kind(stream: &StreamInfo) -> StreamKind {
    match stream.protocol {
        StreamProtocol::Hls => StreamKind::Hls,
        StreamProtocol::Progressive => StreamKind::Progressive,
    }
}

fn stream_container(stream: &StreamInfo) -> Container {
    match stream.codec {
        StreamCodec::Aac => Container::Mp4,
        StreamCodec::Mp3 => Container::Mp3,
    }
}

/// A resolved stream, with what the player state shows about it.
struct ResolvedStream {
    source: StreamSource,
    /// e.g. "AAC 160 kbps, HLS".
    stream: String,
    duration_ms: Option<u64>,
    preview_only: bool,
}

/// Why a stream could not be resolved.
struct ResolveError {
    message: String,
    /// The track turned out to be DRM-only.
    drm_only: bool,
}

impl<E: std::fmt::Display> From<E> for ResolveError {
    fn from(e: E) -> Self {
        Self {
            message: e.to_string(),
            drm_only: false,
        }
    }
}

/// Finds the stream to play for a track: loads the track if needed, asks for its stream
/// and sets up the renewal of the signed URL.
async fn resolve_stream(app: &AppHandle, track_id: u64) -> Result<ResolvedStream, ResolveError> {
    let state = app.state::<AppState>();
    let track = full_track(&state, track_id).await?;
    let stream = match state.client().stream(&track).await {
        Ok(stream) => stream,
        Err(e) => {
            let drm_only = matches!(
                e,
                scdj_soundcloud::Error::NoPlayableStream {
                    encrypted_only: true,
                    ..
                }
            );
            return Err(ResolveError {
                message: err(e),
                drm_only,
            });
        }
    };
    let mut source = StreamSource::new(
        stream.url.parse()?,
        stream_kind(&stream),
        stream_container(&stream),
    );
    source.bitrate = stream.bitrate.map(|kbps| kbps * 1000);
    source.expires_at = stream_expiry(&stream);
    source.duration = (!stream.snipped)
        .then_some(track.duration_ms)
        .filter(|&d| d > 0)
        .map(Duration::from_millis);
    // Signed URLs expire after about two hours: resolve the stream again when that
    // happens (the client refreshes its client_id itself if that is what broke).
    source.refresh = Some({
        let app = app.clone();
        let snipped = stream.snipped;
        StreamRefresher::new(move || {
            let app = app.clone();
            async move {
                let state = app.state::<AppState>();
                // The track is loaded again: its `track_authorization` expires too.
                let track = state
                    .client()
                    .track(track_id)
                    .await
                    .map_err(|e| e.to_string())?;
                let stream = state
                    .client()
                    .stream(&track)
                    .await
                    .map_err(|e| e.to_string())?;
                state.remember_client_id().await;
                if stream.snipped && !snipped {
                    return Err("only a preview is available now".to_string());
                }
                Ok(FreshStream {
                    url: stream.url.parse().map_err(|_| "invalid stream URL")?,
                    expires_at: stream_expiry(&stream),
                    kind: stream_kind(&stream),
                    container: stream_container(&stream),
                })
            }
        })
    });
    Ok(ResolvedStream {
        source,
        stream: describe_stream(&stream),
        duration_ms: (!stream.snipped)
            .then_some(track.duration_ms)
            .filter(|&d| d > 0),
        preview_only: stream.snipped,
    })
}

/// Playing or preparing settles whether the track is DRM-only; lists show that from now on.
fn record_drm_result(state: &AppState, track_id: u64, drm_only: bool) {
    lock(&state.drm_results).insert(track_id, drm_only);
    remember_drm_result(state, track_id, drm_only);
}

/// How long before a prepared stream's URL expires it is not used any more.
const PRELOAD_EXPIRY_MARGIN: Duration = Duration::from_secs(120);

/// Gets the next track ready in the background, so playing it starts at once. Replaces
/// an earlier preload. Failures are only logged: playing the track reports them.
#[tauri::command]
pub async fn preload(app: AppHandle, state: State<'_, AppState>, track_id: u64) -> CmdResult<()> {
    // The track that plays (or is about to) needs no preparing.
    let current = match &*lock(&state.player) {
        PlayerSlot::Loading { track_id, .. } => Some(*track_id),
        PlayerSlot::Active(active) => Some(active.track_id),
        _ => None,
    };
    if current == Some(track_id) {
        return Ok(());
    }
    let generation = {
        let mut slot = lock(&state.preloaded);
        if slot
            .as_ref()
            .is_some_and(|entry| entry.track_id == track_id)
        {
            return Ok(());
        }
        let generation = state.next_play_generation();
        // Dropping the old entry cancels its downloads.
        *slot = Some(PreloadEntry {
            track_id,
            generation,
            ready: None,
        });
        generation
    };
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let resolved = resolve_stream(&app, track_id).await;
        let wanted = |state: &AppState| {
            lock(&state.preloaded)
                .as_ref()
                .is_some_and(|entry| entry.generation == generation)
        };
        let resolved = match resolved {
            Ok(resolved) => resolved,
            Err(e) => {
                debug!(track_id, error = %e.message, "could not preload");
                if e.drm_only {
                    record_drm_result(&state, track_id, true);
                }
                return;
            }
        };
        if !wanted(&state) {
            return;
        }
        record_drm_result(&state, track_id, false);
        let expires_at = resolved.source.expires_at;
        let prepared = match scdj_player::prepare(state.http.clone(), resolved.source) {
            Ok(prepared) => prepared,
            Err(e) => {
                debug!(track_id, error = %e, "could not prepare");
                return;
            }
        };
        if let Some(entry) = lock(&state.preloaded)
            .as_mut()
            .filter(|entry| entry.generation == generation)
        {
            entry.ready = Some(Preloaded {
                prepared,
                stream: resolved.stream,
                duration_ms: resolved.duration_ms,
                preview_only: resolved.preview_only,
                expires_at,
            });
        }
    });
    Ok(())
}

/// Takes the preload of `track_id` if it is ready and its stream is still good; any
/// other preload is dropped.
fn take_preloaded(state: &AppState, track_id: u64) -> Option<Preloaded> {
    let entry = lock(&state.preloaded).take()?;
    if entry.track_id != track_id {
        return None;
    }
    let ready = entry.ready?;
    let fresh = ready
        .expires_at
        .is_none_or(|t| t > std::time::SystemTime::now() + PRELOAD_EXPIRY_MARGIN);
    fresh.then_some(ready)
}

#[tauri::command]
pub async fn play(
    app: AppHandle,
    state: State<'_, AppState>,
    track_id: u64,
) -> CmdResult<PlaybackState> {
    let started_at = wall_clock_ms() as i64;
    let generation = state.next_play_generation();
    let previous = std::mem::replace(
        &mut *lock(&state.player),
        PlayerSlot::Loading {
            track_id,
            generation,
        },
    );
    end_playback(&app, previous);
    let _ = app.emit("playback", current_state(&state.player));

    let mut drm_only = false;
    let result: CmdResult<ActivePlayback> = async {
        let options = PlayOptions {
            volume: state.volume.clone(),
        };
        if let Some(preloaded) = take_preloaded(&state, track_id) {
            let playback = scdj_player::play_prepared(preloaded.prepared, options).map_err(err)?;
            return Ok(ActivePlayback {
                listening: Listening::start(started_at),
                track_id,
                playback: Arc::new(playback),
                stream: preloaded.stream,
                duration_ms: preloaded.duration_ms,
                preview_only: preloaded.preview_only,
            });
        }
        let resolved = resolve_stream(&app, track_id).await.map_err(|e| {
            drm_only = e.drm_only;
            e.message
        })?;
        let playback = Arc::new(
            scdj_player::play_opts(state.http.clone(), resolved.source, options).map_err(err)?,
        );
        Ok(ActivePlayback {
            listening: Listening::start(started_at),
            track_id,
            playback,
            stream: resolved.stream,
            duration_ms: resolved.duration_ms,
            preview_only: resolved.preview_only,
        })
    }
    .await;
    state.remember_client_id().await;
    // Playing settles whether the track is DRM-only; lists show that from now on.
    if result.is_ok() || drm_only {
        record_drm_result(&state, track_id, drm_only);
    }

    let mut slot = lock(&state.player);
    let still_wanted =
        matches!(*slot, PlayerSlot::Loading { generation: g, .. } if g == generation);
    match result {
        Ok(active) if still_wanted => *slot = PlayerSlot::Active(active),
        Ok(active) => {
            // A newer play request took over meanwhile.
            drop(slot);
            stop_in_background(PlayerSlot::Active(active));
            return Ok(current_state(&state.player));
        }
        Err(error) if still_wanted => {
            *slot = PlayerSlot::Finished(PlaybackState {
                status: PlaybackStatus::Error,
                track_id: Some(track_id),
                error: Some(error.clone()),
                drm_only,
                ..PlaybackState::idle()
            });
            drop(slot);
            let _ = app.emit("playback", current_state(&state.player));
            return Err(error);
        }
        Err(error) => return Err(error),
    }
    drop(slot);
    let snapshot = current_state(&state.player);
    let _ = app.emit("playback", snapshot.clone());
    Ok(snapshot)
}

/// Keeps what playing showed in the library, for tracks that are in it (only when it
/// changes, so plays don't fill the change log).
fn remember_drm_result(state: &AppState, sc_track_id: u64, drm_only: bool) {
    let Ok(mut library) = state.library() else {
        return;
    };
    let id = scdj_core::ids::track_id_for_soundcloud(sc_track_id);
    let known = match library.track(&id) {
        Ok(Some(track)) => track.sc_drm_only,
        _ => return,
    };
    if known != Some(drm_only)
        && let Err(e) = library.execute(scdj_core::Command::SetDrmOnly {
            sc_track_id,
            drm_only,
        })
    {
        warn!(error = %e, "could not save the DRM result");
    }
}

#[tauri::command]
pub fn pause(app: AppHandle) -> PlaybackState {
    pause_playback(&app)
}

pub fn pause_playback(app: &AppHandle) -> PlaybackState {
    let state = app.state::<AppState>();
    if let PlayerSlot::Active(active) = &*lock(&state.player) {
        active.playback.pause();
    }
    emit_now(app, &state)
}

/// Jumps to a position in the playing track (no-op when nothing plays).
#[tauri::command]
pub async fn seek(app: AppHandle, position_ms: u64) -> CmdResult<PlaybackState> {
    // The seek bar moved on its own: an earlier media-control target is stale.
    media::clear_pending_seek();
    seek_playback(app, position_ms).await
}

pub async fn seek_playback(app: AppHandle, position_ms: u64) -> CmdResult<PlaybackState> {
    let state = app.state::<AppState>();
    // Cloned out of the slot: a seek waits for the decoder thread and the audio device,
    // and must not hold up the ticker and the other commands meanwhile.
    let playback = match &*lock(&state.player) {
        PlayerSlot::Active(active) => Some(active.playback.clone()),
        _ => None,
    };
    // Seeking joins the decoder thread, so do it off the async runtime.
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        if let Some(playback) = playback {
            playback
                .seek(Duration::from_millis(position_ms))
                .map_err(err)?;
        }
        Ok(emit_now(&app, &state))
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub fn resume(app: AppHandle) -> PlaybackState {
    resume_playback(&app)
}

pub fn resume_playback(app: &AppHandle) -> PlaybackState {
    let state = app.state::<AppState>();
    if let PlayerSlot::Active(active) = &*lock(&state.player) {
        active.playback.resume();
    }
    emit_now(app, &state)
}

#[tauri::command]
pub fn stop(app: AppHandle) -> PlaybackState {
    stop_playback(&app)
}

pub fn stop_playback(app: &AppHandle) -> PlaybackState {
    let state = app.state::<AppState>();
    let previous = std::mem::replace(&mut *lock(&state.player), PlayerSlot::Idle);
    end_playback(app, previous);
    emit_now(app, &state)
}

/// Pauses a playing track and resumes a paused one (what a media key does).
pub fn toggle_playback(app: &AppHandle) -> PlaybackState {
    let state = app.state::<AppState>();
    let paused = match &*lock(&state.player) {
        PlayerSlot::Active(active) if !active.playback.is_finished() => {
            Some(active.playback.is_paused())
        }
        _ => None,
    };
    match paused {
        Some(true) => resume_playback(app),
        Some(false) => pause_playback(app),
        None => current_state(&state.player),
    }
}

/// The track and position of the active playback, if one is playing or paused.
pub fn playing_position(app: &AppHandle) -> Option<(u64, Duration)> {
    let state = app.state::<AppState>();
    match &*lock(&state.player) {
        PlayerSlot::Active(active) if !active.playback.is_finished() => {
            Some((active.track_id, active.playback.position()))
        }
        _ => None,
    }
}

#[tauri::command]
pub fn playback_state(state: State<'_, AppState>) -> PlaybackState {
    current_state(&state.player)
}

fn emit_now(app: &AppHandle, state: &AppState) -> PlaybackState {
    let snapshot = current_state(&state.player);
    let _ = app.emit("playback", snapshot.clone());
    snapshot
}

/// Stopping joins the decoder thread, so do it off the async runtime.
fn stop_in_background(slot: PlayerSlot) {
    if let PlayerSlot::Active(active) = slot {
        std::thread::spawn(move || active.playback.stop());
    }
}

/// Ends a playback: stops it and records the listen in the play history. Both happen
/// off the async runtime (stopping joins the decoder thread, recording uses the database).
fn end_playback(app: &AppHandle, slot: PlayerSlot) {
    if let PlayerSlot::Active(mut active) = slot {
        let handle_app = app.clone();
        let handle = std::thread::spawn(move || {
            // Record first: quitting waits for this thread, and stopping can take a while.
            active.tick_listening();
            record_listen(&handle_app, &active);
            active.playback.stop();
        });
        let state = app.state::<AppState>();
        let mut threads = lock(&state.record_threads);
        threads.retain(|t| !t.is_finished());
        threads.push(handle);
    }
}

/// Records how long the playback was heard (once per playback; short listens are
/// ignored by the library) and tells the UI.
fn record_listen(app: &AppHandle, active: &ActivePlayback) {
    if !active.listening.claim() {
        return;
    }
    let state = app.state::<AppState>();
    let Ok(mut library) = state.library() else {
        return;
    };
    match library.record_play(
        active.track_id,
        active.listening.started_at,
        active.listening.listened_ms(),
    ) {
        Ok(Some(stats)) => {
            drop(library);
            let _ = app.emit(
                "play-recorded",
                PlayRecorded {
                    track_id: active.track_id,
                    play_count: stats.play_count,
                    last_played_at: stats.last_played_at,
                },
            );
        }
        Ok(None) => {}
        Err(e) => warn!(error = %e, "could not record the play"),
    }
}

/// Records the playback in progress, if any (called when the app exits).
pub fn flush_play(app: &AppHandle) {
    let state = app.state::<AppState>();
    let threads = std::mem::take(&mut *lock(&state.record_threads));
    for thread in threads {
        let _ = thread.join();
    }
    let previous = std::mem::replace(&mut *lock(&state.player), PlayerSlot::Idle);
    if let PlayerSlot::Active(mut active) = previous {
        active.tick_listening();
        record_listen(app, &active);
    }
}

fn current_state(player: &Mutex<PlayerSlot>) -> PlaybackState {
    slot_state(&lock(player))
}

fn slot_state(slot: &PlayerSlot) -> PlaybackState {
    match slot {
        PlayerSlot::Idle => PlaybackState::idle(),
        PlayerSlot::Loading { track_id, .. } => PlaybackState {
            status: PlaybackStatus::Loading,
            track_id: Some(*track_id),
            ..PlaybackState::idle()
        },
        PlayerSlot::Active(active) => {
            let playback = &active.playback;
            let status = if playback.is_finished() {
                if playback.error().is_some() {
                    PlaybackStatus::Error
                } else {
                    PlaybackStatus::Ended
                }
            } else if playback.is_paused() {
                PlaybackStatus::Paused
            } else {
                PlaybackStatus::Playing
            };
            PlaybackState {
                status,
                track_id: Some(active.track_id),
                position_ms: playback.position().as_millis() as u64,
                duration_ms: playback
                    .duration()
                    .map(|d| d.as_millis() as u64)
                    .or(active.duration_ms),
                stream: Some(active.stream.clone()),
                preview_only: active.preview_only,
                error: playback.error(),
                drm_only: false,
            }
        }
        PlayerSlot::Finished(last) => last.clone(),
    }
}

/// Sends `playback` events while something plays (and whenever the state changes),
/// and cleans up finished playbacks.
pub async fn playback_ticker(app: AppHandle) {
    let mut last: Option<PlaybackState> = None;
    let mut published = None;
    let mut interval = tokio::time::interval(Duration::from_millis(200));
    loop {
        interval.tick().await;
        let state = app.state::<AppState>();
        if let PlayerSlot::Active(active) = &mut *lock(&state.player) {
            active.tick_listening();
        }
        let snapshot = current_state(&state.player);
        let observed = match &*lock(&state.player) {
            PlayerSlot::Active(active) => Some(active.playback.clone()),
            _ => None,
        };
        if matches!(
            snapshot.status,
            PlaybackStatus::Ended | PlaybackStatus::Error
        ) {
            let mut slot = lock(&state.player);
            // Still the playback that was seen finished: a seek may have restarted it,
            // or another track replaced it, since.
            if matches!(&*slot, PlayerSlot::Active(active)
                if observed.as_ref().is_some_and(|p| Arc::ptr_eq(p, &active.playback))
                    && active.playback.is_finished())
            {
                // Keep the final position and length on screen; played to the end
                // means the whole track.
                let mut last = slot_state(&slot);
                if last.status == PlaybackStatus::Ended
                    && let Some(duration) = last.duration_ms
                {
                    last.position_ms = duration;
                }
                let previous = std::mem::replace(&mut *slot, PlayerSlot::Finished(last));
                drop(slot);
                end_playback(&app, previous);
            }
        }
        // Every tick: a seek moves the position without changing the status.
        media::sync(&app, &snapshot, &mut published);
        if last.as_ref() != Some(&snapshot) {
            let _ = app.emit("playback", snapshot.clone());
            last = Some(snapshot);
        }
    }
}

fn describe_stream(stream: &StreamInfo) -> String {
    let codec = match stream.codec {
        StreamCodec::Aac => "AAC",
        StreamCodec::Mp3 => "MP3",
    };
    let bitrate = stream
        .bitrate
        .map(|b| format!(" {b} kbps"))
        .unwrap_or_default();
    let protocol = match stream.protocol {
        StreamProtocol::Hls => "HLS",
        StreamProtocol::Progressive => "progressive",
    };
    format!("{codec}{bitrate}, {protocol}")
}

// ---- Settings ---------------------------------------------------------------

#[tauri::command]
pub async fn settings(state: State<'_, AppState>) -> CmdResult<AppSettings> {
    current_settings(&state)
}

/// Sets the download folder; `None` goes back to the default.
#[tauri::command]
pub async fn set_download_dir(
    state: State<'_, AppState>,
    dir: Option<String>,
) -> CmdResult<AppSettings> {
    let dir = dir.map(PathBuf::from).filter(|d| !d.as_os_str().is_empty());
    state
        .library()?
        .set_setting(&setting_keys::DOWNLOAD_DIR, dir.as_ref())
        .map_err(err)?;
    current_settings(&state)
}

#[tauri::command]
pub async fn set_last_view(state: State<'_, AppState>, view: Option<String>) -> CmdResult<()> {
    state
        .library()?
        .set_setting(&setting_keys::LAST_VIEW, view.as_ref())
        .map_err(err)
}

#[tauri::command]
pub async fn set_sidebar_collapsed(
    state: State<'_, AppState>,
    collapsed: Vec<String>,
) -> CmdResult<()> {
    state
        .library()?
        .set_setting(&setting_keys::SIDEBAR_COLLAPSED, Some(&collapsed))
        .map_err(err)
}

fn current_settings(state: &AppState) -> CmdResult<AppSettings> {
    let library = state.library()?;
    let chosen = library.setting(&setting_keys::DOWNLOAD_DIR).map_err(err)?;
    Ok(AppSettings {
        download_dir_is_default: chosen.is_none(),
        download_dir: chosen
            .unwrap_or_else(default_download_dir)
            .display()
            .to_string(),
        last_view: library.setting(&setting_keys::LAST_VIEW).map_err(err)?,
        sidebar_collapsed: library
            .setting(&setting_keys::SIDEBAR_COLLAPSED)
            .map_err(err)?
            .unwrap_or_default(),
        library_path: state.library_path.as_ref().map(|p| p.display().to_string()),
        feed_adds_to_library: library
            .setting(&setting_keys::FEED_ADDS_TO_LIBRARY)
            .map_err(err)?
            .unwrap_or(false),
        volume: (state.volume.level() * 100.0).round() as u8,
        muted: state.volume.is_muted(),
        keybindings: library
            .setting(&setting_keys::KEYBINDINGS)
            .map_err(err)?
            .unwrap_or_default(),
        track_table: library
            .setting(&setting_keys::TRACK_TABLE)
            .ok()
            .flatten()
            .unwrap_or_default()
            .into(),
    })
}

/// Saves the keyboard shortcut overrides (action id to binding, `""` = unbound).
#[tauri::command]
pub async fn set_keybindings(
    state: State<'_, AppState>,
    bindings: std::collections::BTreeMap<String, String>,
) -> CmdResult<AppSettings> {
    if bindings.len() > 64 || bindings.iter().any(|(id, b)| id.len() > 64 || b.len() > 64) {
        return Err("Too many or too long keyboard shortcuts".to_string());
    }
    state
        .library()?
        .set_setting(&setting_keys::KEYBINDINGS, Some(&bindings))
        .map_err(err)?;
    current_settings(&state)
}

/// Whether new feed tracks go into the library automatically.
#[tauri::command]
pub async fn set_feed_adds_to_library(
    state: State<'_, AppState>,
    enabled: bool,
) -> CmdResult<AppSettings> {
    state
        .library()?
        .set_setting(&setting_keys::FEED_ADDS_TO_LIBRARY, Some(&enabled))
        .map_err(err)?;
    current_settings(&state)
}

/// The chosen download folder, or the default.
fn download_dir(state: &AppState) -> PathBuf {
    state
        .library()
        .ok()
        .and_then(|library| library.setting(&setting_keys::DOWNLOAD_DIR).ok().flatten())
        .unwrap_or_else(default_download_dir)
}

// ---- Downloads ------------------------------------------------------------

/// Saves the original file of a downloadable track, as a job. `None` if the job was
/// cancelled (nothing is left behind).
#[tauri::command]
pub async fn download(
    state: State<'_, AppState>,
    track_id: u64,
    dir: Option<String>,
) -> CmdResult<Option<DownloadResult>> {
    let track = full_track(&state, track_id).await?;
    let provider = SoundCloudDownloadProvider::new(state.client(), state.http.clone());
    if let Availability::Unavailable(reason) = provider.availability(&track) {
        return Err(format!("Can't download this track: {reason}."));
    }
    let dir = dir
        .map(PathBuf::from)
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| download_dir(&state));

    let title = if track.artist.is_empty() {
        track.title.clone()
    } else {
        format!("{} – {}", track.artist, track.title)
    };
    let spec = JobSpec::new(JobKind::Download, title).track(track_id);
    state
        .jobs
        .run(spec, |job| async move {
            let last_sent = Mutex::new(0u64);
            let progress = |done: u64, total: Option<u64>| {
                let mut last = lock(&last_sent);
                // At most every 256 kB, plus the final update.
                if done - *last >= 256 * 1024 || Some(done) == total {
                    *last = done;
                    job.progress(done, total);
                }
            };
            let fetched = provider.fetch(&track, &dir, &progress).await.map_err(err)?;
            debug!(path = %fetched.path.display(), "downloaded");
            let format = format!("{:?}", fetched.format).to_lowercase();
            let lossless = fetched.format.is_lossless();
            let quality = match lossless {
                Some(true) => ", lossless",
                Some(false) => ", lossy",
                None => "",
            };
            job.outcome(format!(
                "Saved as {}{quality}, {:.1} MB",
                format.to_uppercase(),
                fetched.size as f64 / 1_000_000.0
            ));
            Ok(DownloadResult {
                track_id,
                path: fetched.path.display().to_string(),
                format,
                lossless,
                size: fetched.size,
            })
        })
        .await
}

// ---- Jobs -----------------------------------------------------------------

/// The background jobs for the jobs drawer, oldest first (changes come as `job` events).
#[tauri::command]
pub fn jobs(state: State<'_, AppState>) -> Vec<JobInfo> {
    state.jobs.list().into_iter().map(JobInfo::from).collect()
}

/// Cancels a waiting or running job; `false` if it already ended.
#[tauri::command]
pub fn cancel_job(state: State<'_, AppState>, id: u64) -> bool {
    state.jobs.cancel(id)
}

/// Removes the finished jobs from the list.
#[tauri::command]
pub fn clear_finished_jobs(state: State<'_, AppState>) {
    state.jobs.clear_finished();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_soundcloud_links() {
        for (input, expected) in [
            (
                "https://soundcloud.com/forss/flickermood",
                "https://soundcloud.com/forss/flickermood",
            ),
            ("soundcloud.com/forss", "https://soundcloud.com/forss"),
            (
                "http://www.soundcloud.com/a/sets/b?si=1",
                "https://soundcloud.com/a/sets/b?si=1",
            ),
            (
                "https://m.soundcloud.com/Forss",
                "https://soundcloud.com/Forss",
            ),
        ] {
            assert_eq!(soundcloud_link(input).as_deref(), Some(expected), "{input}");
        }
        for input in [
            "hard techno",
            "forss",
            "soundcloud",
            "https://example.com/soundcloud.com/x",
        ] {
            assert_eq!(soundcloud_link(input), None, "{input}");
        }
    }
}

// ---- Volume and audio output --------------------------------------------------

/// How long after the last volume change the settings are saved (a slider sends many).
const VOLUME_SAVE_DELAY: Duration = Duration::from_millis(500);

/// Sets the volume (0 to 100); heard at once, also by the playing track. Saved shortly
/// after the last change.
#[tauri::command]
pub fn set_volume(app: AppHandle, volume: u8) {
    let volume = volume.min(100);
    let state = app.state::<AppState>();
    let generation = {
        // Applying and recording under one lock keeps the saved value the last applied.
        let mut pending = lock(&state.volume_save);
        state.volume.set_level(f32::from(volume) / 100.0);
        pending.volume = Some(volume);
        pending.generation += 1;
        pending.generation
    };
    save_volume_later(app.clone(), generation);
}

#[tauri::command]
pub fn set_muted(app: AppHandle, muted: bool) {
    let state = app.state::<AppState>();
    let generation = {
        let mut pending = lock(&state.volume_save);
        state.volume.set_muted(muted);
        pending.muted = Some(muted);
        pending.generation += 1;
        pending.generation
    };
    save_volume_later(app.clone(), generation);
}

fn save_volume_later(app: AppHandle, generation: u64) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(VOLUME_SAVE_DELAY).await;
        let newest = lock(&app.state::<AppState>().volume_save).generation;
        if newest == generation {
            flush_volume(&app);
        }
    });
}

/// Saves the volume changes not saved yet (also called when the app exits).
pub fn flush_volume(app: &AppHandle) {
    let state = app.state::<AppState>();
    // Library first, then the pending values: flushes serialise, so the last value is
    // always the one written last.
    let Ok(mut library) = state.library() else {
        return;
    };
    let (volume, muted) = {
        let mut pending = lock(&state.volume_save);
        (pending.volume.take(), pending.muted.take())
    };
    if let Some(volume) = volume
        && let Err(e) = library.set_setting(&setting_keys::VOLUME, Some(&volume))
    {
        warn!(error = %e, "could not save the volume");
    }
    if let Some(muted) = muted
        && let Err(e) = library.set_setting(&setting_keys::MUTED, Some(&muted))
    {
        warn!(error = %e, "could not save the mute setting");
    }
}

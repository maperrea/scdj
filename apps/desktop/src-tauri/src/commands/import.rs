//! Importing from SoundCloud into the library, and the automatic quick sync.

use std::time::Duration;

use scdj_core::feed::{FeedMode, fetch_feed};
use scdj_core::hlc::wall_clock_ms;
use scdj_core::import::{ImportProgress, ImportSummary, fetch_account, fetch_changes};
use scdj_core::{JobHandle, JobKind, JobSpec};
use scdj_soundcloud::{Client, ScUser, SoundCloudSource};
use tauri::{AppHandle, Emitter, Manager, State};
use tracing::{debug, info, warn};

use super::artwork::prewarm_artwork;
use super::session::target_user;
use super::{CmdResult, err};
use crate::dto::ImportResult;
use crate::state::AppState;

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
                .track_count(None, scdj_core::TrackScope::All, &Default::default())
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

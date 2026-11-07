//! Backups, JSON export and import, and the Log view (PLAN.md P4.8).

use std::path::{Path, PathBuf};
use std::time::Duration;

use scdj_core::backup::{self, BackupReason, KEEP_BACKUPS};
use scdj_core::hlc::wall_clock_ms;
use tauri::{AppHandle, Manager, State};
use tracing::{error, info, warn};

use super::{CmdResult, err};
use crate::dto::{BackupDto, BackupsDto, DataImportSummary, ExportCountsDto};
use crate::log_buffer::{LogBuffer, LogEntry};
use crate::state::AppState;

/// How often the ticker checks whether a daily backup is due.
const BACKUP_CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// Backs the library up once at startup, then daily while the app runs; each keeps only
/// the newest [`KEEP_BACKUPS`]. Does nothing when the library could not be opened.
/// Failures go to the log (target `scdj::backup`), never to a crash.
pub fn start_backups(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Some(path) = state.library_path.clone() else {
        return;
    };
    if state.library().is_err() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let startup = path.clone();
        run_backup(startup, BackupReason::Startup).await;
        loop {
            tokio::time::sleep(BACKUP_CHECK_INTERVAL).await;
            let check = path.clone();
            let due = tokio::task::spawn_blocking(move || {
                backup::needs_daily_backup(&check, wall_clock_ms() as i64)
            })
            .await;
            match due {
                Ok(Ok(true)) => run_backup(path.clone(), BackupReason::Daily).await,
                Ok(Ok(false)) => {}
                Ok(Err(e)) => error!(target: "scdj::backup", "could not check the backups: {e}"),
                Err(e) => error!(target: "scdj::backup", "backup check failed: {e}"),
            }
        }
    });
}

async fn run_backup(path: PathBuf, reason: BackupReason) {
    let result = tokio::task::spawn_blocking(move || {
        let made = backup::create_backup(&path, reason)?;
        let removed = backup::prune_backups(&path, KEEP_BACKUPS)?;
        Ok::<_, scdj_core::Error>((made, removed))
    })
    .await;
    match result {
        Ok(Ok((made, removed))) => info!(
            backup = %made.path.display(),
            removed,
            "backed up the library"
        ),
        Ok(Err(e)) => error!(target: "scdj::backup", "automatic backup failed: {e}"),
        Err(e) => error!(target: "scdj::backup", "automatic backup failed: {e}"),
    }
}

/// The backup folder and the backups in it.
#[tauri::command]
pub async fn backup_info(state: State<'_, AppState>) -> CmdResult<BackupsDto> {
    let path = state
        .library_path
        .clone()
        .ok_or("the library location is unknown")?;
    let folder = backup::backup_dir(&path);
    let list = tokio::task::spawn_blocking(move || backup::list_backups(&path))
        .await
        .map_err(err)?
        .map_err(err)?;
    Ok(BackupsDto {
        folder: folder.display().to_string(),
        backups: list
            .into_iter()
            .map(|b| BackupDto {
                path: b.path.display().to_string(),
                created_at: b.created_at,
                reason: match b.reason {
                    BackupReason::Startup => "startup",
                    BackupReason::Daily => "daily",
                    BackupReason::PreMigration { .. } => "pre-migration",
                }
                .into(),
                size_bytes: b.size_bytes,
            })
            .collect(),
    })
}

/// Writes everything the user made to a JSON file.
#[tauri::command]
pub async fn export_library(app: AppHandle, path: String) -> CmdResult<ExportCountsDto> {
    tokio::task::spawn_blocking(move || {
        let state = app.state::<AppState>();
        // The library is locked only to read; the file is written afterwards.
        let export = state.library()?.export_data().map_err(err)?;
        export.write_to(Path::new(&path)).map_err(err)?;
        let counts = ExportCountsDto::from(export.counts());
        info!(path, tracks = counts.tracks, "exported the library");
        Ok(counts)
    })
    .await
    .map_err(err)?
}

/// Merges a JSON export into the library (nothing is deleted).
#[tauri::command]
pub async fn import_library_file(app: AppHandle, path: String) -> CmdResult<DataImportSummary> {
    tokio::task::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let export = scdj_core::export::read_export(Path::new(&path)).map_err(err)?;
        let summary = state.library()?.import_data(export).map_err(err)?;
        if !summary.skipped.is_empty() {
            warn!(
                target: "scdj::import",
                "{} items from {path} could not be imported",
                summary.skipped.len()
            );
        }
        Ok(DataImportSummary::from(summary))
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub fn recent_log() -> Vec<LogEntry> {
    LogBuffer::global().recent()
}

#[tauri::command]
pub fn clear_log() {
    LogBuffer::global().clear();
}

/// Puts a message from the UI (an error toast, say) into the log.
#[tauri::command]
pub fn log_ui_message(level: String, message: String) {
    if level == "error" {
        error!(target: "ui", "{message}");
    } else {
        warn!(target: "ui", "{message}");
    }
}

//! ScDJ desktop app: a Tauri shell around the ScDJ crates, with a Svelte UI
//! (`apps/desktop/src`, `packages/ui`).

mod commands;
pub mod dto;
mod log_buffer;
mod login_window;
mod media;
mod state;

use tauri::{Emitter, Manager};

pub fn run() {
    disable_webkit_dmabuf_renderer();
    init_logging();
    // A release build made with plain `cargo build` has no bundled UI and would show
    // "Could not connect to localhost" (it expects the dev server). Say so instead.
    if tauri::is_dev() && !cfg!(debug_assertions) {
        eprintln!(
            "This scdj-desktop was built without its user interface (plain `cargo build`).\n\
             Build the app with `pnpm build` (or run it with `pnpm dev`)."
        );
        std::process::exit(1);
    }
    let state = match state::AppState::new() {
        Ok(state) => state,
        Err(e) => {
            eprintln!("ScDJ could not start: {e}");
            std::process::exit(1);
        }
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(state)
        .register_asynchronous_uri_scheme_protocol("artwork", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                responder
                    .respond(commands::artwork::artwork_response(&app, request.uri().path()).await);
            });
        })
        .setup(|app| {
            let handle = app.handle().clone();
            app.state::<state::AppState>()
                .jobs
                .set_listener(move |event| {
                    let _ = handle.emit("job", event);
                });
            tauri::async_runtime::spawn(commands::playback::playback_ticker(app.handle().clone()));
            tauri::async_runtime::spawn(commands::import::library_sync_ticker(
                app.handle().clone(),
            ));
            log_buffer::LogBuffer::global().set_app_handle(app.handle().clone());
            commands::data::start_backups(app.handle());
            media::start(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::session::session_state,
            commands::session::remembered_account,
            commands::session::login,
            commands::session::logout,
            commands::import::import_library,
            commands::library::track_details,
            commands::search::search_soundcloud,
            commands::search::search_more_tracks,
            commands::library::library_info,
            commands::library::library_likes,
            commands::library::library_playlists,
            commands::library::library_playlist_tracks,
            commands::library::library_feed,
            commands::library::set_feed_seen,
            commands::library::add_to_library,
            commands::settings::set_feed_adds_to_library,
            commands::settings::set_key_notation,
            commands::settings::set_keybindings,
            commands::library::library_count,
            commands::library::play_history_mark,
            commands::library::tag_mark,
            commands::library::library_page,
            commands::library::library_order,
            commands::library::library_rows,
            commands::library::load_likes,
            commands::library::load_playlists,
            commands::library::load_playlist_tracks,
            commands::playback::play,
            commands::playback::preload,
            commands::playback::pause,
            commands::playback::resume,
            commands::playback::seek,
            commands::artwork::waveform,
            commands::playback::stop,
            commands::playback::playback_state,
            commands::settings::settings,
            commands::settings::set_download_dir,
            commands::settings::set_last_view,
            commands::settings::set_sidebar_collapsed,
            commands::volume::set_volume,
            commands::volume::set_muted,
            commands::downloads::download,
            commands::downloads::download_batch,
            commands::downloads::jobs,
            commands::downloads::cancel_job,
            commands::downloads::clear_finished_jobs,
            commands::export_folder::export_tracks,
            commands::saved_exports::saved_exports,
            commands::saved_exports::connected_export_devices,
            commands::saved_exports::delete_saved_export,
            commands::saved_exports::sync_exports,
            commands::new_exports::plan_new_exports,
            commands::new_exports::create_exports,
            commands::data::backup_info,
            commands::data::export_library,
            commands::data::import_library_file,
            commands::data::recent_log,
            commands::data::clear_log,
            commands::data::log_ui_message,
            commands::tags::tags,
            commands::tags::create_tag,
            commands::tags::rename_tag,
            commands::tags::set_tag_color,
            commands::tags::set_tag_hotkey,
            commands::tags::set_tag_children_exclusive,
            commands::tags::move_tag,
            commands::tags::merge_tags,
            commands::tags::delete_tag,
            commands::tags::set_track_tag,
            commands::crates::crates,
            commands::crates::create_crate,
            commands::crates::rename_crate,
            commands::crates::move_crate,
            commands::crates::delete_crate,
            commands::crates::library_crate_tracks,
            commands::crates::add_to_crate,
            commands::crates::remove_from_crate,
            commands::crates::move_in_crate,
            commands::track_meta::set_track_field,
            commands::track_meta::set_track_table,
        ])
        .build(tauri::generate_context!())
        .expect("error while building ScDJ")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                commands::playback::flush_play(app);
                commands::volume::flush_volume(app);
            }
        });
}

/// WebKitGTK's DMABUF renderer flickers black on some setups (seen with NVIDIA +
/// Wayland while a track plays, PLAN.md §11 K4). Turn it off unless the user set the
/// variable themselves (`WEBKIT_DISABLE_DMABUF_RENDERER=0` keeps it on).
fn disable_webkit_dmabuf_renderer() {
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        // SAFETY: called first thing in `run`, before any other thread exists.
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
}

fn init_logging() {
    use tracing_subscriber::Layer;
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;

    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        tracing_subscriber::EnvFilter::new(
            "warn,symphonia_core=error,symphonia_format_isomp4=error,symphonia_bundle_mp3=error,symphonia_codec_aac=error",
        )
    });
    // Stderr follows the filter; the Log view's buffer keeps warnings and errors regardless.
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(std::io::stderr)
                .with_filter(filter),
        )
        .with(log_buffer::LogBuffer::layer())
        .init();
}

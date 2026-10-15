//! Application state shared by all commands.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use scdj_platform::MediaControls;
use scdj_platform::Paths;
use scdj_player::{Playback, Prepared, Volume};
use scdj_session::{Location, SessionStore, SessionToken};
use scdj_soundcloud::{ArtworkCache, Client, Config, ScPlaylist, ScTrack, WaveformCache};

use crate::dto::{Account, PlaybackState, TrackRow};
use scdj_core::{Jobs, Library, setting_keys};
use tracing::{info, warn};

/// Same variable as the CLI: a session token that overrides the saved login.
pub const TOKEN_ENV: &str = "SCDJ_SC_OAUTH_TOKEN";

pub struct AppState {
    /// Configuration for new clients (everything but the session token).
    pub base: Config,
    client: RwLock<Arc<Client>>,
    pub from_env: bool,
    pub store: SessionStore,
    /// Where the saved session is (`None` without one, or with the environment variable).
    pub token_location: Mutex<Option<Location>>,
    /// For stream and file downloads.
    pub http: reqwest::Client,
    /// Artwork and avatars on disk, served to the UI as `artwork://` URLs.
    pub artwork: ArtworkCache,
    /// Waveform data on disk, for the player bar.
    pub waveforms: WaveformCache,
    /// The artwork pre-warming job is running (only one at a time).
    pub prewarming: AtomicBool,
    /// Pre-warming was asked for (again): the running one goes another round.
    pub prewarm_again: AtomicBool,
    /// Artwork that can't be had (removed, refused), not tried again this session.
    pub artwork_unavailable: Mutex<HashSet<String>>,
    /// Full track objects of everything listed, for playing and downloading by id.
    pub tracks: Mutex<HashMap<u64, ScTrack>>,
    /// Playlists listed, so their tracks can be loaded by id (with secret tokens).
    pub playlists: Mutex<HashMap<u64, ScPlaylist>>,
    pub player: Mutex<PlayerSlot>,
    /// The next track, being or already prepared for an instant start.
    pub preloaded: Mutex<Option<PreloadEntry>>,
    /// Volume and mute, shared with every playback so changes are heard at once.
    pub volume: Volume,
    /// Volume changes not yet saved (saved a moment after the last one).
    pub volume_save: Mutex<PendingVolume>,
    /// The OS media controls (media keys, now playing); `None` where they're not
    /// available (no session bus, unsupported platform).
    pub media: Mutex<Option<Box<dyn MediaControls>>>,
    /// What playing showed: track id → DRM-only or not (for this session).
    pub drm_results: Mutex<HashMap<u64, bool>>,
    /// Background jobs (imports, syncs, downloads) for the jobs drawer.
    pub jobs: Jobs,
    /// Incremented by every play request, so a slow older request can't replace a newer one.
    pub play_generation: AtomicU64,
    /// The local library (`scdj-core`, which also holds the settings), or why it
    /// couldn't be opened.
    library: Result<Mutex<Library>, String>,
    /// Where the library file is (for display).
    pub library_path: Option<PathBuf>,
}

/// Volume settings applied but not yet saved. `generation` counts the changes, so the
/// delayed saver knows whether a newer change is on its way.
#[derive(Default)]
pub struct PendingVolume {
    pub volume: Option<u8>,
    pub muted: Option<bool>,
    pub generation: u64,
}

pub enum PlayerSlot {
    Idle,
    /// Resolving the stream.
    Loading {
        track_id: u64,
        generation: u64,
    },
    Active(ActivePlayback),
    /// Played to the end, or failed: the last state, kept for display.
    Finished(PlaybackState),
}

/// A preload request; `ready` is set once the stream is resolved and prepared.
/// `generation` (from the play counter) tells a slow older request it was replaced.
pub struct PreloadEntry {
    pub track_id: u64,
    pub generation: u64,
    pub ready: Option<Preloaded>,
}

pub struct Preloaded {
    /// Dropping it cancels the downloads.
    pub prepared: Prepared,
    /// What [`ActivePlayback`] needs, from resolving the stream.
    pub stream: String,
    pub duration_ms: Option<u64>,
    pub preview_only: bool,
    pub expires_at: Option<std::time::SystemTime>,
}

pub struct ActivePlayback {
    pub track_id: u64,
    /// Shared so a seek can run without holding the player slot.
    pub playback: Arc<Playback>,
    /// e.g. "AAC 160 kbps, HLS".
    pub stream: String,
    pub duration_ms: Option<u64>,
    pub preview_only: bool,
}

impl AppState {
    pub fn new() -> Result<Self, String> {
        let paths = Paths::detect().ok_or("could not find your home directory")?;
        // The library (with the settings, e.g. the cached client_id) and the saved
        // session are shared with the `scdj` CLI.
        let library_path = Library::configured_path();
        let library = open_library(library_path.as_deref());
        let client_id = match &library {
            Ok(library) => lock(library)
                .setting(&setting_keys::SOUNDCLOUD_CLIENT_ID)
                .ok()
                .flatten(),
            Err(_) => None,
        };
        let volume = Volume::default();
        if let Ok(library) = &library {
            let library = lock(library);
            if let Ok(Some(percent)) = library.setting(&setting_keys::VOLUME) {
                volume.set_level(f32::from(percent.min(100)) / 100.0);
            }
            if let Ok(Some(muted)) = library.setting(&setting_keys::MUTED) {
                volume.set_muted(muted);
            }
        }
        let store = SessionStore::new(&paths.config_dir);

        let env_token = std::env::var(TOKEN_ENV).ok().and_then(SessionToken::new);
        let from_env = env_token.is_some();
        let (token, token_location) = match env_token {
            Some(token) => (Some(token), None),
            None => match store.load() {
                Ok(Some((token, location))) => (Some(token), Some(location)),
                Ok(None) => (None, None),
                Err(e) => {
                    warn!(error = %e, "could not read the saved session");
                    (None, None)
                }
            },
        };

        let base = Config {
            client_id,
            ..Config::default()
        };
        let client = new_client(&base, token.as_ref())?;
        let http = reqwest::Client::builder()
            .user_agent(scdj_soundcloud::client::DEFAULT_USER_AGENT)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            artwork: ArtworkCache::new(paths.artwork_cache_dir(), http.clone()),
            waveforms: WaveformCache::new(paths.waveform_cache_dir(), http.clone()),
            prewarming: AtomicBool::new(false),
            prewarm_again: AtomicBool::new(false),
            artwork_unavailable: Mutex::new(HashSet::new()),
            base,
            client: RwLock::new(Arc::new(client)),
            from_env,
            store,
            token_location: Mutex::new(token_location),
            http,
            tracks: Mutex::new(HashMap::new()),
            playlists: Mutex::new(HashMap::new()),
            player: Mutex::new(PlayerSlot::Idle),
            preloaded: Mutex::new(None),
            volume,
            volume_save: Mutex::new(PendingVolume::default()),
            media: Mutex::new(None),
            drm_results: Mutex::new(HashMap::new()),
            jobs: Jobs::new(),
            play_generation: AtomicU64::new(0),
            library,
            library_path,
        })
    }

    /// The local library, locked for one operation.
    pub fn library(&self) -> Result<MutexGuard<'_, Library>, String> {
        match &self.library {
            Ok(library) => Ok(lock(library)),
            Err(e) => Err(e.clone()),
        }
    }

    pub fn client(&self) -> Arc<Client> {
        self.client
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// A config like the current client's, for a different session (or none).
    pub async fn config_with(&self, token: Option<&SessionToken>) -> Config {
        Config {
            client_id: self.client().current_client_id().await,
            oauth_token: token.map(|t| t.expose().to_string()),
            ..self.base.clone()
        }
    }

    /// Switches to a different session (or none), keeping the known client_id.
    pub async fn set_session(&self, token: Option<&SessionToken>) -> Result<(), String> {
        let config = self.config_with(token).await;
        let client = Client::new(config).map_err(|e| e.to_string())?;
        *self.client.write().unwrap_or_else(|p| p.into_inner()) = Arc::new(client);
        Ok(())
    }

    /// Saves a newly discovered client_id for the next start (and the CLI).
    pub async fn remember_client_id(&self) {
        let Some(id) = self.client().current_client_id().await else {
            return;
        };
        let Ok(mut library) = self.library() else {
            return;
        };
        let saved = library
            .setting(&setting_keys::SOUNDCLOUD_CLIENT_ID)
            .ok()
            .flatten();
        if saved.as_deref() != Some(id.as_str())
            && let Err(e) = library.set_setting(&setting_keys::SOUNDCLOUD_CLIENT_ID, Some(&id))
        {
            warn!(error = %e, "could not save the client_id");
        }
    }

    pub fn remember_tracks<'a>(&self, tracks: impl IntoIterator<Item = &'a ScTrack>) {
        let mut cache = lock(&self.tracks);
        for track in tracks {
            if !track.stub || !cache.contains_key(&track.id) {
                cache.insert(track.id, track.clone());
            }
        }
    }

    /// A list row for a track, with what playing it showed applied.
    pub fn track_row(&self, track: &ScTrack, liked_at: Option<String>) -> TrackRow {
        let known = lock(&self.drm_results).get(&track.id).copied();
        TrackRow::new(track, liked_at).with_drm_result(known)
    }

    pub fn library_row(&self, track: &scdj_core::Track) -> TrackRow {
        let known = track
            .sc_track_id
            .and_then(|id| lock(&self.drm_results).get(&id).copied());
        TrackRow::from_library(track).with_drm_result(known)
    }

    /// The account of the saved login, as remembered on this device (for offline use).
    pub fn session_account(&self) -> Option<Account> {
        let library = self.library().ok()?;
        library
            .setting(&setting_keys::SOUNDCLOUD_SESSION_ACCOUNT)
            .ok()
            .flatten()
            .map(Account::from)
    }

    /// Remembers (or with `None` forgets) whose login is saved.
    pub fn remember_session_account(&self, account: Option<&Account>) {
        let Ok(mut library) = self.library() else {
            return;
        };
        let value = account.map(scdj_core::SessionAccount::from);
        if let Err(e) =
            library.set_setting(&setting_keys::SOUNDCLOUD_SESSION_ACCOUNT, value.as_ref())
        {
            warn!(error = %e, "could not remember the logged-in account");
        }
    }

    /// Why the saved session isn't in a keychain, if it isn't.
    pub fn token_warning(&self) -> Option<String> {
        lock(&self.token_location)
            .as_ref()
            .and_then(Location::warning)
    }

    pub fn next_play_generation(&self) -> u64 {
        self.play_generation.fetch_add(1, Ordering::Relaxed) + 1
    }
}

fn open_library(path: Option<&std::path::Path>) -> Result<Mutex<Library>, String> {
    let path = path.ok_or("could not find a data directory for the library")?;
    info!(path = %path.display(), "opening library");
    let mut library = Library::open(path)
        .map_err(|e| format!("Could not open the library at {}: {e}", path.display()))?;
    if let Err(e) = scdj_core::settings::migrate_legacy_client_id(&mut library) {
        warn!(error = %e, "could not move the old client_id cache");
    }
    Ok(Mutex::new(library))
}

fn new_client(base: &Config, token: Option<&SessionToken>) -> Result<Client, String> {
    Client::new(Config {
        oauth_token: token.map(|t| t.expose().to_string()),
        ..base.clone()
    })
    .map_err(|e| e.to_string())
}

/// Locks a mutex, ignoring poisoning (a panicked command must not break the app).
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

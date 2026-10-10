//! Application state shared by all commands.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use directories::ProjectDirs;
use scdj_player::Playback;
use scdj_session::{SessionStore, SessionToken};
use scdj_soundcloud::{Client, Config, Playlist, Track};

use crate::dto::PlaybackState;
use scdj_core::Library;
use tracing::{info, warn};

/// Same variable as the CLI: a session token that overrides the saved login.
pub const TOKEN_ENV: &str = "SCDJ_SC_OAUTH_TOKEN";

pub struct AppState {
    /// Configuration for new clients (everything but the session token).
    pub base: Config,
    client: RwLock<Arc<Client>>,
    pub from_env: bool,
    pub store: SessionStore,
    /// For stream and file downloads.
    pub http: reqwest::Client,
    /// Full track objects of everything listed, for playing and downloading by id.
    pub tracks: Mutex<HashMap<u64, Track>>,
    /// Playlists listed, so their tracks can be loaded by id (with secret tokens).
    pub playlists: Mutex<HashMap<u64, Playlist>>,
    pub player: Mutex<PlayerSlot>,
    /// Incremented by every play request, so a slow older request can't replace a newer one.
    pub play_generation: AtomicU64,
    client_id_cache: Option<PathBuf>,
    /// The local library (`scdj-core`), or why it couldn't be opened.
    library: Result<Mutex<Library>, String>,
}

/// Overrides where the library is stored (e.g. a separate file with fake data:
/// `scdj dev fake-library /tmp/fake.db`, then `SCDJ_LIBRARY=/tmp/fake.db scdj-desktop`).
pub const LIBRARY_ENV: &str = "SCDJ_LIBRARY";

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

pub struct ActivePlayback {
    pub track_id: u64,
    pub playback: Playback,
    /// e.g. "AAC 160 kbps, HLS".
    pub stream: String,
    pub duration_ms: Option<u64>,
    pub preview_only: bool,
}

impl AppState {
    pub fn new() -> Result<Self, String> {
        let dirs = ProjectDirs::from("", "", "scdj");
        // The client_id cache and the saved session are shared with the `scdj` CLI.
        let client_id_cache = dirs.as_ref().map(|d| d.cache_dir().join("client_id"));
        let client_id = client_id_cache
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|id| id.trim().to_string())
            .filter(|id| !id.is_empty());
        let store = SessionStore::new(
            dirs.as_ref()
                .map(|d| d.config_dir().to_path_buf())
                .ok_or("could not find a config directory")?
                .as_path(),
        );

        let env_token = std::env::var(TOKEN_ENV).ok().and_then(SessionToken::new);
        let from_env = env_token.is_some();
        let token = match env_token {
            Some(token) => Some(token),
            None => match store.load() {
                Ok(saved) => saved.map(|(token, _)| token),
                Err(e) => {
                    warn!(error = %e, "could not read the saved session");
                    None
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
            base,
            client: RwLock::new(Arc::new(client)),
            from_env,
            store,
            http,
            tracks: Mutex::new(HashMap::new()),
            playlists: Mutex::new(HashMap::new()),
            player: Mutex::new(PlayerSlot::Idle),
            play_generation: AtomicU64::new(0),
            client_id_cache,
            library: open_library(),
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
        let (Some(path), Some(id)) = (
            &self.client_id_cache,
            self.client().current_client_id().await,
        ) else {
            return;
        };
        if std::fs::read_to_string(path).ok().as_deref().map(str::trim) != Some(id.as_str()) {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, id);
        }
    }

    pub fn remember_tracks<'a>(&self, tracks: impl IntoIterator<Item = &'a Track>) {
        let mut cache = lock(&self.tracks);
        for track in tracks {
            if !track.is_stub() || !cache.contains_key(&track.id) {
                cache.insert(track.id, track.clone());
            }
        }
    }

    pub fn next_play_generation(&self) -> u64 {
        self.play_generation.fetch_add(1, Ordering::Relaxed) + 1
    }
}

fn open_library() -> Result<Mutex<Library>, String> {
    let path = std::env::var_os(LIBRARY_ENV)
        .map(PathBuf::from)
        .or_else(Library::default_path)
        .ok_or("could not find a data directory for the library")?;
    info!(path = %path.display(), "opening library");
    Library::open(&path)
        .map(Mutex::new)
        .map_err(|e| format!("Could not open the library at {}: {e}", path.display()))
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

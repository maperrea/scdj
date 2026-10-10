//! `scdj`: command-line access to SoundCloud likes and playlists (Phase 0 spike).

mod dev;
mod download;
mod login;
mod play;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::{ArgAction, Parser, Subcommand};
use directories::{BaseDirs, ProjectDirs};
use scdj_core::settings::default_download_dir;
use scdj_core::{Library, setting_keys};
use scdj_session::{Location, SessionStore, SessionToken};
use scdj_soundcloud::{
    Availability, Client, Config, Playlist, PlaylistLike, Track, TrackLike, User,
};
use serde::Serialize;

/// Environment variable holding a session token; overrides the one saved by `scdj login`.
/// (Not a command-line flag, so the token never ends up in shell history.)
const TOKEN_ENV: &str = "SCDJ_SC_OAUTH_TOKEN";

/// Where the session token in use comes from.
enum TokenSource {
    None,
    Env,
    Saved(Location),
}

#[derive(Parser)]
#[command(
    name = "scdj",
    version,
    about = "ScDJ command-line tools: SoundCloud likes and playlists"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,

    /// Use this client_id instead of the cached/discovered one.
    #[arg(long, env = "SCDJ_SC_CLIENT_ID", global = true)]
    client_id: Option<String>,

    /// Save every raw API response into this directory (e.g. for test fixtures).
    #[arg(long, value_name = "DIR", global = true)]
    save_raw: Option<PathBuf>,

    /// Print JSON instead of a readable list.
    #[arg(long, global = true)]
    json: bool,

    /// More log output (-v, -vv).
    #[arg(short, long, action = ArgAction::Count, global = true)]
    verbose: u8,
}

#[derive(Subcommand)]
enum Command {
    /// Use your own SoundCloud account: finds the account you're logged in with in your
    /// browser (Firefox and Firefox-based browsers), or opens the browser so you can log in.
    Login {
        /// Don't open a browser if no login is found.
        #[arg(long)]
        no_browser: bool,
        /// Seconds to wait for you to log in in the browser.
        #[arg(long, default_value_t = 300)]
        timeout: u64,
    },
    /// Forget the saved session (you stay logged in in your browser).
    Logout,
    /// Save the original file of a track whose uploader enabled downloads (needs `scdj login`).
    Download {
        /// Track URL (https://soundcloud.com/artist/track) or track id.
        track: String,
        /// Folder to save into (default: the download folder set in the app, or ~/Music/ScDJ).
        #[arg(long, short)]
        out: Option<PathBuf>,
    },
    /// Stream a track to your speakers (nothing is saved).
    Play {
        /// Track URL (https://soundcloud.com/artist/track) or track id.
        track: String,
    },
    /// Developer tools.
    #[command(subcommand)]
    Dev(DevCommand),
    /// Show the client_id in use (discovering one if needed).
    ClientId {
        /// Ignore the cache and discover a fresh one.
        #[arg(long)]
        refresh: bool,
    },
    /// Show a profile.
    User {
        /// Profile URL or permalink (e.g. `https://soundcloud.com/name` or `name`).
        /// Defaults to your own account after `scdj login`.
        profile: Option<String>,
    },
    /// List liked tracks, newest first.
    Likes {
        /// Profile URL or permalink; defaults to the signed-in user.
        profile: Option<String>,
        /// Stop after this many likes.
        #[arg(long)]
        limit: Option<usize>,
    },
    /// List playlists: your own and the ones you liked.
    Playlists {
        /// Profile URL or permalink; defaults to the signed-in user.
        profile: Option<String>,
        /// Only your own playlists and albums.
        #[arg(long, conflicts_with = "liked")]
        own: bool,
        /// Only liked playlists and albums.
        #[arg(long)]
        liked: bool,
        /// Also list every track of every playlist (more requests).
        #[arg(long)]
        tracks: bool,
    },
}

#[derive(Subcommand)]
enum DevCommand {
    /// Fill a separate library file with made-up tracks, e.g. to try the app with a big
    /// library: `scdj dev fake-library /tmp/fake.db`, then run the app with
    /// `SCDJ_LIBRARY=/tmp/fake.db`. Refuses to touch your real library.
    FakeLibrary {
        /// Library file to create or add to.
        path: PathBuf,
        /// How many tracks to add.
        #[arg(long, default_value_t = 50_000)]
        count: usize,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    init_logging(cli.verbose);

    // The library database holds the settings shared with the app (the cached
    // client_id, the download folder). The CLI still works without it.
    let mut library = match open_library() {
        Ok(library) => Some(library),
        Err(e) => {
            eprintln!("warning: {e:#}");
            None
        }
    };
    let cached_id = library.as_ref().and_then(|l| {
        l.setting(&setting_keys::SOUNDCLOUD_CLIENT_ID)
            .ok()
            .flatten()
    });
    let download_dir = library
        .as_ref()
        .and_then(|l| l.setting(&setting_keys::DOWNLOAD_DIR).ok().flatten())
        .unwrap_or_else(default_download_dir);
    let client_id = cli
        .client_id
        .clone()
        .or(cached_id.clone())
        .filter(|id| !id.is_empty());
    let store = session_store()?;
    let (token, token_source) = match std::env::var(TOKEN_ENV).ok().and_then(SessionToken::new) {
        Some(token) => (Some(token), TokenSource::Env),
        None => match store.load() {
            Ok(Some((token, location))) => (Some(token), TokenSource::Saved(location)),
            Ok(None) => (None, TokenSource::None),
            Err(e) => {
                eprintln!("warning: could not read the saved session: {e}");
                (None, TokenSource::None)
            }
        },
    };

    let base = Config {
        client_id,
        raw_dump_dir: cli.save_raw.clone(),
        ..Config::default()
    };
    let client = Arc::new(Client::new(Config {
        oauth_token: token.map(|t| t.expose().to_string()),
        ..base.clone()
    })?);

    let result = run(&cli, &client, &base, &store, &token_source, &download_dir).await;

    // Remember a newly discovered client_id, even if the command itself failed.
    if let (Some(library), Some(id)) = (&mut library, client.current_client_id().await)
        && cached_id.as_deref() != Some(id.as_str())
    {
        let _ = library.set_setting(&setting_keys::SOUNDCLOUD_CLIENT_ID, Some(&id));
    }
    result
}

async fn run(
    cli: &Cli,
    client: &Arc<Client>,
    base: &Config,
    store: &SessionStore,
    token_source: &TokenSource,
    download_dir: &Path,
) -> Result<()> {
    match &cli.command {
        Command::Login {
            no_browser,
            timeout,
        } => {
            if matches!(token_source, TokenSource::Env) {
                eprintln!(
                    "note: {TOKEN_ENV} is set and takes precedence over the saved session; unset it to use the login."
                );
            }
            let home = BaseDirs::new().context("could not find your home directory")?;
            let options = login::CliLoginOptions {
                no_browser: *no_browser,
                timeout: Duration::from_secs(*timeout),
            };
            let user = login::login(client, base, store, home.home_dir(), options).await?;
            if cli.json {
                print_json(&user)?;
            }
        }

        Command::Logout => {
            store
                .clear()
                .context("could not remove the saved session")?;
            eprintln!("Removed the saved SoundCloud session (you stay logged in in your browser).");
            if matches!(token_source, TokenSource::Env) {
                eprintln!("note: {TOKEN_ENV} is still set in your environment.");
            }
        }

        Command::Play { track } => play::play(client, track).await?,

        Command::Download { track, out } => {
            download::download(client, track, out.as_deref().unwrap_or(download_dir)).await?
        }

        Command::Dev(DevCommand::FakeLibrary { path, count }) => dev::fake_library(path, *count)?,

        Command::ClientId { refresh } => {
            let id = if *refresh {
                client.refresh_client_id().await?
            } else {
                client.client_id().await?
            };
            println!("{id}");
        }

        Command::User { profile } => {
            let user = target_user(client, profile.as_deref(), token_source).await?;
            if cli.json {
                print_json(&user)?;
            } else {
                print_user(&user);
            }
        }

        Command::Likes { profile, limit } => {
            let user = target_user(client, profile.as_deref(), token_source).await?;
            eprintln!("Fetching likes of {}…", describe(&user));
            let likes = client
                .track_likes(user.id, *limit)
                .await
                .context("could not fetch likes (are this profile's likes public?)")?;
            if cli.json {
                print_json(&likes)?;
            } else {
                print_likes(&likes);
            }
            if likes.is_empty() {
                hint_nothing_public(client, &user, "liked tracks");
            }
        }

        Command::Playlists {
            profile,
            own,
            liked,
            tracks,
        } => {
            let user = target_user(client, profile.as_deref(), token_source).await?;
            let (want_own, want_liked) = match (own, liked) {
                (false, false) => (true, true),
                (own, liked) => (*own, *liked),
            };
            eprintln!("Fetching playlists of {}…", describe(&user));

            let mut own_playlists = if want_own {
                client.user_playlists(user.id).await?
            } else {
                Vec::new()
            };
            let mut liked_playlists = if want_liked {
                client.playlist_likes(user.id).await?
            } else {
                Vec::new()
            };
            if *tracks {
                let total = own_playlists.len() + liked_playlists.len();
                for (i, playlist) in own_playlists
                    .iter_mut()
                    .chain(liked_playlists.iter_mut().map(|l| &mut l.playlist))
                    .enumerate()
                {
                    eprintln!("Loading tracks {}/{total}: {}", i + 1, playlist.title());
                    client.load_playlist_tracks(playlist).await?;
                }
            }

            if cli.json {
                #[derive(Serialize)]
                struct Output<'a> {
                    own: &'a [Playlist],
                    liked: &'a [PlaylistLike],
                }
                print_json(&Output {
                    own: &own_playlists,
                    liked: &liked_playlists,
                })?;
            } else {
                if want_own {
                    println!("Own playlists and albums ({})", own_playlists.len());
                    for playlist in &own_playlists {
                        print_playlist(playlist, None, *tracks);
                    }
                }
                if want_own && want_liked {
                    println!();
                }
                if want_liked {
                    println!("Liked playlists and albums ({})", liked_playlists.len());
                    for like in &liked_playlists {
                        print_playlist(&like.playlist, like.created_at.as_deref(), *tracks);
                    }
                }
            }
            if own_playlists.is_empty() && liked_playlists.is_empty() {
                hint_nothing_public(client, &user, "playlists");
            }
        }
    }
    Ok(())
}

/// Explains an empty result: SoundCloud only shows public data without a session token.
fn hint_nothing_public(client: &Client, user: &User, what: &str) {
    if client.is_signed_in() {
        return;
    }
    eprintln!(
        "\nSoundCloud shows no public {what} for {}.\n\
         - Is this your account? Run `scdj login` to use the account you're logged in with in\n  \
           your browser, then run this command without a profile.\n\
         - If it is yours, your {what} may be private; `scdj login` makes them readable too.",
        describe(user)
    );
}

/// The profile given on the command line, or the logged-in user.
async fn target_user(
    client: &Client,
    profile: Option<&str>,
    token_source: &TokenSource,
) -> Result<User> {
    match (profile, token_source) {
        (Some(profile), _) => Ok(client.resolve_user(profile).await?),
        (None, TokenSource::Saved(location)) => {
            tracing::info!("using the saved session from {location}");
            Ok(client.me().await.context(
                "your saved SoundCloud session no longer works (expired or logged out?); run `scdj login` again",
            )?)
        }
        (None, TokenSource::Env) => Ok(client.me().await.context(format!(
            "SoundCloud did not accept the token in {TOKEN_ENV}"
        ))?),
        (None, TokenSource::None) => {
            bail!("give a profile URL or permalink, or run `scdj login` to use your own account")
        }
    }
}

/// Session storage: the system keychain, with `~/.config/scdj/session` as fallback.
fn session_store() -> Result<SessionStore> {
    let dirs = ProjectDirs::from("", "", "scdj").context("could not find a config directory")?;
    Ok(SessionStore::new(dirs.config_dir()))
}

fn print_user(user: &User) {
    println!("{}", describe(user));
    if let Some(name) = user.full_name.as_deref().filter(|n| !n.is_empty()) {
        println!("  name:            {name}");
    }
    println!("  id:              {}", user.id);
    let counts = [
        ("liked tracks", user.likes_count),
        ("liked playlists", user.playlist_likes_count),
        ("playlists", user.playlist_count),
        ("tracks", user.track_count),
        ("followers", user.followers_count),
        ("following", user.followings_count),
    ];
    for (label, count) in counts {
        if let Some(count) = count {
            println!("  {:<16} {count}", format!("{label}:"));
        }
    }
}

fn print_likes(likes: &[TrackLike]) {
    for like in likes {
        println!(
            "{}  {:>8}  {}{}",
            date(like.created_at.as_deref()),
            duration(like.track.duration_ms()),
            track_name(&like.track),
            availability_note(&like.track),
        );
    }
    eprintln!("{} liked tracks", likes.len());
}

fn print_playlist(playlist: &Playlist, liked_at: Option<&str>, with_tracks: bool) {
    let kind = match playlist.set_type.as_deref() {
        Some(set_type) if !set_type.is_empty() => format!(" [{set_type}]"),
        _ if playlist.is_album == Some(true) => " [album]".to_string(),
        _ => String::new(),
    };
    let owner = playlist
        .user
        .as_ref()
        .map(|u| format!(" by {}", u.username()))
        .unwrap_or_default();
    let date = liked_at
        .map(|d| format!("{}  ", date(Some(d))))
        .unwrap_or_default();
    let private = if playlist.sharing.as_deref() == Some("private") {
        " (private)"
    } else {
        ""
    };
    println!(
        "  {date}{}{kind}{owner}{private} · {} tracks · {}",
        playlist.title(),
        playlist.track_count(),
        playlist.permalink_url.as_deref().unwrap_or_default()
    );
    if with_tracks {
        for (i, track) in playlist.tracks.iter().enumerate() {
            if track.is_stub() {
                println!("      {:>3}. (unavailable track {})", i + 1, track.id);
            } else {
                println!(
                    "      {:>3}. {:>8}  {}{}",
                    i + 1,
                    duration(track.duration_ms()),
                    track_name(track),
                    availability_note(track)
                );
            }
        }
    }
}

fn describe(user: &User) -> String {
    format!(
        "{} ({})",
        user.username(),
        user.permalink_url.as_deref().unwrap_or("?")
    )
}

fn track_name(track: &Track) -> String {
    format!("{} — {}", track.artist(), track.title())
}

fn availability_note(track: &Track) -> &'static str {
    match track.availability() {
        Availability::Preview => "  [preview only]",
        Availability::Blocked => "  [blocked]",
        Availability::Full | Availability::Unknown => "",
    }
}

/// `2024-05-01T12:34:56Z` → `2024-05-01`.
fn date(timestamp: Option<&str>) -> &str {
    timestamp.and_then(|t| t.get(..10)).unwrap_or("          ")
}

fn duration(ms: u64) -> String {
    let secs = ms / 1000;
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

fn print_json<T: Serialize + ?Sized>(value: &T) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

/// The library (for its settings), with the old client_id cache file moved into it.
fn open_library() -> Result<Library> {
    let path = Library::configured_path().context("could not find a data directory")?;
    let mut library = Library::open(&path)
        .with_context(|| format!("could not open the library at {}", path.display()))?;
    scdj_core::settings::migrate_legacy_client_id(&mut library)?;
    Ok(library)
}

fn init_logging(verbose: u8) {
    let default = match verbose {
        // symphonia logs harmless format quirks (e.g. "skipped 4 bytes of junk") as warnings.
        0 => {
            "warn,symphonia_core=error,symphonia_format_isomp4=error,symphonia_bundle_mp3=error,symphonia_codec_aac=error"
        }
        1 => "info",
        _ => "debug,hyper=info,reqwest=info",
    };
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(default));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_durations() {
        assert_eq!(duration(0), "0:00");
        assert_eq!(duration(65_432), "1:05");
        assert_eq!(duration(3_723_000), "1:02:03");
    }

    #[test]
    fn formats_dates() {
        assert_eq!(date(Some("2024-05-01T12:34:56Z")), "2024-05-01");
        assert_eq!(date(None).len(), 10);
    }

    #[test]
    fn cli_is_well_formed() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }
}

//! `scdj`: command-line access to SoundCloud likes and playlists (Phase 0 spike).

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::{ArgAction, Parser, Subcommand};
use directories::ProjectDirs;
use scdj_soundcloud::{
    Availability, Client, Config, Playlist, PlaylistLike, Track, TrackLike, User,
};
use serde::Serialize;

/// Environment variable holding the browser session token for signed-in mode.
/// (Not a command-line flag, so the token never ends up in shell history.)
const TOKEN_ENV: &str = "SCDJ_SC_OAUTH_TOKEN";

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
    /// Show the client_id in use (discovering one if needed).
    ClientId {
        /// Ignore the cache and discover a fresh one.
        #[arg(long)]
        refresh: bool,
    },
    /// Show a profile.
    User {
        /// Profile URL or permalink (e.g. `https://soundcloud.com/name` or `name`).
        /// Defaults to the signed-in user when SCDJ_SC_OAUTH_TOKEN is set.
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

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    init_logging(cli.verbose);

    let cache = client_id_cache();
    let cached_id = cache.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
    let client_id = cli
        .client_id
        .clone()
        .or(cached_id.as_deref().map(str::trim).map(str::to_string))
        .filter(|id| !id.is_empty());
    let oauth_token = std::env::var(TOKEN_ENV)
        .ok()
        .filter(|t| !t.trim().is_empty());

    let client = Client::new(Config {
        client_id,
        oauth_token,
        raw_dump_dir: cli.save_raw.clone(),
        ..Config::default()
    })?;

    let result = run(&cli, &client).await;

    // Remember a newly discovered client_id, even if the command itself failed.
    if let (Some(path), Some(id)) = (&cache, client.current_client_id().await)
        && cached_id.as_deref().map(str::trim) != Some(id.as_str())
    {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, &id);
    }
    result
}

async fn run(cli: &Cli, client: &Client) -> Result<()> {
    match &cli.command {
        Command::ClientId { refresh } => {
            let id = if *refresh {
                client.refresh_client_id().await?
            } else {
                client.client_id().await?
            };
            println!("{id}");
        }

        Command::User { profile } => {
            let user = target_user(client, profile.as_deref()).await?;
            if cli.json {
                print_json(&user)?;
            } else {
                print_user(&user);
            }
        }

        Command::Likes { profile, limit } => {
            let user = target_user(client, profile.as_deref()).await?;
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
            let user = target_user(client, profile.as_deref()).await?;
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
         - Is this your account? Your display name can differ from the profile URL: open your\n  \
           profile on soundcloud.com and copy the URL from the address bar.\n\
         - If it is yours, your {what} may be private or hidden from your public profile.\n  \
           Signed-in mode can read them: set {TOKEN_ENV} (see README) and run the command\n  \
           without a profile.",
        describe(user)
    );
}

/// The profile given on the command line, or the signed-in user.
async fn target_user(client: &Client, profile: Option<&str>) -> Result<User> {
    match profile {
        Some(profile) => Ok(client.resolve_user(profile).await?),
        None if client.is_signed_in() => Ok(client
            .me()
            .await
            .context("could not load the signed-in user (is the session token still valid?)")?),
        None => bail!(
            "give a profile URL or permalink, or set {TOKEN_ENV} to use the signed-in account"
        ),
    }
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

fn client_id_cache() -> Option<PathBuf> {
    ProjectDirs::from("", "", "scdj").map(|dirs| dirs.cache_dir().join("client_id"))
}

fn init_logging(verbose: u8) {
    let default = match verbose {
        0 => "warn",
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

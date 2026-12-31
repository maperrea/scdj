# ScDJ

A SoundCloud-based library manager for DJs: deep tagging, crates, track preparation, and (later) USB export for
CDJs and VirtualDJ. See [`PLAN.md`](PLAN.md) for the full implementation plan.

**Status:** early. A desktop app and a command-line tool (`scdj`) for your SoundCloud likes and playlists: browse, preview, and download originals where the artist allows it.

## Desktop app

Requires Rust, Node.js, pnpm, WebKitGTK, and GStreamer's good plugins (`gst-plugins-good`, without it the SoundCloud
login window crashes). On Arch/CachyOS, `scripts/install-deps.sh` installs everything for the app and the CLI; on
other systems it prints the package list.

```sh
pnpm install
pnpm build        # release build → target/release/scdj-desktop
pnpm dev          # development mode with hot reload
```

The **Library** view shows ScDJ's own library (a SQLite database in `~/.local/share/scdj/library.db`). It's empty
until importing your SoundCloud likes arrives; to try it with a big made-up library:

```sh
target/release/scdj dev fake-library /tmp/fake.db          # 50,000 made-up tracks, in a separate file
SCDJ_LIBRARY=/tmp/fake.db target/release/scdj-desktop
```

Settings (download folder, where the library file is) are behind the gear button at the bottom of the sidebar;
they're stored in the library and shared with the CLI.

Log in with the button in the sidebar (it uses your browser's SoundCloud login, like `scdj login`, and shares the
saved session with the CLI), or browse any public profile. Double-click a track to play it; Space plays/pauses,
↑/↓ move, Enter plays, Ctrl+F filters. Downloadable tracks have a download button; the download folder is shown
at the bottom of the sidebar.

The search field finds tracks, people and playlists on SoundCloud and YouTube; "SC" or "YT" on the artwork says where
a result comes from. YouTube results open in your browser. Their download button saves the audio as `.m4a` with
[yt-dlp](https://github.com/yt-dlp/yt-dlp), which must be installed; YouTube tracks can't be added to the library.

## Build (CLI)

Requires a Rust toolchain and the ALSA headers (on Arch/CachyOS: `scripts/install-deps.sh`, see above).

```sh
cargo build --release
cargo test
```

The binary ends up at `target/release/scdj`.

## Usage

No SoundCloud app registration is needed: `scdj` uses SoundCloud's public web API, the same one soundcloud.com
uses, and discovers the `client_id` from the web app (cached in `~/.cache/scdj/client_id`).

```sh
scdj user https://soundcloud.com/<you>        # profile summary
scdj likes <you>                              # all liked tracks, newest first
scdj likes <you> --limit 20                   # only the 20 most recent
scdj playlists <you>                          # your playlists + liked playlists
scdj playlists <you> --own --tracks           # your playlists with every track
scdj likes <you> --json > likes.json          # machine-readable output
scdj play https://soundcloud.com/artist/track # stream a track (Ctrl+C stops; nothing is saved)
scdj download https://soundcloud.com/artist/track # original file into your download folder (or --out DIR)
scdj client-id --refresh                      # force a new client_id
```

### Your own account

```sh
scdj login                       # finds your account, or opens soundcloud.com so you can log in
scdj likes                       # no profile argument → your own account, private items included
scdj playlists --tracks
scdj logout                      # forget the saved session
```

`scdj login` looks for the SoundCloud login of the browser you already use. It reads only the soundcloud.com
`oauth_token` cookie, nothing else. If it finds none, it opens soundcloud.com in your browser and continues
automatically once you've logged in. The session is stored in the system keychain (KWallet / GNOME Keyring, via
Secret Service), or in `~/.config/scdj/session` (readable only by you) if no keychain is available.

Supported browsers: Firefox and Firefox-based browsers (LibreWolf, Waterfox, Floorp, Zen, Cachy Browser), native
or Flatpak. Chromium-based browsers encrypt their cookies and aren't supported yet. With those, copy the
`oauth_token` cookie value by hand (dev tools → Application → Cookies) and set it in the environment:

```sh
export SCDJ_SC_OAUTH_TOKEN='…'   # gives full access to your account: keep it private
```

The session token gives full access to your SoundCloud account; never share it.

Other options: `--save-raw <dir>` stores every raw API response (useful for test fixtures), `-v`/`-vv` for logs.

`scdj download` saves the uploader's original file (often lossless WAV/AIFF/FLAC) for tracks whose uploader enabled
downloads on SoundCloud. It needs `scdj login` and counts toward the uploader's download limit, like the download
button on soundcloud.com. For other tracks it shows the track's buy or free-download link, if there is one.

Playback streams AAC (or MP3) into memory and plays it through your default audio output (ALSA/PipeWire).
Some tracks are only available DRM-protected on SoundCloud; ScDJ doesn't play those.

## Disclaimer

SoundCloud's web API and YouTube's pages are undocumented and may change at any time; using them this way is most
likely against their terms of use. ScDJ is a personal, open-source project, not affiliated with SoundCloud or YouTube.

## License

[GPL-3.0-or-later](LICENSE)

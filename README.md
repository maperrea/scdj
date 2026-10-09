# ScDJ

A SoundCloud-based library manager for DJs: deep tagging, crates, track preparation, and (later) USB export for
CDJs and VirtualDJ. See [`PLAN.md`](PLAN.md) for the full implementation plan.

**Status:** Phase 0. A command-line tool that reads your SoundCloud likes and playlists.

## Build

Requires a Rust toolchain (on Arch/CachyOS: `sudo pacman -S rustup && rustup default stable`).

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
scdj download https://soundcloud.com/artist/track --out ~/Music  # original file, if the uploader allows downloads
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

SoundCloud's web API is undocumented and may change at any time; using it this way is most likely against
SoundCloud's terms of use. ScDJ is a personal, open-source project, not affiliated with SoundCloud.

## License

[GPL-3.0-or-later](LICENSE)

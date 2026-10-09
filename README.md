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
scdj client-id --refresh                      # force a new client_id
```

Profile mode only sees public data. For private playlists and other data from your account, use **signed-in mode**:
copy the value of the `oauth_token` cookie from a logged-in soundcloud.com tab (browser dev tools → Storage/Application
→ Cookies) and put it in the environment. Commands without a profile argument then use your own account:

```sh
export SCDJ_SC_OAUTH_TOKEN='…'   # gives full access to your account: keep it private
scdj playlists --tracks
```

Other options: `--save-raw <dir>` stores every raw API response (useful for test fixtures), `-v`/`-vv` for logs.

## Disclaimer

SoundCloud's web API is undocumented and may change at any time; using it this way is most likely against
SoundCloud's terms of use. ScDJ is a personal, open-source project, not affiliated with SoundCloud.

## License

[GPL-3.0-or-later](LICENSE)

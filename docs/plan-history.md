# ScDJ — Plan history

Full notes on finished `PLAN.md` items, moved here to keep the plan small. `PLAN.md` keeps the item's title and a one-line note
ending in `→ history`; this file has the original text (spec, details, file lists, live results, reasons), moved verbatim.

Organised by phase (`## Phase N — …`), then by item (`### <item title>`, the same title as in `PLAN.md`, so a grep finds both), in
plan order. Sub-items of an item get their own entry under their own title. Read an entry only when you need the details.
When an item is ticked `[x]`/`[~]`, add its full note here (new entry, or extend the existing one) and keep a one-line note in `PLAN.md`.

## Phase 0 — Research and setup

### Study yt-dlp's SoundCloud extractor

- [x] **Study yt-dlp's SoundCloud extractor** (`yt_dlp/extractor/soundcloud.py`). *(Done Oct 2026: rate limit, bot-protection handling, private-link tokens, preview detection and protocol fallback adopted; findings in §6.1.)* It is the most up-to-date public reference for how the web API works, and its git history shows what broke over the years and how it was fixed.

### Spike: `client_id` discovery.

- [x] Spike: **`client_id` discovery.** *(Done: `crates/scdj-soundcloud`; cached as a device setting in the library since Phase 1, first in `~/.cache/scdj/client_id`.)* Fetch `https://soundcloud.com`, find the `a-v2.sndcdn.com/assets/*.js` scripts, extract the 32-character `client_id` with a regex, cache it, and re-discover it automatically on HTTP 401/403.

### Spike: signed-in mode (optional).

- [x] Spike: **signed-in mode (optional).** *(Done: `scdj login` imports the session from Firefox-family browsers, or opens soundcloud.com and waits for you to log in, then stores it in the system keychain (`crates/scdj-session`); also used by the desktop app. Confirmed working with a real account. Moved to Phase 2: the feed (feed importer) and Chromium-family browsers (account linking).)* Copy the `oauth_token` cookie from your browser's SoundCloud session and call `/me` and the feed (`/stream`) with an `Authorization: OAuth <token>` header.

### Spike: streaming.

- [x] **Spike: streaming.** *(Done: `crates/scdj-player` + `scdj play <track>`; findings in §6.1. Native route works: about 0.8 s from launch to audio.)* From a track's `media.transcodings`, request the stream URL (with `client_id`, plus `track_authorization` when present) and see which formats come back (HLS AAC, HLS Opus, HLS/progressive MP3), the segment container, and how long the URLs stay valid. Then play one track natively (`m3u8-rs` + `symphonia` for AAC/MP3, libopus for Opus, `cpal`). If the native route is blocked, use the webview fallback (hls.js); on Linux, check that WebKitGTK plays AAC (needs GStreamer `gst-libav`).

### Decide on a polite request budget

- [x] Decide on a polite request budget: throttle, 2–4 concurrent requests, backoff on HTTP 429. *(Done: requests are sequential through a token bucket (burst of 30, then 0.8 requests/s, which stays under ~600 per 10 minutes); 429/5xx retried with exponential backoff or `Retry-After`; DataDome bot protection is reported as its own error.)* That way importing a large like history doesn't get you blocked.

## Phase 1 — Foundation

### Desktop app with the Phase 0 features

- [x] **Desktop app with the Phase 0 features** *(started early, Oct 2026)*: `apps/desktop` (Tauri 2 + SvelteKit) with login through the browser, likes, own and liked playlists, browsing public profiles, a filterable virtualized track table, streaming playback with pause/resume/stop, and downloads of originals (folder picker, progress, "show in folder", buy/download links). Runs from `target/release/scdj-desktop`. Checked visually on a virtual display (Xvfb, §6.6).

### Set up the monorepo

- [x] Set up the monorepo: a Cargo workspace plus a pnpm workspace (`apps/desktop`, `packages/ui`, `packages/backend`, `packages/types`); Tauri app with SvelteKit (`adapter-static`, `ssr = false`); lint/format (clippy, rustfmt, eslint, prettier, svelte-check). CI is optional, for later (see "Decisions made" and Phase 15). *(Done: workspaces, Tauri + SvelteKit, clippy/rustfmt/svelte-check, eslint (`pnpm lint`, a small type-aware rule set: unhandled promises, unused code, `{#each}` keys, `{@html}`, `==`, `console`; it found a startup error that would have gone unhandled) and prettier (`pnpm format` / `pnpm format:check`, single quotes, 110 columns). Dependencies are pinned to versions at least a few days old, as pnpm 11's supply-chain check requires.)*

### Prepare for the web frontend (Phase 10)

- [x] **Prepare for the web frontend (Phase 10)** with three cheap rules from the start: *(all three are followed: the UI only uses `ScdjBackend`; library reads and writes go through `scdj-core` (`Library` queries and `execute(Command)`), with the Tauri commands as thin wrappers; downloads and folder pickers are the optional `DesktopFeatures`. Browsing SoundCloud still calls the API directly from Tauri commands; it moves into `scdj-core` with the Phase 2 importers.)*
  - Svelte components in `packages/ui` never call Tauri directly. They only use the `ScdjBackend` interface from `packages/backend`, which is implemented with `invoke`/events for now.
  - Every library operation the UI needs is a **command in `scdj-core`** with serializable input and output types. The Tauri layer is a thin wrapper, and the server will be another thin wrapper.
  - Desktop-only features (player engine, downloads, export, devices) are separate, optional parts of the interface, so the web app can simply leave them out.

### SQLite schema for the MVP tables (§3.1)

- [x] SQLite schema for the MVP tables (§3.1) with migrations (`refinery` or `sqlx migrate`), a repository layer, and unit tests. *(Done in `crates/scdj-core`: all 13 tables, a small own migration runner using `PRAGMA user_version` instead of refinery/sqlx (no extra dependency, no rusqlite version pinning), WAL mode and foreign keys on, repository functions for tracks, settings, and the change log. SoundCloud tracks get a deterministic UUID v5 from their SoundCloud id; other ids are UUID v7. 50k tracks: insert 0.8 s, count + page about 10 ms (release build).)*

### Command layer

- [x] **Command layer** (§3 design notes): every mutation is a command that writes data and a `ChangeLog` row in one transaction. *(Done: `Library::execute(Command)`; the log stores the command itself as JSON with a hybrid-logical-clock timestamp and the device id (created per database). First command: `UpsertScTracks` (adds tracks or updates their SoundCloud data, never the user's own columns). Further commands come with the phases that need them: imports in Phase 2, tags and crates in Phase 4.)*

### Settings store, structured logging (`tracing`), error handling shown in the UI

- [x] Settings store, structured logging (`tracing`), error handling shown in the UI (toasts plus a log view). *(Settings store done (`scdj-core/src/settings.rs`): typed keys in the library's `setting` table, in two scopes. **Device** settings stay on this machine and are written directly: download folder, the cached SoundCloud `client_id` (moved from `~/.cache/scdj/client_id`), and the last view (restored on start). **Library** settings will sync, so they go through the `SetLibrarySetting` command and the change log; the first ones (tag hotkeys) moved to Phase 4. Shared by the app (settings dialog behind the gear button in the sidebar) and the CLI (`scdj download` uses the same download folder). Logging and toasts done. The log view moved to Phase 4, next to the local-save items whose problems it shows.)*

### `platform/` module with the Linux implementations

- [x] `platform/` module with the Linux implementations (secrets, paths, later tray/autostart/drives) behind small traits, following the portability rules in §6.6. *(Started as the `crates/scdj-platform` crate (shared by CLI, app, and libraries): `Paths` (config/data/cache/music folders, library file, default download folder, Firefox profile locations) and the `SecretStore` interface with the Linux Secret Service, a private-file store (owner-only file; deliberately not encrypted, see §6.6), and an in-memory store for tests. `directories` and `keyring` are only used there now. Moved to the phases that need them, implemented in `scdj-platform`: media controls (Phase 3), tray and autostart (Phase 9, local-only polling), removable drives (Phase 12).)*

### Background job system

- [x] Background job system (import jobs now; downloads, analysis, and exports later) with progress events streamed to Svelte stores. *(Done in `crates/scdj-core/src/jobs.rs` (in memory; the server can reuse it): `Jobs::run` runs a job's work and records its status (queued, running, done, failed, cancelled), the current step and progress, and the outcome or error. Every change goes out as a `job` event into a Svelte store (`packages/ui/src/jobs.svelte.ts`). Imports and the automatic sync share a lane and run one at a time, in order: "Update from SoundCloud" during a sync now waits instead of failing with "An import is already running", and a sync tick while an import waits or runs is skipped. The sync is a quiet job, listed afterwards only if it changed something. Downloads of originals are jobs too, and the table's download progress comes from the store. Any job can be cancelled; a cancelled download leaves no `.part` file behind. This replaced the separate `import-progress` and `download-progress` events. Saved jobs, priorities, and retries come with Phase 6's download queue.)*

### Library table backed by SQLite

- [x] Library table backed by SQLite: "Library" view in the sidebar (count + paged rows from `scdj-core`), database filter, placeholder rows while pages load; the real library lives at `~/.local/share/scdj/library.db` (override: `SCDJ_LIBRARY`) and stays empty until the Phase 2 importers fill it.

### UI shell

- [x] UI shell: sidebar (SoundCloud sources + crates), a virtualized track table, a detail panel, a player bar, and a jobs drawer. Dark theme. *(Done: sidebar, virtualized table (a small own component instead of `@tanstack/svelte-virtual`), player bar, dark theme, notifications, jobs drawer ("Jobs" in the sidebar shows how many are running; the drawer lists running and recent jobs with progress, outcome or error, a cancel button, and "Clear finished"; checked on Xvfb). Crates in the sidebar come with Phase 4. Detail panel on the right (`packages/ui/src/DetailPanel.svelte`, toggled with the header button or `I`): the selected track, or the playing one, with large artwork, badges, play / open on SoundCloud / buy or download, duration, genre, BPM, label, release and upload dates, liked date, SoundCloud tags, the saved playlists it's in (click to open), and the description. It reads the library plus tracks loaded this session, never the network, so it works offline; editing comes with Phase 4)*

## Phase 2 — SoundCloud integration

### `SoundCloudSource` trait with the api-v2 backend

- [x] **`SoundCloudSource` trait** with the api-v2 backend. The domain types (`ScTrack`, `ScUser`, `ScPlaylist`) don't depend on the backend, so an official-API backend can be added later without touching the library. Track IDs are the same in both APIs. *(Done: `crates/scdj-soundcloud/src/source.rs` has the trait (profiles, likes, playlists with full track loading, streams, original downloads) and the domain types `ScTrack`, `ScUser`, `ScPlaylist`, `ScTrackLike`, `ScPlaylistLike`, with `Playability` (full / preview / blocked / DRM / unknown) and `OriginalDownload` decided by the backend. The api-v2 backend is `Client` (`api_v2.rs` converts the api-v2 responses); what only the backend needs (stream formats, `track_authorization`, secret tokens) stays private inside the domain types. The CLI, the desktop app, and `scdj-acquire` (`AudioProvider` now takes `&ScTrack` and an `Arc<dyn SoundCloudSource>`, as in §0) use only the trait. The CLI's `--json` prints the domain types; `--save-raw` still saves the raw API responses.)*

### Account linking, two modes

  - *(Done early: browsing any public profile without login in the app, browser login, keychain storage with the owner-only file fallback and warning (§6.6), log out button. **Login window done** (`apps/desktop/src-tauri/src/login_window.rs`): "Log in to SoundCloud" opens soundcloud.com/signin in an incognito ScDJ window (cookies stay in memory; nothing but the token is kept), reads the HttpOnly `oauth_token` cookie once a second, checks it with `/me`, then closes the window and saves the token; closing the window cancels. The window has no access to ScDJ's commands (capabilities cover only the main window) and only navigates to https pages, plus `about:`/`blob:`/`data:` frames inside them (blocking `about:srcdoc` frames broke SoundCloud's DataDome check, which then showed "Verification Required"). Browser import is the fallback link under the button. The sidebar's "Log in to SoundCloud" opens this welcome screen (both options) over the library, with a way back. Checked on Xvfb: the real sign-in page renders, and the whole flow (cookie → `/me` → saved → logged in; and cancelling) works against a local mock; a real login works, including SoundCloud's bot check (a slider captcha), confirmed with a real account. That captcha crashed WebKitGTK until `gst-plugins-good` was installed (§6.6; now in `scripts/install-deps.sh`); without it the window still freezes, see §11 Known issues. Likes and playlists are imported into the library by the importers below.)*

### Importers

- [x] Importers: *(likes and playlists done: `scdj-core/src/import.rs` fetches an account through `SoundCloudSource`, then saves it with three commands (`UpsertScTracks`, `SetScLikes`, `SetScPlaylists`), so the library is never locked while waiting for SoundCloud. Each import is a complete snapshot: likes that are gone get `unliked_at`, mirrors of deleted playlists are removed, the user's own data is never touched. The first import links the library to that account; others are refused (see "Decisions made"). In the CLI: `scdj import [profile]`; in the app: "Import from SoundCloud" in the Library view, with progress. Live: 17 likes, 43 playlists, 1,067 tracks in 29 s; importing again changes nothing.)*

### Your playlists and liked playlists (read-only mirrors in the sidebar)

  - [x] Your playlists and liked playlists (read-only mirrors in the sidebar) *(mirrors stored, with their tracks in order and the secret token of private ones. Once the library is linked to an account, the sidebar's Likes and playlists come from the library (marked "saved"), so they work offline and after logging out; browsing another profile stays live. "Update from SoundCloud" in those views re-imports. Checked on Xvfb with the network blocked. Starting offline: the app doesn't wait for SoundCloud to confirm the login; it shows the library at once with the account remembered on this device (device setting `soundcloud_session_account`, never the token), and says SoundCloud can't be reached instead of calling the login expired.)*

### Feed of new tracks

  - [x] **Feed** of new tracks (called the inbox until Oct 2026), with "seen" state: SoundCloud's feed (`/stream`) in signed-in mode; in profile mode, recent uploads from the accounts you follow, polled slowly in rotation *(Done: `scdj-core/src/feed.rs` fetches through `SoundCloudSource` (new: `feed`, `followings`, `user_tracks`) and saves with `AddFeedItems` / `SetFeedSeen` (migration `0003_inbox`: who posted or reposted, when added), writing only what's new. Signed in as the library's account it reads SoundCloud's feed back to the newest item already in the feed; otherwise it checks 10 followed accounts per run in rotation (their newest uploads; the list of followed accounts is loaded again at most every 6 hours; the place is the device setting `feed_followings_poll`). Details in "Decisions made". A track already seen stays seen when someone reposts it. Every import and every automatic sync also fills the feed (a failure there only logs a warning and keeps the import); `scdj import` too. Feed tracks stay out of the library (migration `0004_feed`: `track.in_library`; `UpsertFeedTracks` stores them outside it, `AddToLibrary` puts them in, and liking a track or a playlist mirror puts it in too; the migration took the feed-only tracks already imported back out), unless the library setting `feed_adds_to_library` is on. In the app: "Feed" in the sidebar with the number not seen yet, a + button per row to add a track to the library, the setting in Settings, a New / All switch, "Mark all as seen", a seen toggle per row, the posted date and "reposted by", and playing a track marks it seen. Live: 12 tracks from the feed of the test account (4 followings), 4 in profile mode; a second run writes nothing. Checked on Xvfb.)*

### Store what playing showed about each track

  - [x] Store what playing showed about each track (DRM-only or not, see the Phase 3 badges) and the stream formats, so library rows show the "DRM" badge too *(migration `0002_import`: `sc_playability` is the backend's judgement at import (full / preview / blocked / drm / unknown); `sc_drm_only` is what playing showed (`SetDrmOnly`, written by the app only when it changes) and is never overwritten by imports. The conclusion is stored instead of the raw stream formats, which stay inside `scdj-soundcloud`.)*

### Incremental re-sync

- [~] Incremental re-sync: on startup and every few minutes, fetch only new likes, playlist changes, and feed items; detect unlikes and deleted/blocked tracks. Also write only what changed: a full import currently logs the whole snapshot in the change log (about 700 KB for 1,067 tracks) even when nothing changed. *(Done: every import compares with what's stored and writes only the differences (new or updated tracks, new or re-dated likes and unlikes, new, changed, or removed playlist mirrors); an import that finds nothing writes nothing. `fetch_changes` gets only what's new: the newest page of likes (the whole history only if the profile's like count shows something older was unliked, or the page doesn't reach a known like), the playlist lists, and the tracks of playlists whose `last_modified` changed. The app runs it 10 s after start and then every 10 minutes, as a quiet background job (Phase 1) (quietly offline; a notice when something changed, and the open lists refresh); "Update from SoundCloud" and `scdj import` stay thorough, `scdj import --quick` syncs. Live: a quick sync takes about 1 s (5 requests), and a full import of an unchanged account writes nothing. Feed items: every sync also fills the feed (one feed request when signed in; up to 10 accounts' uploads in profile mode).)*

### Search SoundCloud (tracks, users, playlists) and paste a SoundCloud URL

- [x] Search SoundCloud (tracks, users, playlists) and **paste a SoundCloud URL** to resolve it. Any found track can be tagged or added to a crate without liking it. *(Done: the sidebar's field is "Search SoundCloud or paste a link…" (runs on Enter, so no requests while typing). Results open in a Search view with Tracks / People / Playlists tabs: tracks in the usual table (play, download, detail panel, "+" adds to the library without liking; "Show more" after the last track loads 50 more), people open as a browsed profile, playlists open live. A pasted soundcloud.com link (with or without `https://`, `www.`, `m.`) shows the track, or opens the profile or playlist directly. The last search stays in the sidebar. `SoundCloudSource` got `search_tracks` / `search_users` / `search_playlists` / `resolve_url`. Tagging and crating found tracks moved to Phase 4 (tags and crates don't exist yet); until then "+" keeps them.)*

### Show artwork (cached on disk), artist, duration, SoundCloud genre/tags, and availability from `policy`

- [x] Show artwork (cached on disk), artist, duration, SoundCloud genre/tags, and availability from `policy`: full stream, 30-second preview only (`SNIP`), or blocked (`BLOCK`). *(Done early in the track table: artwork, artist, duration, genre, and Preview/Blocked/DRM badges. SoundCloud tags are imported (`sc_tag_list`), parsed (`parse_tag_list`, quoted multi-word tags), and shown as chips in the detail panel. Artwork disk cache: every image the app shows (artwork, avatars, any size) loads through the app's `artwork://` protocol, which serves it from `~/.cache/scdj/artwork` or downloads and saves it (`ArtworkCache` in `scdj-soundcloud/src/artwork.rs`; only images on SoundCloud's CDN); `ScdjBackend.imageSrc` gives the URL, so a web backend can use SoundCloud's directly. Images that can't load are hidden. Pre-warming: after an import and after every automatic sync, a quiet "Cache artwork" job downloads the 67 px artwork of library tracks that isn't cached yet, newest first, at most 4 per second (20 s timeout per image), stopping after 5 network failures in a row (offline); removed or refused artwork is skipped for the rest of the session. A request during a run makes it go another round. Listed in the jobs drawer only if it saved something. The cache is never trimmed: a few KB per track.)*

## Phase 3 — Streaming player

### Engine (native, per the Phase 0 spike)

- [~] **Engine** (native, per the Phase 0 spike): *(Done: `scdj-player` `engine.rs` + `Playback::seek`. A seek restarts decoding from `init.mp4` and the segment that holds the target, using a per-track in-memory segment cache. Progressive streams seek inside the downloaded part or with a `Range` request; the byte offset comes from the metadata duration and Content-Length, falling back to the bitrate. The cpal output stays open across seeks and is flushed on a seek. Rapid seeks are coalesced so the newest one wins. Stream URLs are renewed through a `StreamRefresher` (the CLI and desktop app reload the track and call `stream()` again, which also renews `client_id`) on 401/403/410 or when the URL is about to expire. Desktop `seek` command + `ScdjBackend.seek`. Errors no longer include URLs (`without_url()`). Tested offline with a fake output in `crates/scdj-player/tests/seek.rs`.)*

### Waveform

- [x] **Waveform:** render SoundCloud's waveform data (from `waveform_url`) in the player bar, click to seek, played position shown. *(Done: `waveform_url` points to JSON (`{"width":1800,"height":140,"samples":[…]}`; older `.png` URLs are rewritten to `.json`). `WaveformCache` in `scdj-soundcloud/src/waveform.rs` keeps them in `~/.cache/scdj/waveforms`, with the same CDN checks as artwork (shared in `cdn.rs`), a 1 MiB limit and no trimming. The desktop `waveform(track_id)` command finds the URL from the in-memory track, then the library's `sc_waveform_url`, then the API. `ScdjBackend.waveform` serves it; App.svelte caches it per track for the session and asks only once playback has started, and a failure is retried only on the next play. `Waveform.svelte` draws mirrored canvas bars (2 px + 1 px gap, pixel-aligned, mean of each bucket) inside the same 24 px seek slider: played part in the accent colour, keyboard focus kept when the waveform appears, plain bar for previews and while loading. Checked on Xvfb with screenshots.)*

### Handle `SNIP` tracks (30-second preview, e.g. SoundCloud Go+ content), `BLOCK` tracks (e.g. geo-blocked), and DRM-only tracks

  - [x] *(done early in the desktop app)* "Preview", "Blocked" and "DRM" badges in the track table. DRM-only is guessed with no request from the stream formats (`stream::likely_drm_only`: AAC offered only encrypted) and confirmed when playing is tried; the confirmed result is kept for the session only. Storing it in the library moved to the Phase 2 importers (until then, library rows show the badge only after a play attempt).

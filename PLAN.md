# ScDJ — Implementation Plan

A SoundCloud-based library manager for DJs: deep tagging, smart crates, and track preparation, with export to
plain folders and later DJ-ready USB sticks (Pioneer/AlphaTheta CDJs, VirtualDJ). Desktop first with remote sync,
then mobile.

**Build order:**
1. **MVP first:** SoundCloud integration, a basic library, streaming playback, and local saving of tags and crates.
2. Then a richer library, offline audio, analysis, and folder export.
3. Then the sync server, a **web frontend** for full library management from any browser, and the v1.0 release.
4. After v1.0: DJ software integration (collection import + CDJ/VirtualDJ USB export), then mobile.

Full notes on finished work (what was built, how, live results, reasons) are in `docs/plan-history.md`; this plan keeps a one-line note per finished item. Read the history only when you need those details.

### Decisions made

| Topic | Decision | Consequences |
|---|---|---|
| MVP scope | **SoundCloud integration + basic library + streaming + local save of tags/crates** | No audio files, analysis, export, or server in the MVP |
| SoundCloud access | **Public web API (`api-v2`) with an auto-discovered `client_id`**, the way yt-dlp does it; no app registration | Works today, but undocumented and can break (§6.1, §7); hidden behind a `SoundCloudSource` trait so an official-API backend can be added later |
| Language | **Rust** core + **Tauri 2** | One language for app, server, and later mobile |
| UI | **Svelte** (Svelte 5 + SvelteKit as a static SPA) | Runs inside Tauri; reused for the web frontend and mobile |
| Web frontend | **Full library management in the browser** (tags, crates, smart crates, metadata, search, preview playback), served by your server. **No downloads, export, or file handling** (Phase 10, last step before v1.0) | Shares Svelte components with the desktop app; the UI talks to an abstract backend from Phase 1 on, so the web app is mostly reuse |
| License | **Open source, GPL-3.0-or-later** (mainly for personal use) | GPL analysis libraries (libKeyFinder, aubio, QM-DSP, Mixxx code) are allowed; no commercial/multi-tenant features needed |
| Storage modes | **Local-only is the default and fully supported** on desktop and mobile; connecting a self-hosted server is optional, and you can switch either way at any time | The app is distributable to people without a server; every feature except the web frontend and 24/7 server-side polling works without one (§2.4) |
| Hosting (your setup) | **Self-hosted sync server on a VPS with a public domain** (Phase 9) | HTTPS via Caddy; server hardening is required (§5.3); audio goes to S3-compatible object storage |
| Acquisition | **Every like is fetched**, including the full like history (Phase 6). This is your default; other users can choose a different policy | Storage planning matters |
| Real audio source | **Uploader-enabled downloads** (`/tracks/{id}/download`) via `SoundCloudDownloadProvider`, implemented early (Phase 0) | Only tracks whose uploader allows downloads; needs `scdj login`; the mock provider remains for everything else in demos and tests |
| Saving streams | **Non-DRM streams can be saved** (user's decision; it replaces "never saves streams"). Original first, else the stream; AAC HLS is remuxed without re-encoding into a **plain (non-fragmented) AAC `.m4a`**, MP3 kept as `.mp3`, flagged lossy. DRM/encrypted streams are never used | Streams are never lossless (AAC 160–256 kbps or MP3 128 kbps); re-encoding them to FLAC/AIFF would only add size. Plain MP4 because some CDJ/XDJ players and DJ software can't read fragmented MP4; AAC-LC `.m4a` is listed by CDJ-900/2000-era manuals. Lossless only comes from originals. A saved stream copy can be replaced by the original later ("Get original") |
| Download all (P6.16) | **One backend batch job per "Download all"**, going through a download lane: one download at a time, at least 1 s between starts, a manual download goes before the batch's next track. Rate limits (429, bot protection) pause every download (Retry-After as a lower bound, else 60 s doubling to 10 min) and retry the same track; the batch stops after 3 pauses at the maximum in a row or 20 failures in a row. The SoundCloud lookup happens inside each track's turn. The confirmation popup (Cancel focused, shortcuts blocked) names the view and counts originals, stream copies and skipped tracks | One job instead of one per track, so a 45k-track view doesn't flood the UI with jobs and events. In memory only: a restart loses the queue (P6.9.1). A cancel at the very end of a stream save discards that file |
| Export to folder (P8.9) | **Copies the current view's local files into a chosen folder** as `Artist - Title.ext`, in one background job; tracks without a file go through the Download all lane first (saved in the download folder and linked, then copied). Stream copies are copied as they are. A file with the same content already in the folder (by size + hash of the source as it is now) is skipped, so a re-export adds nothing; a different file under the name gets ` (2)`. Copies go through a synced part file, never overwrite, and stop on cancel. The download folder itself is refused, and the folder is write-tested before anything is downloaded. One export at a time, alongside Download all | The user's simple export, done early; Phase 8's pipeline (playlists, transcodes, metadata, export record) builds on it later. No playlist file, no transcode, no CLI command, no setting (the last folder is remembered for the session) |
| Audio format | **Lossless**, stored as **FLAC** (default; MP3/AAC selectable for other users) | ≈ 45 MB per track; transcoded to AIFF/WAV only when an export target needs it |
| Collection import | **After v1.0**, together with DJ USB export (Phase 12) | Everything before v1.0 is purely SoundCloud-based |
| Platforms | **Linux first** (your CachyOS machine), up to and including v1.0; **macOS and Windows** in Phase 13; **mobile** in Phase 14 | CI, packaging, and testing are Linux only until Phase 13; code stays portable (§6.6), so the later ports are mostly packaging |
| CI | **Optional, for later**; the repo is private for now | Until then the checks run locally before each commit (`cargo test --workspace`, clippy, rustfmt, `pnpm check`). The GitHub Actions setup is ready to add when wanted (Phase 15, "Optional: CI"); everything the plan says runs "in CI" runs as part of the normal test suite in the meantime |
| SoundCloud account per library | **One**: the first import links the library to that account (library setting `soundcloud_account`); importing another account is refused with a hint to use a separate library file (`SCDJ_LIBRARY`) | Likes and playlist mirrors never mix between accounts; browsing other profiles stays possible, only importing is limited |
| Order after v1.0 | DJ integration (Phase 12), then macOS/Windows (Phase 13), then mobile (Phase 14) | |
| Feed | **Signed in: SoundCloud's feed** (`/stream`, posts and reposts). **Profile mode: the newest uploads of the followed accounts, 10 accounts per sync in rotation.** The first fill takes the last 90 days; nothing older ever comes in. Playlists in the feed with up to 30 tracks (singles, EPs, albums) add their tracks; longer ones are left out. Playing a track marks it seen. **Feed tracks stay out of the library** until you add them (+ in the Feed), like them on SoundCloud, or turn on "Add new feed tracks to the library automatically" (a library setting, off by default) | The "seen" state, adding to the library, and the setting go through the command layer (sync in Phase 9); the rotation's place is a device setting (polling belongs to the machine that does it). Feed tracks are still stored (`track.in_library = 0`), so the Feed works offline and can play, tag, and remember them |
| Audio output device | **Always the system's default output; no device picker in ScDJ.** Route ScDJ to another output (headphones on a separate interface, Bluetooth) with the OS sound settings (e.g. pavucontrol, the desktop's sound panel) | cpal's ALSA host lists ambiguous ALSA names and plugins, misses PipeWire/Bluetooth sinks, and opening a card directly bypasses PipeWire (busy device or other apps lose sound). Revisit with cpal's PulseAudio/PipeWire host if a picker is ever wanted (P3.5) |
| Keyboard shortcuts | **Customizable in Settings → Shortcuts, stored per device** (`device.keybindings`, only the overrides). Matched by the character typed (`KeyboardEvent.key`), so they follow the keyboard layout (AZERTY/QWERTZ). Escape and Tab can't be bound; binding a key another action uses unbinds that action. **Exception: the tag keys `1`–`9` match the physical digit-row and numpad keys** (`KeyboardEvent.code`, with or without Shift), so they work the same on AZERTY and QWERTY; they are reserved like Escape/Tab | Each machine keeps its own keys (no sync). Tagging-mode keys (P4.5) must register as actions in `packages/ui/src/keybindings.svelte.ts` so the same no-clash rule covers them. An older override saved on a digit-row key no longer fires (Settings warns for `1`–`9`) |
| Tag hotkeys (P4.4) | **`1`–`9` toggle the children of the active parent tag; `c` / `Shift+c` cycle the parents (tags with children)** (rebindable actions; until P4.4.1 these were the active category's tags). Each tag's digit is stored on the tag (`tag.hotkey`, unique among siblings; a new child gets the lowest free digit; giving a digit to a tag takes it from the sibling that had it). **Top-level tags have no digit** (moving a tag to the top level clears it; a moved tag keeps its digit only if it's free among its new siblings) | The digits are library data and go through the command layer, so they sync (instead of a `SetLibrarySetting` key, as first planned). The active parent is per window, not saved. A lone top-level tag (e.g. "Favourite") can't be toggled with a digit until it's put under a parent |
| Hierarchical tags (P4.4.1) | **Hierarchical tags replace tag categories and tags** (moved from P5.1 into Phase 4 at the user's request): one `tag` tree (`parent_id`), any depth, e.g. `Techno > Hard Techno > Industrial`. A parent is a normal tag (it can be assigned too); filtering on a parent includes its children. **"Exclusive" becomes a flag on a parent tag** (`children_exclusive`: a track gets at most one of its direct children, e.g. *Set position* → opener/peak/closer). A new migration turns each existing category into a top-level tag with its tags as children (keeping ids, colours, order, digits and the exclusive flag). Deleting a tag deletes its whole subtree; merging moves the source's children under the target; a tag's track count counts each library track once across its subtree | One concept instead of two; categories were a fixed two-level hierarchy anyway. Change-log rows written before the migration (category commands, `createTag` with `categoryId`) are kept as history but can't be replayed (they were test values; Phase 9 sync must start from a snapshot, not replay the log from the beginning) |
| Track table and inline edits (P4.1) | **Keys are stored as Camelot codes** (`8A`; typing `Am`/`C#m` also works, `scdj-core/src/music_key.rs`). Rating 1–5 stars (none = unrated), energy 1–10, colour from 8 colours (any `#rrggbb` accepted). Rating and colour edits apply to the whole selection; title, artist, BPM, key, energy and comment to one row. Editing a track adds it to the library, like tagging. **One column layout (visibility, widths, order) and sort for all views**, stored per device (`device.track_table`); `#` and artwork stay first, the actions cell last, Title moves like the others | Per-view layouts stay P5.7.1; the key picker, notation toggle and tap tempo came with P4.6. Sorted library views take a snapshot of the order when they load, so edits and plays don't move rows until the view reloads |
| Tag filter (P4.3) | **Click the Tags column header to filter by tags**: a popover with the tag tree (checking a parent includes its descendants), match any (default) / all, Clear. **One global filter, kept across view switches** until cleared; the Tags header shows "Tags · N" while it's on, and a view it empties says so with Clear / Edit buttons. Applies to paged library views (SQL) and in-memory views (Likes, playlists, Feed, search) alike | Rows that stop matching after a tag edit stay until the filter or view changes (like the paged snapshots); a play queue keeps the filter it started with |
| Search and value filters (P4.3) | **Full-text search (FTS5, `unicode61 remove_diacritics`) matches word prefixes**, case- and accent-insensitive: every typed word must start a word in the title, artist (incl. uploader, remixer), genre, label, assigned tag names or comment ("tech" finds "Techno", no longer "hardtech"); punctuation splits a word into separate prefixes ("jea-mi" finds "Jean-Michel"). In-memory views use the same rules (`textSearch.ts`). The index `track_fts` is kept current by triggers on `track`, `track_tag` and `tag`. **BPM range, keys (Camelot grid), energy and rating filters open from a "Filters" button next to the filter box** (the column headers already sort); one global filter like the tag filter, kept across views; a bound on a field leaves out tracks with no value for it (BPM = your value, else SoundCloud's) | The triggers make a 50k first import ~3.5× slower (1.3 → 4.7 s; unchanged re-imports skip the index); a future rebuild of `track`, `track_tag` or `tag` must recreate them. With a value filter on, SoundCloud search results and not-imported playlists show nothing (they have no such values), like the tag filter |
| Manual BPM/key (P4.6) | **Keys are shown in Camelot (`8A`) or musical notation (`Am`)**, a device setting (`key_notation`, Settings → Keys) used by the table, detail panel, key filter and key picker; stored values and sorting stay Camelot. **Key picker:** the 2×12 key grid plus a text field (`8A`, `Am`, `C#m`) and Clear, as the Key cell editor and from the detail panel. **Tap tempo:** action `tapTempo` (default `t`) taps for the playing/paused track, else the focused row; the detail panel's Tap button only for its track while that track plays. A gap over 2 s ends the series; at least 4 taps, the last 16 count, rounded to 0.1 BPM, 20–300; the result is saved 2 s after the last tap (even when it equals SoundCloud's, as a manual value), with a toast and Undo (restores the previous BPM only if it hasn't changed since). Prefill: SoundCloud's BPM already shows faint in the BPM column and fills the editor (P4.1) | The Undo button, the detail panel's Tap button and key picker, and the playing-track-first target were added with the implementation (not asked for). Undo doesn't take a track back out of the library (tapping a feed/search track adds it, the toast says so). Mouse taps on the Tap button count on pointer down, for timing |
| Crates (P4.7) | **Folders and crates in the sidebar under "Crates": folders first, then crates, each alphabetical** (no manual order of crates; a folder isn't a view, clicking it toggles it). A crate keeps its own track order: fractional `position` keys (`scdj-core/src/position.rs`) computed by the Library and carried in the commands, so the log replays the same order. **A crate view loads the whole crate in memory** (like a SoundCloud playlist); text filter, tag filter, column sort and the play queue work as there. Add with the track context menu, by dragging rows onto a sidebar crate, or `a` (last-used crate, device setting `last_crate`); adding puts the track in the library. Reorder by drag or `Alt+↑/↓` only in your own order (refused while a column sort is on); `Delete` removes the selected rows from the open crate. Deleting a folder deletes everything in it, after a confirmation in the menu | Drag and drop uses pointer events, not HTML5 DnD (WebKitGTK/Tauri). A crate of 10k+ tracks loads at once; revisit with paging if that gets slow |
| Local save (P4.8) | **Backups:** `VACUUM INTO` copies in `<library dir>/backups/` (`<stem>-<UTC time>-<reason>.db`), made by the desktop app at startup and daily (the CLI makes none), keeping the newest 5 startup copies plus the newest copy of each of the 14 latest days that have one (so restarts can't push out older days; at the user's request, instead of "the last 14"); a copy before every schema migration, never pruned, and no migration without it. **JSON export/import merges** (user's choice): tracks matched by SoundCloud id, your values in the export win for the fields it has, nothing local is deleted, tags/crates matched by id then by name under the same parent, likes only for tracks without local like data and never from another SoundCloud account, settings only when missing; an import that changes nothing writes nothing. Playlist mirrors, the feed, device settings and secrets aren't exported (they come back with a SoundCloud sync). **Log view:** the last 500 warnings/errors in memory (lost on restart; no log file), plus every error/warning toast | An import is one change-log row holding the whole export (tens of MB for a big library); it generates ids while applying, so Phase 9 sync must start from a snapshot, not replay it. Restoring a backup is manual for now (copy the file over `library.db` while the app is closed); a restore UI comes with P6.4 |
| App icon | **The orange donut from the sidebar logo** on a dark rounded tile; source is `apps/desktop/src-tauri/icons/icon.svg` | PNG sizes are rendered from the SVG with `rsvg-convert`; packaging (Phase 11/13) reuses the same source |

---

## 0. Working assumption: audio acquisition is abstracted (from Phase 6 on)

The MVP only **streams**. From Phase 6 on, **every SoundCloud track can be turned into a local lossless audio file**.
How that happens is deliberately out of scope. It sits behind a single interface:

```rust
#[async_trait]
pub trait AudioProvider: Send + Sync {
    /// Stable identifier, e.g. "mock", "server".
    fn id(&self) -> &'static str;
    /// Can this provider deliver audio for this track (and in which formats/qualities)?
    async fn availability(&self, track: &ScTrack) -> Result<Availability>;
    /// Fetch the audio into `dest`, reporting progress. Returns format info + content hash.
    async fn fetch(&self, track: &ScTrack, dest: &Path, progress: ProgressSink) -> Result<FetchedAudio>;
}
```

The rest of the app (library, analysis, export, sync, mobile) only ever sees "a track with a local file",
so the provider can be swapped without touching anything else.

**For the demo, build a `MockAudioProvider`** that:
1. Copies a matching file from a `demo-audio/` folder if one exists (by SoundCloud ID or by "artist - title"), **otherwise**
2. **synthesizes** a placeholder track with the SoundCloud track's real duration: a kick on every beat at a chosen BPM, a bassline/pad in a chosen key, and some 16/32-bar phrase changes so the waveforms look interesting. It uses SoundCloud's `bpm` metadata when present and a seeded random value otherwise. The output is a **FLAC** file (16-bit/44.1 kHz) with Vorbis comments and artwork.

The synthesized audio has a **known ground truth** (BPM, key, downbeat), so the demo can show the analysis
working and the tests can measure analysis accuracy against it.

**Lossless rule:** files are stored in the quality the provider delivers. Lossy input is **never** "upconverted"
to FLAC (that only creates fake lossless files). It is stored as-is and flagged `lossy_source`, so it shows up in a
"not lossless" smart crate.

**Real provider (implemented early, in Phase 0):** `SoundCloudDownloadProvider` in `crates/scdj-acquire` fetches the
original file through `/tracks/{id}/download` when the uploader enabled downloads (often lossless WAV/AIFF/FLAC). It
needs a logged-in session (`scdj login`) and respects the uploader's download limit. CLI:
`scdj download <track> [--out DIR]`. The track's buy or free-download link (`purchase_url`, e.g. a download gate)
is shown next to the download button.

**Stream provider (added early, at the user's request):** `SoundCloudStreamProvider` saves the best **non-DRM** stream
when no original is available: AAC HLS is remuxed (no re-encoding) into a plain, non-fragmented `.m4a` (`remux.rs`),
MP3 is saved as `.mp3`; lossy, flagged as such. Encrypted streams are never used (encrypted transcodings are skipped,
playlists with any non-`NONE` key and MP4s with encryption boxes are refused); previews, blocked and DRM-only tracks
are refused. `ProviderChain` tries the original first and falls back to the stream only when the original is
unavailable (not on network/disk errors). A saved file is linked to its track in the library (`track_file`).

---

## 1. Product scope

### 1.1 MVP (v0.1): "SoundCloud library"
1. **SoundCloud connection** through SoundCloud's public web API (the one soundcloud.com itself uses): link your profile, and optionally sign in with your browser session token for private data. Import likes (full history) and playlists, and keep a feed of new tracks from the accounts you follow; search; resolve pasted URLs; incremental re-sync.
2. **Streaming playback:** instant HLS streaming with DJ-style previewing (skip ahead, jump to parts of the track, play through a queue). Download saves the uploader's original or, otherwise, the non-DRM stream (§0).
3. **Basic library:** all SoundCloud tracks in one fast, searchable, sortable table, with your own metadata (rating, energy, colour, comment, manual BPM/key with tap tempo).
4. **Tags and crates:** hierarchical tags with hotkeys, a keyboard-driven tagging mode, manual crates (local playlists) in folders, filtering by tags.
5. **Local save:** everything stored in a local SQLite database, with automatic backups and JSON export/import.

### 1.2 Towards v1.0
- Advanced library: smart crates, query language, harmonic helper, duplicates, undo/redo (Phase 5)
- Audio acquisition: every like fetched as FLAC (Phase 6)
- Analysis and track preparation: BPM, key, beatgrid, waveforms, cue editor (Phase 7)
- Folder export: audio files + M3U8 playlists + metadata, incremental (Phase 8)
- Remote save: self-hosted sync server on your VPS, including the audio store (Phase 9)
- Web frontend: full library management from any browser, with no downloads or export (Phase 10)

### 1.3 After v1.0
- **DJ software integration (Phase 12):**
  - Import existing collections: local music folders, rekordbox XML / `master.db`, VirtualDJ `database.xml`
  - DJ USB export: VirtualDJ database, Pioneer legacy (`export.pdb` + ANLZ), Pioneer Device Library Plus / OneLibrary, drive formatting
- **Mobile app (Phase 14):** browse, tag, preview, build crates, offline audio, Android USB-OTG export; works standalone, or syncs with a desktop (local network) or a server
- Extra targets: Engine DJ (Denon/Numark), Traktor (NML), Serato crates
- Set planning (ordered sets with transition notes and harmonic/BPM compatibility hints)

### 1.4 Explicit non-goals
- Replacing DJ performance software (ScDJ prepares; CDJs/VirtualDJ perform)
- Running a hosted service for other users, public sign-ups, billing. Other people use the app **local-only** or **self-host** their own server; there is no central ScDJ service.

### 1.5 User flows
**MVP:**
```
Link SoundCloud profile ─► Likes / playlists / feed imported ──► Stream & preview (keyboard)
                                                                        │
                                                                        ▼
                               Tag (hotkeys) · rate · set energy/BPM/key · add to crates
                                                                        │
                                                                        ▼
                                  Saved locally (SQLite + automatic backups + JSON export)
```
**v1.0 adds:** every like fetched as FLAC → automatic analysis → smart crates → folder export → everything synced to your VPS → manage the same library from any browser.
**After v1.0:** collection import, VirtualDJ/CDJ USB sticks, mobile.

---

## 2. Architecture

### 2.1 Tech stack

| Layer | Choice | Why | Needed from |
|---|---|---|---|
| Core logic | **Rust** library crate (`scdj-core`) | Performance and safety; the same core is reused on desktop, mobile, and the server. | MVP |
| Desktop shell | **Tauri 2** | Small binaries, native webview, Rust backend, first-class Svelte support; Tauri 2 also targets iOS/Android. | MVP |
| UI | **Svelte 5 + SvelteKit** (`adapter-static`, SSR off, as Tauri recommends) + TypeScript; a small own virtualized list component (`packages/ui/src/VirtualList.svelte`); a component kit such as shadcn-svelte or Bits UI | Libraries of 50k+ tracks need virtualized lists; Svelte stays fast with large reactive tables. | MVP |
| Shared UI + backend abstraction | pnpm workspace: `packages/ui` (shared Svelte components) and `packages/backend` (a `ScdjBackend` TypeScript interface with a Tauri implementation now and an HTTP implementation in Phase 10) | Lets the web frontend reuse the desktop UI almost entirely. Costs little if set up in Phase 1, and is a lot of work to retrofit later. | MVP |
| Local DB | **SQLite** (rusqlite or sqlx) with FTS5 for search | Local-first, fast, easy to ship. | MVP |
| HTTP | `reqwest` + `tokio` | SoundCloud API, HLS segments. | MVP |
| SoundCloud access | Public web API (`api-v2.soundcloud.com`) with an auto-discovered `client_id`, behind a `SoundCloudSource` trait | No app registration needed; an official-API backend can be added later. | MVP |
| Streaming playback | **Native (decided in Phase 0):** `m3u8-rs` (playlists) + `symphonia` 0.6 (AAC in fragmented MP4, MP3) + `cpal` (output) + `ringbuf`, in `crates/scdj-player`. No Opus decoder needed: SoundCloud serves no Opus streams anymore. | One native player that later also plays local FLAC with cueing; avoids webview codec issues on Linux. | MVP |
| Media keys | `souvlaki` (MPRIS on Linux, media controls on macOS/Windows) | Play/pause/next from the keyboard or headset. | MVP |
| Audio encode | `flacenc` (pure-Rust FLAC encoder); ffmpeg sidecar for export transcodes (AIFF/WAV/MP3) | FLAC for storage; other formats only at export time. | Phase 6 |
| File metadata | `lofty` | Reads and writes Vorbis comments (FLAC), ID3v2 (AIFF/MP3/WAV), MP4 tags. | Phase 6 |
| Analysis | GPL libraries: libKeyFinder, QM-DSP or aubio (see §6.3) | Proven accuracy (Mixxx uses these) instead of writing everything yourself. | Phase 7 |
| Sync server | **Rust (axum) + SQLite** on the VPS; audio in **S3-compatible object storage** (`object_store` crate); Caddy for HTTPS; Docker Compose | One user doesn't need Postgres; object storage is much cheaper per GB than VPS disk for 100+ GB of FLAC. | Phase 9 |
| Web frontend | `apps/web`: SvelteKit static SPA served by Caddy, using `packages/ui` + the HTTP backend; server pushes live updates over SSE/WebSocket; preview playback via the browser's `<audio>` (FLAC from object storage) or the SoundCloud embed player (tracks not fetched yet) | Same components and same Rust command layer as the desktop app; no Tauri needed in the browser. | Phase 10 |
| Mobile | Tauri 2 mobile (reuses the Svelte UI and Rust core) | Same UI code; Flutter is the fallback if Tauri mobile proves too limited. | Phase 14 |

### 2.2 High-level structure (full picture; the MVP modules are marked ●)

```
┌──────────────────────────── Desktop app (Tauri) ────────────────────────────┐
│  UI (Svelte 5 / SvelteKit SPA)                                               │
│   ● Library table · ● Tag panel · ● Crates · ● Player bar                    │
│   Smart crates · Waveform/cue editor · Export · Download queue               │
│        │ Tauri commands / events                                             │
│  ┌─────▼──────────────────────────── scdj-core (Rust) ──────────────────┐   │
│  │ ● soundcloud/  api-v2 client, client_id discovery, imports, throttle │   │
│  │ ● player/      HLS streaming (MVP) + local playback (Phase 6)        │   │
│  │ ● library/     tracks, tags, crates (smart crates in Phase 5)        │   │
│  │ ● commands/    all mutations go through one command layer            │   │
│  │ ● db/          SQLite schema, migrations, backups, JSON export       │   │
│  │ acquisition/   AudioProvider trait, download queue, backfill          │   │
│  │ files/         managed music folder, tagging, dedupe                  │   │
│  │ analysis/      BPM, key, beatgrid, waveforms, loudness                │   │
│  │ export/        pipeline + ExportWriter trait (folder; DJ formats later)│  │
│  │ import/        (Phase 12) folders, rekordbox, VirtualDJ               │   │
│  │ device/        drive detection, formatting (Phase 12)                 │   │
│  │ sync/          change log push/pull, conflict resolution (Phase 9)    │   │
│  └──────────────────────────────────────────────────────────────────────┘   │
└──────────────────────────────────────────────────────────────────────────────┘
          │ HTTPS (Phase 9)                               │ HTTPS
   ┌──────▼──────────────────────────┐           ┌────────▼─────────┐
   │ VPS: Caddy + scdj-server         │           │  SoundCloud API  │
   │ (axum + SQLite) + Litestream     │──────────►│  (API + HLS)     │
   │ + web frontend (static SPA)      │           └──────────────────┘
   └──────┬───────────────▲──────────┘
          │               │ HTTPS: JSON API + live updates (Phase 10)
          │        ┌──────┴──────────────────────────┐
          │        │ Browser: web frontend            │
          │        │ (same Svelte components as the   │
          │        │ desktop app; no export/download) │
          │        └─────────────────────────────────┘
          │ presigned URLs
   ┌──────▼──────────────────────────┐
   │ S3-compatible object storage     │
   │ (FLAC files + DB backups)        │
   └─────────────────────────────────┘
```

### 2.3 Repository layout (monorepo)

```
scdj/
  LICENSE               # GPL-3.0-or-later
  crates/
    scdj-platform/      # OS-specific code: paths, secrets, media controls (tray, autostart, drives later)  (MVP)
    scdj-core/          # domain + services                       (MVP)
    scdj-session/       # SoundCloud login from the browser, session storage  (Phase 0)
    scdj-cli/           # the `scdj` command-line tool            (Phase 0)
    scdj-soundcloud/    # SoundCloudSource trait + api-v2 backend (MVP)
    scdj-player/        # HLS + local playback engine             (MVP)
    scdj-acquire/       # AudioProvider + SoundCloud downloads (Phase 0); queue, mock provider (Phase 6)
    scdj-analysis/      # analyzers + FFI bindings                (Phase 7)
    scdj-export/        # export pipeline, folder/M3U8 writer     (Phase 8)
    scdj-sync-proto/    # shared sync types                       (Phase 9)
    scdj-server/        # self-hosted sync server (axum)          (Phase 9)
    scdj-import/        # folder, rekordbox, VirtualDJ import     (Phase 12)
    scdj-pdb/           # rekordbox export.pdb reader/writer      (Phase 12)
    scdj-anlz/          # ANLZ (.DAT/.EXT/.2EX) reader/writer     (Phase 12)
    scdj-onelibrary/    # exportLibrary.db writer                 (Phase 12)
    scdj-vdj/           # VirtualDJ database.xml reader/writer    (Phase 12)
  apps/
    desktop/            # Tauri app (src-tauri + SvelteKit ui)    (MVP)
    web/                # browser frontend (SvelteKit SPA)        (Phase 10)
    mobile/             # Phase 14
  packages/
    ui/                 # shared Svelte components (table, tag panel, crates, player bar…)  (MVP)
    backend/            # ScdjBackend interface + Tauri impl (MVP) + HTTP impl (Phase 10)
    types/              # TypeScript types generated from Rust (ts-rs / specta)             (MVP)
  deploy/               # Phase 9: docker-compose.yml, Caddyfile, Litestream config
  demo-audio/           # optional real files for the mock provider (gitignored)
  fixtures/             # recorded API responses (MVP), reference exports (Phase 12)
  scripts/              # install-deps.sh: the system packages to build and run ScDJ (§6.6); build.sh: release builds of the CLI and desktop app
  docs/
```

Only create the crates when their phase starts; the list shows where things will go.

### 2.4 Storage modes: local-only or connected

The app is **local-first in every mode**: the library always lives in the device's own SQLite database, and audio
always lives in a local music folder. A server is an *optional addition*, never a requirement.

| | **Local-only** (default) | **Connected to a self-hosted server** |
|---|---|---|
| Library (tags, crates, metadata) | Local SQLite on each device | Local SQLite on each device, synced through the server |
| Audio files | Local music folder (the master copy) | Local folder + master copy in the server's object storage |
| SoundCloud polling for new likes | While the app is running (optionally in the system tray, with autostart) | Also 24/7 on the server |
| Backups | Automatic DB backups + "back up library" to a folder or external drive (DB and, optionally, audio) | Server backups (Litestream, bucket versioning) + local DB backups |
| Multiple devices | Optional direct device-to-device sync on the local network (Phase 14), or JSON export/import | Automatic sync between all devices |
| Web frontend | Not available | Available (Phase 10) |
| Setup | None: install and link your SoundCloud profile | Run the server (Docker Compose), then pair devices |

Rules that keep this working:
- **Sync is a pluggable layer:** `SyncTarget` = `None` (local-only) | `Server` | later `LanPeer`. The command layer and `ChangeLog` work the same in every mode, so switching modes needs no data conversion.
- **Switching is always possible:**
  - local-only → server: the first sync uploads everything
  - server → local-only: disconnecting keeps the full local library and all downloaded audio
- **No feature may silently depend on the server.** Server-only features (web frontend, 24/7 polling, cloud audio mirror) are clearly marked in the UI, and the full test suite runs in local-only mode.
- **Audio acquisition, analysis, and export always run on the device** in both modes.

---

## 3. Data model

### 3.1 MVP tables
```
Track                      -- one row per SoundCloud track seen (liked, in a playlist, in a crate, in the feed);
                              in_library: listed in the library (feed-only tracks aren't, until added or liked)
  id (UUID v7), created_at, updated_at, deleted_at
  sc_track_id (unique), sc_permalink_url, sc_user_id, sc_user_name, sc_title,
  sc_artwork_url, sc_waveform_url, sc_genre, sc_tag_list, sc_bpm, sc_label_name,
  sc_release_year, sc_duration_ms, sc_policy (ALLOW|MONETIZE|SNIP|BLOCK), sc_streamable,
  sc_available (bool, false if deleted/blocked on SoundCloud), sc_fetched_at
  title_override?, artist_override?, remixer?        -- your corrections; never overwritten by re-sync
  bpm?, key? (musical key + Camelot), energy?, rating?, color?, comment?
  play_count, last_played_at

ScLike           track_id, liked_at, unliked_at?            -- full like history
ScPlaylist       id, sc_playlist_id, title, owner, is_own, is_liked, sc_fetched_at
ScPlaylistTrack  sc_playlist_id, track_id, position
FeedItem         track_id, source (following|repost), sc_created_at, seen (bool), sc_user_name, added_at

Tag          id, parent_id?, name, color, children_exclusive (e.g. "Set position" allows only one child), hotkey?, sort
             -- hierarchical since migration 0005 (P4.4.1), which replaced the tag_category table + tag.category_id
TrackTag     track_id, tag_id, created_at

Crate        id, parent_id?, name, kind (folder|crate), sort
CrateTrack   crate_id, track_id, position (fractional index), added_at

PlayHistory  id, track_id, started_at, listened_ms           -- previews count, for "already heard" filters
ChangeLog    seq, entity, entity_id, op, data_json, hlc, device_id
             -- written by the command layer from day one: powers undo later and sync in Phase 9
Setting      key, value_json                                   -- incl. the cached client_id
```

### 3.2 Added later
```
Crate.kind = smart + rules_json                                    (Phase 5)
TrackFile, AcquisitionJob                                          (Phase 6)
Analysis (keyed by content hash), Cue                              (Phase 7)
ExportProfile, ExportRecord                                        (Phase 8)
Device                                                             (Phase 9)
```

Design notes:
- Use UUIDs everywhere (not autoincrement) and timestamps from a hybrid logical clock, so syncing in Phase 9 doesn't need a data migration.
- **All mutations go through one command layer** (`TagTrack`, `AddToCrate`, `SetRating`, …) that writes to SQLite *and* to the `ChangeLog`. It costs little now, and undo/redo (Phase 5) and sync (Phase 9) come almost for free.
- Treat SoundCloud metadata as a *source* (`sc_*` columns), and keep your edits separate, so a re-sync never overwrites your corrections.
- Tracks that disappear from SoundCloud keep all your data (tags, crates, notes) and are marked `sc_available = false`.

---

## 4. Phased roadmap

Rough estimates assume one experienced developer working part-time. Adjust to your situation.
Each phase has **exit criteria**, so it's clear when the phase is done.

**Progress markers:** `[x]` done, `[~]` partly done, `[ ]` not started. The italic notes in this plan are one line; the full notes on
finished work are in `docs/plan-history.md`, grouped by phase. What's still open in a partly done item is listed right
under it as `- [ ] <ID> **Open:** …` sub-items, never hidden inside the note. To find every remaining task, search for `**Open:**`
(leftovers of started items) or `[ ]` (everything not done).

**Item numbers:** every checklist item in a phase has an ID right after its marker, `P<phase>.<n>` (e.g. `P2.4`), and its
sub-items `P<phase>.<n>.<m>` (e.g. `P2.4.1`), so items can be referred to by number. Numbering runs through the whole phase,
across its subsections (Phases 8 and 12). IDs never change: a new item takes the next unused number of its phase (or of its
parent item), wherever it's inserted, and a removed item's number isn't reused. An item that moves to another phase gets a
new ID there; leave "(moved to P…)" at the old place. `docs/plan-history.md` uses the same IDs.

```
── MVP (v0.1): SoundCloud library ──────────────────────────────
Phase 0  Research and setup                      1–2 weeks
Phase 1  Foundation                              2–3 weeks
Phase 2  SoundCloud integration                  2–4 weeks
Phase 3  Streaming player                        2–3 weeks
Phase 4  Basic library, tags, crates, local save 3–4 weeks   ◄─ MVP complete
── Towards v1.0 ────────────────────────────────────────────────
Phase 5  Advanced library and tagging            3–5 weeks   (v0.2)
Phase 6  Audio acquisition (every like, FLAC)    2–3 weeks   (v0.3)
Phase 7  Analysis and track preparation          3–4 weeks   (v0.3)
Phase 8  Folder export                           2–3 weeks   (v0.4)
Phase 9  Self-hosted sync server (VPS)           3–5 weeks
Phase 10 Web frontend (library management)       2–4 weeks
Phase 11 v1.0 release (Linux)                    1–2 weeks   (v1.0)
── After v1.0 ──────────────────────────────────────────────────
Phase 12 DJ software integration (import + USB export)       (v1.x)
Phase 13 macOS and Windows                       3–5 weeks   (v1.x)
Phase 14 Mobile app                                          (v2.0)
Phase 15 Future
```

---

### Phase 0 — Research and setup (1–2 weeks)
Only what the MVP needs. Research for later phases happens at the start of those phases.
- [x] P0.1 **Study yt-dlp's SoundCloud extractor** (`yt_dlp/extractor/soundcloud.py`). *(Done Oct 2026; findings in §6.1.)*
- [x] P0.2 Spike: **`client_id` discovery.** *(Done in `crates/scdj-soundcloud`; cached as a device setting.)*
- [x] P0.3 Spike: resolve your profile URL (`/resolve`) → user ID → page through your likes (`/users/{id}/track_likes`) and playlists. *(Done: `scdj user`, `scdj likes`, `scdj playlists [--tracks]`; recorded responses in `fixtures/soundcloud/`.)*
- [x] P0.4 Spike: **signed-in mode (optional).** *(Done: `scdj login` stores the session in the keychain (`crates/scdj-session`).)*
- [x] P0.5 **Spike: streaming.** *(Done: `crates/scdj-player` + `scdj play <track>`; findings in §6.1.)*
- [x] P0.6 Decide on a polite request budget: throttle, 2–4 concurrent requests, backoff on HTTP 429. *(Done: token bucket, 429/5xx backoff.)*
- [ ] P0.7 Optional, in the background: apply for an official SoundCloud API app anyway. If it's ever approved, it becomes a second backend (§6.1).
- [x] P0.8 Create the repo with a `LICENSE` (GPL-3.0-or-later) and README. *(Private for now. Contribution notes moved to Phase 11, for when the repo is opened.)*

**Exit criteria:** without any app registration, you can resolve your profile, list your likes, and play a SoundCloud stream from Rust code (or the fallback).

### Phase 1 — Foundation (2–3 weeks)
- [x] P1.1 **Desktop app with the Phase 0 features** *(started early, Oct 2026)*: `apps/desktop` (Tauri 2 + SvelteKit), runs from `target/release/scdj-desktop`.
- [x] P1.2 Set up the monorepo: Cargo + pnpm workspaces, Tauri app with SvelteKit, lint/format. CI is optional, for later (see "Decisions made" and Phase 15). *(Done.)*
- [x] P1.3 **Prepare for the web frontend (Phase 10)** with three cheap rules from the start: *(all three are followed)*
  - Svelte components in `packages/ui` never call Tauri directly. They only use the `ScdjBackend` interface from `packages/backend`, which is implemented with `invoke`/events for now.
  - Every library operation the UI needs is a **command in `scdj-core`** with serializable input and output types. The Tauri layer is a thin wrapper, and the server will be another thin wrapper.
  - Desktop-only features (player engine, downloads, export, devices) are separate, optional parts of the interface, so the web app can simply leave them out.
- [x] P1.4 SQLite schema for the MVP tables (§3.1) with migrations, a repository layer, and unit tests. *(Done in `crates/scdj-core`.)*
- [x] P1.5 **Command layer** (§3 design notes): every mutation is a command that writes data and a `ChangeLog` row in one transaction. *(Done: `Library::execute(Command)`.)*
- [x] P1.6 Typed bridge between Rust and Svelte (`tauri-specta` or `ts-rs` generates the TypeScript types from Rust structs). *(ts-rs: DTOs in `apps/desktop/src-tauri/src/dto.rs` → `packages/types/src/generated/` via `cargo test -p scdj-desktop`.)*
- [x] P1.7 Settings store, structured logging (`tracing`), error handling shown in the UI (toasts plus a log view). *(Done except the log view, which moved to Phase 4.)*
- [x] P1.8 `platform/` module with the Linux implementations (secrets, paths, later tray/autostart/drives) behind small traits, following §6.6. *(Done as `crates/scdj-platform`.)*
- [x] P1.9 Background job system (import jobs now; downloads, analysis, and exports later) with progress events. *(Done in `scdj-core/src/jobs.rs`.)*
- [x] P1.10 Library table backed by SQLite: "Library" view in the sidebar (paged rows from `scdj-core`). *(Done; the library is at `~/.local/share/scdj/library.db`.)*
- [x] P1.11 UI shell: sidebar, a virtualized track table, a detail panel, a player bar, and a jobs drawer. Dark theme. *(Done; crates in the sidebar come with Phase 4.)*

**Exit criteria:** the app runs on your Linux machine, shows a library table backed by SQLite with 50k fake rows that scrolls smoothly, and the checks pass (run locally; CI is optional). *(Met: the app's "Library" view reads the local SQLite library page by page (200 rows per page, only around what's visible); with 50k fake rows, jumping to the end and wheel-scrolling show loaded rows right away (checked on Xvfb). Fake data goes into a separate file: `scdj dev fake-library <path>`, then start the app with `SCDJ_LIBRARY=<path>`; it refuses to write into the real library. The filter box searches the library in SQLite with simple word matching until full-text search arrived in P4.3.)*

### Phase 2 — SoundCloud integration (2–4 weeks)
- [x] P2.1 **`SoundCloudSource` trait** with the api-v2 backend. The domain types (`ScTrack`, `ScUser`, `ScPlaylist`) don't depend on the backend, so an official-API backend can be added later without touching the library. Track IDs are the same in both APIs. *(Done in `crates/scdj-soundcloud/src/source.rs`.)*
- [~] P2.2 **Account linking, two modes:**
  - *Profile mode (no login):* enter your profile URL; everything public is imported (likes, public playlists, followings)
  - *Signed-in mode (optional):* this adds the feed, private playlists, and `/me`. The CLI and the desktop app already import the session from Firefox-family browsers (`scdj login`, Phase 0). The desktop app should instead open a **login window** (a Tauri webview on soundcloud.com/signin) and read the `oauth_token` cookie from that webview after login, which works the same for every user and browser. Browser import and pasting a token stay as fallbacks. The token is stored in the OS keychain (`keyring` crate) and never logged, and a clear "log out" button deletes it.
  - *(Done early: public profile browsing, browser login, keychain storage, log out, and the login window (`apps/desktop/src-tauri/src/login_window.rs`).)*
  - [ ] P2.2.1 **Open:** import followings (profile mode) *(the feed already loads the list of followed accounts for its rotation, but only keeps their ids on this device; a mirror in the library is still to do)*
  - [ ] P2.2.2 **Open:** pasting a token in the app (the CLI has `SCDJ_SC_OAUTH_TOKEN`)
  - [ ] P2.2.3 **Open:** browser import from **Chromium-family browsers** (their cookies are encrypted with a key from the keychain)
- [~] P2.3 **API client:** *(done early in `scdj-soundcloud` (Phase 0): everything below except the override in the settings dialog; for now it's the CLI's `--client-id` / `SCDJ_SC_CLIENT_ID`)*
  - `client_id` discovery and caching, with a manual override in settings
  - Cursor pagination via `next_href` (re-append `client_id`)
  - Hydration of playlist track stubs with batched `/tracks?ids=` calls
  - Throttling and retry/backoff
  - Recorded-response fixtures for tests
  - [ ] P2.3.1 **Open:** the `client_id` override in the settings dialog
- [x] P2.4 Importers: *(likes and playlists done in `scdj-core/src/import.rs`; `scdj import`, "Import from SoundCloud" in the app)*
  - [x] P2.4.1 Likes: the **full history**, with `liked_at` timestamps; also as a CLI command (`scdj import`) for testing against your real library
  - [x] P2.4.2 Your playlists and liked playlists (read-only mirrors in the sidebar) *(mirrors stored; the sidebar reads them from the library, so they work offline)*
  - [x] P2.4.3 **Feed** of new tracks, with "seen" state *(done: `scdj-core/src/feed.rs`, "Feed" in the sidebar; see "Decisions made")*
  - [x] P2.4.4 Store what playing showed about each track (DRM-only or not) and the stream formats, so library rows show the "DRM" badge too *(done: migration `0002_import`)*
- [~] P2.5 Incremental re-sync: on startup and every few minutes, fetch only new likes, playlist changes, and feed items; detect unlikes and deleted/blocked tracks. Also write only what changed: a full import currently logs the whole snapshot in the change log (about 700 KB for 1,067 tracks) even when nothing changed. *(Mostly done: `fetch_changes`, writes only differences, the app syncs every 10 minutes.)*
  - [ ] P2.5.1 **Open:** notice deleted or blocked tracks sooner: now they're only noticed when their like or playlist is fetched again, or by a full update
- [x] P2.6 Search SoundCloud (tracks, users, playlists) and **paste a SoundCloud URL** to resolve it. *(Done: Search view in the app. Tagging and crating found tracks moved to Phase 4.)*
- [x] P2.7 Show artwork (cached on disk), artist, duration, SoundCloud genre/tags, and availability from `policy`. *(Done: `artwork://` protocol and disk cache.)*
- [x] P2.8 Attribution: always show the artist name and an "open on SoundCloud" link. *(Artist name everywhere; clicking the title in the player bar opens the track on SoundCloud, and so does the "SoundCloud" button in the detail panel.)*
- [~] P2.9 **Breakage handling:** when SoundCloud changes something, show a clear "SoundCloud connection broken" status instead of failing silently. Keep all API parsing in one module with tolerant deserialization (`#[serde(default)]`, unknown fields ignored), so fixes are small. *(Tolerant parsing done since Phase 0.)*
  - [ ] P2.9.1 **Open:** the "SoundCloud connection broken" status display

**Exit criteria:** after linking your profile, your whole like history and playlists are in the library and new tracks from the accounts you follow are in the feed; re-sync adds new items without duplicates; search and URL paste work; an expired `client_id` is replaced automatically.

### Phase 3 — Streaming player (2–3 weeks)
Streaming only: segments are kept in memory, **nothing is written to disk**.
- [~] P3.1 **Engine** (native, per the Phase 0 spike): *(Done: `scdj-player` `engine.rs`, seeking by segment, stream URL renewal.)*
  - [ ] P3.1.1 **Open:** measure the seek latency targets (under 100 ms in the loaded part, under 500 ms elsewhere) on a real audio device
  - Pick a transcoding (prefer HLS AAC, then MP3) → request its stream URL → fetch the HLS playlist → fetch segments → decode → ring buffer → audio output (done in Phase 0 for playing from the start)
  - **Seeking by segment** (instant, without downloading the whole track first):
    - HLS: find the segment that contains the target time (from the playlist's `#EXTINF` durations), start a new decode from `init.mp4` + that segment onwards, then drop the decoded samples before the exact target position
    - Progressive MP3: an HTTP `Range` request at the byte offset for the target time (constant 128 kbps → 16,000 bytes/s); the MP3 reader resynchronizes on the next frame
    - Keep already-downloaded segments in memory for the track, so seeking back doesn't download again; cancel the downloads that are no longer needed
    - Clear the output ring buffer on seek, so the jump is heard immediately
    - Target: a seek within an already-loaded part plays in under 100 ms, elsewhere in under 500 ms
  - Refresh expired stream URLs automatically (e.g. on HTTP 403), and the `client_id` too if it rotated
- [x] P3.2 **Previewing like a DJ:** this is how you'll go through hundreds of likes. *(Done: hotkeys ←/→ ±10 s, Shift ±30 s, `q`/`w`/`e` → 25/50/75 % (were `1`/`2`/`3` until the user asked for q/w/e), `s` → 1:00, `n`/`p` + player-bar buttons; queue in `packages/ui/src/queue.svelte.ts`; preload via `scdj_player::prepare` + the desktop `preload` command.)*
  - Hotkeys: jump ±10 s / ±30 s, jump to 25/50/75%, "skip intro" (jump to ~1 minute), next/previous track
  - Auto-advance through the current view (likes, crate, search results, feed) as a queue *(crates use it once they exist, Phase 4)*
  - **Preload** the first segments of the next track for instant playback
  - [x] P3.2.1 Media keys next/previous (moved from P3.6) *(Done: MPRIS `Next`/`Previous` → `media-command` event → the UI queue; not yet tried with a real MPRIS client such as `playerctl`.)*
- [x] P3.3 **Waveform:** render SoundCloud's waveform data (from `waveform_url`) in the player bar, click to seek, played position shown. *(Done: `Waveform.svelte`, `WaveformCache`.)*
  - [x] P3.3.1 *(done early, at the user's request)* Click-to-seek on the plain progress bar in `PlayerBar.svelte`. It is an accessible slider: left mouse button only, and ←/→ seek ±10 s (Shift ±30 s, since P3.2) when it has focus. The waveform uses the same slider and seek path.
  - [x] P3.3.2 Fixed K4 (black flicker while playing): the desktop app sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` at startup on Linux unless it's already set (`=0` keeps the DMABUF renderer). *(`disable_webkit_dmabuf_renderer` in `apps/desktop/src-tauri/src/lib.rs`.)*
- [x] P3.4 Pause/resume *(done early for the desktop app)*.
- [x] P3.5 Volume and mute. Output device selection was dropped: ScDJ plays on the system's default output and the OS routes it ("Decisions made"). *(Done: `scdj_player::Volume`, mute button + slider in the player bar, saved per machine.)*
- [x] P3.6 Media keys / OS media controls (`souvlaki`, behind a small trait in `scdj-platform`): play/pause/next/previous. *(Done: `MediaControls` in `scdj-platform/src/media.rs`, MPRIS now-playing + play/pause/stop/seek/raise; next/previous done in P3.2.1.)*
- [x] P3.7 **Play history:** record what you listened to and for how long, so you can filter "not heard yet" and see play counts. *(Done: the desktop app counts audio actually played (not pauses, loading or seek jumps) and records listens of 5 s or more (`RecordPlay` → `play_history`, `track.play_count`/`last_played_at`); "Not heard yet" view; play count in the detail panel. The CLI's `scdj play` doesn't record (it doesn't use the library).)*
- [x] P3.8 Handle `SNIP` tracks (30-second preview, e.g. SoundCloud Go+ content), `BLOCK` tracks (e.g. geo-blocked), and DRM-only tracks (§6.1, about 11% of popular tracks) clearly in the UI.
  - [x] P3.8.1 *(done early in the desktop app)* "Preview", "Blocked" and "DRM" badges in the track table; DRM-only is confirmed by the first play attempt and stored in the library.

**Exit criteria:** any playable track starts within about a second, skipping around is instant, you can preview 50 likes in a row from the keyboard alone, and the app writes no audio to disk.

### Phase 4 — Basic library, tags, crates, local save (3–4 weeks) → MVP complete
- [x] P4.1 **Library table:** *(Done: multi-select and a Tags column (early, with P4.4); BPM, Key, Energy, Rating, Colour, Plays, Last played, Liked and Comment columns; sorting (snapshot of the order for library views, client-side for the others), resizable and reorderable columns and a column picker (one global layout, device setting `track_table`); inline editing through `Command::SetTrackField` (click a cell of the focused row, or `F2`), see "Decisions made".)*
  - Columns: artwork, title, artist, BPM, key, energy, rating, colour, tags, genre, liked date, duration, play count
  - Sortable, resizable columns with a column picker
  - Reorder columns by dragging a header or in the column picker (added at the user's request)
  - Inline editing of title/artist overrides, BPM, key, energy, rating, colour, comment
  - Multi-select with shift/ctrl and keyboard navigation
- [x] P4.2 **Views in the sidebar:** All tracks, Likes, Feed, "Untagged", "Not heard yet", each SoundCloud playlist, your crates, and a **Tags** category showing the tag tree (view of a tag: tracks with that tag or any tag below it), with track counts (added at the user's request). Collapsible categories (Library, Tags, SoundCloud, playlists, Crates), entries sorted alphabetically inside each (tags in their own order). *(Done: All tracks, Likes, each SoundCloud playlist and the Feed (early, Phases 1–2); collapsible, sorted categories with the collapsed state saved per device; "Not heard yet" (library tracks with no recorded listen, with P3.7); "Untagged" (library tracks with no tag, with P4.4); the Tags category with a view per tag (a tree since P4.4.1); your crates as a folder tree (with P4.7).)*
  - [x] P4.2.1 List your crates under Crates *(done with P4.7)*
- [x] P4.3 **Search:** instant full-text search (FTS5) over title, artist, label, tags, and comments, plus simple filters: BPM range, key, energy, rating, and tags (match any / all). *(Done: the tag filter, opened by clicking the Tags column header (at the user's request); FTS5 search in the filter box (migration `0006_track_search.sql`, word-prefix matching, same rules in memory in `textSearch.ts`); BPM / key / energy / rating filters from a "Filters" button next to the filter box (`ValueFilterPopover.svelte`); all kept across views; see "Decisions made".)*
- [x] P4.4 **Tags:** *(Done: tag commands in `scdj-core` (`src/tags.rs`, `src/repo/tags.rs`), Tauri commands in `apps/desktop/src-tauri/src/tags.rs`; UI `TagPanel.svelte` (detail panel), `TagManager.svelte` (Settings → Tags), `tags.svelte.ts`; `1`–`9` + `c`/`Shift+c` (see "Decisions made"); hierarchical since P4.4.1.)*
  - Create, rename, recolour, merge, and delete tags (first tag categories and tags; a tag tree since P4.4.1)
  - Exclusive parents (e.g. *Set position* allows only one of opener/peak/closer)
  - Assign hotkeys: `1`–`9` toggle the children of the active parent tag, and a key switches parent. They sync through the change log (stored on the tags, see "Decisions made").
  - Tag panel with clickable chips; bulk tag/untag a selection
  - Tagging a track that's not in the library yet (a search result, a pasted link, the feed) adds it (moved from the Phase 2 search)
  - [x] P4.4.1 **Hierarchical tags replace tag categories and tags** (moved from P5.1, at the user's request; see "Decisions made"). *(Done: migration `0005_tag_tree.sql`, `MoveTag` / `SetTagChildrenExclusive` commands, subtree scopes, filter and counts; Tag panel as one indented tree of chips (at the user's request; parents toggle like any tag), track-table chips: one per top-level tag with every tagged descendant inside (`Techno › hardtech › (Industrial, Schranz), minimal`) and showing as many as fit, "+N" only when the column is too narrow (at the user's request), Settings → Tags tree with drag / "Move to…" to re-parent, sidebar tag tree, tree in the tag filter. Tagging mode (P4.5) isn't built yet and uses parents from the start.)*
- [ ] P4.5 **Tagging mode:** a focused full-screen view where the track plays, you press hotkeys to tag/rate/set energy (tag keys: `1`–`9` toggle the active parent's children, `c` cycles parents, as in the main view), and `Enter` moves to the next track (the queue is the current view, e.g. "Untagged").
- [x] P4.6 **Manual BPM/key:** prefill from SoundCloud's `bpm` when present; **tap tempo** while listening; key picker in Camelot and musical notation. Analysis replaces these with detected values in Phase 7, but your manual values win. *(Done: SoundCloud's BPM was already shown and prefilled (P4.1); key notation setting (device `key_notation`, Settings → Keys); `KeyPicker.svelte` (grid `KeyGrid.svelte`, shared with the key filter) as the Key cell editor and in the detail panel; tap tempo with `t` and a Tap button in the detail panel (`tapTempo.ts`, `app/tapping.svelte.ts`); see "Decisions made".)*
- [x] P4.7 **Crates (local playlists):** *(Done: nested folders and crates in the sidebar ("+", right-click menu, drag to move), crate views in your own order, add by context menu / drag onto a crate / `a` (last-used crate), reorder by drag or `Alt+↑/↓`, `Delete` removes, "In crates" in the detail panel; see "Decisions made".)*
  - Nested folders and crates
  - Add via drag-and-drop, a hotkey ("add to last-used crate"), or a context menu
  - Reorder tracks; a track can be in any number of crates
  - Show which crates a track is in, in the detail panel
  - Adding a track that's not in the library yet (search, link, feed) to a crate adds it to the library too (moved from the Phase 2 search)
- [x] P4.8 **Local save:** *(Done: WAL was already on; backups in `scdj-core/src/backup.rs` (startup + daily in the desktop app, pre-migration in `db.rs`); JSON export/import with merge in `scdj-core/src/export.rs` (`Command::ImportLibraryData`), Settings → Library data, and `scdj export` / `scdj restore` in the CLI (added at the user's request); Log view (`log_buffer.rs`, `LogDialog.svelte`, "View log" on error toasts); see "Decisions made".)*
  - Everything goes into the local SQLite database (WAL mode) in the app data folder, so changes are saved instantly with no "save" button
  - Automatic backups: a copy of the DB on startup and daily (keep the last 5 startup copies and one per day for the last 14 days with backups; changed from "keep the last 14" at the user's request), and always before a schema migration
  - **JSON export/import** of all your data (tags, crates, track metadata, play history), keyed by SoundCloud track ID, so it survives a reinstall or moves to another machine. You can put the export in a synced folder (Syncthing, Nextcloud) as a stopgap until the server exists.
  - **Log view** (moved from Phase 1): recent warnings and errors from the app's `tracing` log, e.g. a backup that failed or tracks a JSON import couldn't match; error toasts link to it.
- [ ] P4.9 **Stretch:** push a crate to SoundCloud as a playlist (needs signed-in mode), e.g. to listen to it on your phone before the mobile app exists.
- [x] P4.10 **Split the largest source files** when next working in them, so humans and agents can read the part they need: `apps/desktop/src-tauri/src/commands.rs` (~69 KB) into modules by area (playback, library, downloads, session, artwork/waveform …) and `packages/ui/src/App.svelte` (~78 KB) and `packages/ui/src/TrackTable.svelte` (~32 KB) into components. No behaviour change. *(Done: `commands.rs` → `src-tauri/src/commands/` (session, import, library, search, artwork, stream, playback, volume, settings, downloads); `App.svelte` 78 → 15 KB, state in stores under `packages/ui/src/app/` owned by a root `AppState`, plus `AppHeader`/`SearchTabs`; `TrackTable.svelte` 38 → 7 KB with `TrackTableHeader`, `TrackRow`, `TrackCell`, `TrackPlaceholderRow`.)*

**Exit criteria (MVP):**
- You can link your profile and see your whole like history, and stream any track from the keyboard.
- You can tag 100 tracks in under 10 minutes in tagging mode, and organize them into crates.
- After closing and reopening the app, everything is still there.
- A JSON export → delete the database → JSON import restores everything.

**→ Release v0.1 (MVP).** Start using it daily from here; your own experience drives Phase 5.

---

### Phase 5 — Advanced library and tagging (3–5 weeks) → v0.2
- P5.1 Hierarchical tags *(moved to P4.4.1)*
- [ ] P5.2 **Smart crates** with a visual rule builder that compiles to SQL; rules are saved as JSON. Rules can reference tags (a parent includes its children), metadata, play history, and dates (e.g. "liked in the last 30 days", "not played in 6 months"). Smart crates update live.
- [ ] P5.3 **Query language** in the search bar (`genre:techno bpm:128-134 key:8A energy:>6 -tag:used liked:<30d`), with autocomplete.
- [ ] P5.4 Harmonic helper: "compatible keys" filter (Camelot ±1, relative major/minor, +2 energy boost) relative to the playing track.
- [ ] P5.5 Duplicate finder (fuzzy artist/title + duration, e.g. the same track uploaded by the artist and by a label).
- [ ] P5.6 **Undo/redo** for all library edits, built on the command layer and `ChangeLog`.
- [~] P5.7 Saved column layouts per view; customizable hotkeys. *(Customizable hotkeys done early: Settings → Shortcuts, `packages/ui/src/keybindings.svelte.ts`.)*
  - [ ] P5.7.1 **Open:** saved column layouts per view
- [ ] P5.8 Suggested tags from SoundCloud `genre`/`tag_list`, accepted with one key.
- [ ] P5.9 **"More like this" from SoundCloud:** for any track, list SoundCloud's related tracks (`/tracks/{id}/related`) and its track station (`/stations/{station_id}/tracks`, a radio of similar tracks), with the same preview, tag, and add-to-crate actions as the feed. Already-liked or already-tagged tracks are marked. (Own tag-based recommendations stay in Phase 14.)

**Exit criteria:** smart crates replace most of your manual filtering, and undo works for every edit.

### Phase 6 — Audio acquisition: every like, lossless (2–3 weeks) → v0.3
- [ ] P6.1 Spike first: `MockAudioProvider` synthesizer that renders a 6-minute 128 BPM track in 8A to FLAC with Vorbis comments, in a few seconds.
- [~] P6.2 New tables: `TrackFile`, `AcquisitionJob`. *(`track_file` done early with stream saving: migration `0007_track_file.sql`, `Command::SetTrackFile`, "Local" badge.)*
  - [ ] P6.2.1 **Open:** `AcquisitionJob` (with the download queue, P6.9)
  - [ ] P6.2.2 **Open:** `track_file` stores this machine's absolute path through the change log; before Phase 9 sync, make the path device-local (or relative to the music folder) and match files by content hash
- [ ] P6.3 **Acquisition settings** (your choices are the defaults; other users can change them):
  - Policy: every like / only tagged or crated tracks / manual only
  - Format: FLAC (lossless) or a smaller lossy format for users with less disk space
  - Music folder location
- [ ] P6.4 **Local backup** (important in local-only mode, where there is no server copy): "Back up library" to a chosen folder or external drive. It copies the DB snapshot and, optionally, the audio, incrementally by content hash, can run on a schedule, and has a matching restore.
- [x] P6.5 `AudioProvider` trait plus a provider registry (ordered fallback list). *(Trait and `SoundCloudDownloadProvider` done early in Phase 0; `ProviderChain` (original → stream) done with stream saving; the other providers have their own items below.)*
- [ ] P6.6 **`MockAudioProvider`** (see §0): demo-folder lookup, then the synthesizer (FLAC output). It uses deterministic seeds per track (the same track always produces the same file and hash), genre-flavoured presets, and embedded ground-truth metadata for tests.
- [ ] P6.7 **Backfill:** queue the entire like history, newest first. Show overall progress ("1,240 / 3,812 fetched, ~2 h left").
- [ ] P6.8 **Live:** every new like detected by the re-sync is queued immediately at a higher priority than the backfill.
- [~] P6.9 **Download queue:** concurrency limit, priorities (manual > new like > backfill), retries with backoff, pause/resume, survives app restarts; a permanent-failure list with a retry button. *(Partly done with "Download all" (P6.16): a download lane in the in-memory job runner `scdj-core::jobs` (one at a time, ≥1 s between starts, manual before bulk, rate-limit pause shared by all downloads), retries with backoff.)*
  - [ ] P6.9.1 **Open:** saved jobs that survive restarts (`AcquisitionJob`, P6.2.1), the new-like/backfill priorities (P6.7, P6.8), pause/resume, a permanent-failure list with a retry button
- [ ] P6.10 **Lossless handling:** store FLAC as-is; losslessly convert WAV/AIFF input to FLAC; store lossy input as-is and flag it `lossy_source` (never upconvert). Verify every file by fully decoding it and checking the FLAC MD5 signature.
- [ ] P6.11 **Unlikes:** keep the file if the track is tagged or in a crate; otherwise mark it "unliked" and offer a cleanup view (never delete automatically).
- [ ] P6.12 **Storage planning:** about 45 MB per FLAC track (§6.4). Show a disk usage forecast before the backfill starts, let the music folder live on any drive, and pause the queue (instead of failing) when free space gets low.
- [ ] P6.13 **Post-processing:** write tags (Vorbis comments via `lofty`), embed artwork, apply a file naming template, compute the content hash, and deduplicate.
- [~] P6.14 Player: plays the local file once it exists, falls back to streaming otherwise. *(Done early with stream saving: `scdj_player::play_file` for MP3 and AAC `.m4a`, used by the desktop app and `scdj play`.)*
  - [ ] P6.14.1 **Open:** play local FLAC, WAV and AIFF files (originals): enable symphonia's `flac`, `wav`, `aiff` and `pcm` features; until then these tracks stream even when a file exists
- [x] P6.15 **Save non-DRM streams** (added at the user's request; see "Decisions made" and §0). *(Done: `SoundCloudStreamProvider` + `remux.rs` (plain `.m4a`) in `scdj-acquire`; download button for every playable track, "Get original" replaces a stream copy; in the list view the download button is always the rightmost action (at the user's request); CLI `scdj download` links the file in the library.)*
- [x] P6.16 **"Download all"** (added at the user's request): a header button downloads every saveable track of the current view (with its filters) after a confirmation popup with the counts, through the download queue (P6.9) so SoundCloud isn't flooded. *(Done: one backend batch job (`download_batch`), see "Decisions made".)*

**Exit criteria:** the full like history is fetched as FLAC in the background; new likes appear as local files within minutes; restarting mid-backfill loses nothing.

### Phase 7 — Analysis and track preparation (3–4 weeks) → v0.3
- [ ] P7.1 Spike first: build libKeyFinder and QM-DSP (or aubio) and call them from Rust (`cxx`/`bindgen`, or the existing `aubio-rs` crate). Linux only for now; vendor the sources and build them with the `cc`/`cmake` crates so the macOS/Windows builds in Phase 13 are easy.
- [ ] P7.2 New tables: `Analysis` (keyed by content hash), `Cue`.
- [ ] P7.3 Analysis runs automatically after each fetch (background, parallel, low priority):
  - BPM and beatgrid: QM-DSP or aubio beat tracking, plus a constant-tempo grid fit with a downbeat
  - Key: libKeyFinder
  - Waveforms: overview and detail, plus 3-band colour (replaces SoundCloud's waveform once the file is local; reused by the CDJ export later)
  - Loudness (EBU R128, `ebur128` crate) for optional gain normalization
- [ ] P7.4 Manual BPM/key values from the MVP win over detected ones; show both if they disagree.
- [ ] P7.5 Optional auto-cues: hot cue A at the first downbeat, memory cues at phrase changes (every 16/32 bars).
- [ ] P7.6 **Cue hints from SoundCloud comments:** comments are timestamped (`/tracks/{id}/comments`) and cluster at the moments listeners react to, typically drops and breakdowns. Show the comment density as a strip under the waveform (hover shows the comments), and offer the densest moments as suggested memory cues, snapped to the beatgrid. Fetched once per track and cached; respects the rate limit.
- [ ] P7.7 **Cue editor:** a zoomable waveform (canvas/WebGL in Svelte, data from Rust), hot cues A–H, memory cues, loops, beatgrid nudge/tap/half/double.

**Exit criteria:** on synthesized tracks the analysis gets BPM exactly right and the key right on ≥ 95%. On real tracks, compare against Mixxx with a small benchmark set.

### Phase 8 — Folder export (2–3 weeks) → v0.4
A simple, useful export that also builds the **generic export pipeline** that Phase 12 plugs into.

#### 8.1 Generic pipeline (built here, reused in Phase 12)
1. **Plan:** resolve the selected crates into a track set, then compute a *manifest* (files to copy, transcodes, playlist files, metadata writes). Tracks not fetched yet get bumped to top priority and the export waits for them.
2. **Pre-flight / dry run:** show what will be added, updated, and removed, the total size, free space at the destination, and format conversions.
3. **Transcode (per profile):** keep FLAC (default), or convert to AIFF/WAV (lossless, for players without FLAC support), or to MP3 320 (to fit a large crate on a small stick). Also optional sample-rate/bit-depth limits. Transcodes are cached by content hash + target format.
4. **Copy:** skip unchanged files by hash/size; write to temporary names and then rename them, so an interrupted export never leaves broken files.
5. **Write metadata and playlists** via the target's `ExportWriter`.
6. **Verify:** check file hashes and re-parse the playlists.
7. **Write the export record** (`.scdj/export.json` at the destination) so the next run is an **incremental sync**.

```rust
pub trait ExportWriter {
    fn target(&self) -> ExportTarget;
    fn capabilities(&self) -> WriterCapabilities;          // formats, path limits, cue support…
    fn plan(&self, set: &ExportSet, prev: Option<&ExportRecord>) -> Result<ExportPlan>;
    fn write(&self, plan: &ExportPlan, ctx: &mut ExportContext) -> Result<ExportRecord>;
}
```

#### 8.2 Folder writer
- [~] P8.1 **Destination:** any folder: local disk, network share, or a USB stick used as plain storage. *(Partly done early with P8.9: a folder picked for each export.)*
  - [ ] P8.1.1 **Open:** remembered destinations (with P8.8) and the generic pipeline of §8.1
- [ ] P8.2 **Layouts:** *pool + playlists* (files once in `Music/`, crates as `Playlists/*.m3u8`), *folder per crate* (mirrors the crate tree), or *tag folders* (from the children of a parent tag).
- [ ] P8.3 **Playlists:** M3U8 (UTF-8, `#EXTM3U`/`#EXTINF`, relative paths, crate order).
- [ ] P8.4 **Metadata in the exported files:** BPM, key (standard or Camelot), genre, rating, artwork; ScDJ tags → comment (`#dark #peaktime`) and/or grouping; energy and colour → custom fields.
- [ ] P8.5 **Naming:** templates (e.g. `{camelot} - {bpm} - {artist} - {title}`), with a "FAT-safe" option.
- [ ] P8.6 **Sidecar:** optional `scdj-library.json` with full metadata (tags, cues, grids).
- [ ] P8.7 **Stretch, rekordbox XML export:** `rekordbox.xml` with playlists, cues, and beatgrids, so rekordbox can make CDJ sticks before Phase 12.
- [ ] P8.8 **One-click re-sync** per remembered destination.
- [x] P8.9 **Export view to folder** (added at the user's request, done early): an "Export…" header button copies the current view's local files into a chosen folder, downloading missing tracks into the download folder first. *(Done: `export_tracks` job (`commands/export_folder.rs`), `copy_into_folder` in `scdj-acquire/src/file.rs`, `Exports` store; see "Decisions made".)*

**Exit criteria:** exporting 20 crates / 500 tracks gives files and playlists that open correctly in Mixxx and VLC on Linux (optionally also check VirtualDJ in a Windows VM); a re-export after editing 10 tracks only touches those 10 files.

### Phase 9 — Self-hosted sync server on the VPS (3–5 weeks)
Single-user by design, but on the public internet, so security is part of the phase (§5.3).
The server is **optional**: local-only stays the default and must keep working exactly as before (§2.4).
- [ ] P9.1 **Storage mode setting:** `SyncTarget` (`None` | `Server`) in settings and in onboarding; connecting uploads the local library, and disconnecting keeps everything local.
- [ ] P9.2 Mark server-only features in the UI (web frontend, 24/7 polling, cloud audio mirror) instead of hiding the fact that they need a server.
- [ ] P9.3 Local-only polling: optional system tray mode and autostart (Linux implementations in `scdj-platform`), so new likes are still picked up regularly without a server.
- [ ] P9.4 **VPS setup:** DNS for a subdomain (e.g. `scdj.yourdomain.tld`), SSH hardening, firewall, automatic updates, Docker; pick S3-compatible object storage, ideally at the same provider/region.
- [ ] P9.5 **Deployment:** Docker Compose in `deploy/`:
  - `caddy` with automatic Let's Encrypt HTTPS
  - `scdj-server` (axum + SQLite in WAL mode), on an internal network only
  - `litestream` replicating the SQLite DB continuously to object storage
  
  Config via environment variables / Docker secrets; health endpoint; structured logs. Optionally (with CI, Phase 15), a GitHub Actions workflow builds the image and deploys on tag.
- [ ] P9.6 **Auth and devices:**
  - One owner account (Argon2id password + optional passkey)
  - Pairing a new device with a code or QR code → revocable per-device token (hashed at rest)
  - Device list with "last seen" and revoke; no registration endpoint
- [ ] P9.7 **SoundCloud on the server:** the server runs the same `SoundCloudSource` client (with its own `client_id` discovery) and polls for new likes around the clock, so they get queued even when no laptop is on. In signed-in mode, the session token is stored encrypted on the server.
- [ ] P9.8 **Sync model (local-first):** the MVP's `ChangeLog` is pushed and pulled via `/sync?since=<cursor>`.
  - Hybrid logical clocks
  - Last-writer-wins per field; tags and crate membership as add-wins sets with tombstones; fractional indexing for crate order
  - Evaluate cr-sqlite or Automerge before building a custom implementation
  - Decide what applying `RecordPlay` (P3.7) does for a track this device doesn't have (e.g. another device's feed-only track): skip it or create a stub track. Today it's an error, which would fail the whole apply
- [ ] P9.9 **The server keeps a full copy of the library:** it applies every change to its own SQLite database, using the same `scdj-core` schema and command layer as the desktop app, so it isn't just a relay. The web frontend in Phase 10 needs this.
- [ ] P9.10 **Live updates:** the server notifies connected devices of new changes over SSE or WebSocket, so sync feels instant instead of waiting for the next poll.
- [ ] P9.11 **First sync** uploads your existing local library (the MVP data) without loss.
- [ ] P9.12 **Audio store:**
  - FLAC files in object storage, deduplicated by content hash
  - Devices upload and download through **short-lived presigned URLs**, so audio never passes through the VPS
  - New devices pull audio through a `ServerAudioProvider` instead of re-fetching
  - Per-device mirror policy: everything, or selected crates only
  - Resumable transfers, with a hash check after every download
- [ ] P9.13 **Backups:**
  - DB: Litestream (continuous) plus a nightly snapshot
  - Audio: bucket versioning or replication to a second location
  - Documented restore procedure, tested on a fresh VPS

**Exit criteria:** you can edit tags offline on two machines, reconnect, and get a correct merged result; a freshly paired laptop rebuilds the full library, audio included; a full restore onto a fresh VPS works. Property-based tests with randomized concurrent edits pass.

### Phase 10 — Web frontend (2–4 weeks)
**Full library management from any browser:** the same library as the desktop app, live-synced through your server.
It has **no** downloads, export, file handling, or audio analysis; those stay in the desktop app.

**Scope** (everything from Phases 4–5, plus viewing Phase 7 results):
- [ ] P10.1 Library table with all columns, sorting, column picker, inline editing, and multi-select
- [ ] P10.2 Search with the query language and filters (tags, BPM, key, energy, rating, dates)
- [ ] P10.3 Tags: hierarchy, colours, hotkeys, merge/rename/delete, bulk tag/untag
- [ ] P10.4 Crates: create, rename, nest, reorder, add/remove tracks, drag-and-drop; smart crates with the rule builder
- [ ] P10.5 Tagging mode (keyboard-driven, with preview playback)
- [ ] P10.6 Feed, play history, duplicates view
- [ ] P10.7 Track details: metadata, notes, crates the track is in, analysis results (BPM, key, waveform) shown read-only
- [ ] P10.8 Undo/redo (the same command layer as the desktop app)
- [ ] P10.9 Responsive layout, so it also works on a phone browser. This is a useful stopgap until the mobile app (Phase 14).

**Implementation:**
- [ ] P10.10 `apps/web`: a SvelteKit static SPA built from `packages/ui`, with the **HTTP implementation of `ScdjBackend`**. Caddy serves it on the same domain as the API (e.g. `scdj.yourdomain.tld/`, with the API under `/api`), so no CORS setup is needed.
- [ ] P10.11 **Server API:** axum routes that wrap the same `scdj-core` commands and queries the Tauri app uses (one route per command, JSON in and out, types generated for TypeScript). Edits made in the browser go through the command layer and `ChangeLog` like any other device's, so desktops receive them through normal sync.
- [ ] P10.12 **Live updates:** the web app subscribes to the server's SSE/WebSocket channel, so a tag added on the laptop shows up in the open browser tab immediately, and the other way round.
- [ ] P10.13 **Preview playback in the browser:**
  - Tracks already fetched: the FLAC file straight from object storage via a presigned URL in an `<audio>` element (FLAC plays in current Chrome, Firefox, and Safari)
  - Tracks not fetched yet: SoundCloud's official embeddable player (the widget, controlled through its JavaScript Widget API), which avoids proxying SoundCloud streams through your server
  - Hotkeys for skipping around, as on the desktop (within what the widget allows)
- [ ] P10.14 **Web login:** owner password + passkey (WebAuthn), session in an `HttpOnly`, `Secure`, `SameSite=Strict` cookie, CSRF protection on all mutating requests, a strict Content-Security-Policy, and a "sign out everywhere" button. Each browser session appears in the device list and can be revoked.
- [ ] P10.15 **Performance:** the server pages and filters large result sets (the table asks for rows by range), so 50k-track libraries stay fast over the network.

**Exit criteria:** from a browser on another computer (or your phone), you can do everything in the library that the desktop app can (search, tag, build and reorder crates, edit smart crates, preview tracks), and every change shows up on the desktop within seconds, and the other way round.

> **Parallel option:** Phase 10 only needs the server API and live updates from Phase 9. You can also move it earlier: build a minimal Phase 9 (server + library copy + sync, without the audio store) right after v0.2, and then develop the web frontend alongside Phases 6–8.

### Phase 11 — v1.0 release, Linux (1–2 weeks)
The release is for **other people too**: the desktop app has to work for someone who has never heard of servers. It's **Linux only**; macOS and Windows follow in Phase 13.
- [ ] P11.1 **Linux packaging:**
  - AUR `PKGBUILD` (your CachyOS machine; `-bin` package built from the release artifacts, plus a `-git` package)
  - AppImage for other distributions
  - Both install `apps/desktop/linux/scdj-desktop.desktop` and the hicolor icons (as `pnpm install-desktop` does for development)
  - Runtime dependencies include `gst-plugins-good` (the AppImage bundles it): without it, the login window's captcha crashes WebKitGTK (§6.6)
  - Flatpak/Flathub optional, later (sandboxing needs extra permissions for the keychain, the music folder, removable drives, and MPRIS)
- [ ] P11.2 Server release: the Docker image includes the web frontend; one `docker compose up` deploys both.
- [ ] P11.3 Auto-update via Tauri's updater pointing at GitHub Releases (signed update manifests).
- [ ] P11.4 **Onboarding with a mode choice:**
  - *Local-only (recommended for most people):* link your SoundCloud profile → choose music folder, acquisition policy, and format → disk usage forecast → first-tagging walkthrough
  - *Connect to my server:* server URL + pairing → same steps, with the library synced
- [ ] P11.5 **Privacy:** no telemetry by default; crash reports only opt-in; the app talks only to SoundCloud and (if configured) your own server. Say this clearly in the README.
- [ ] P11.6 Settings for other users' needs: language-neutral formatting (dates, numbers), keyboard layouts (hotkeys work on AZERTY/QWERTZ), accessible contrast in the dark theme.
- [ ] P11.7 **Demo mode:** a bundled sample library (recorded API responses, synthesized tracks, pre-made tags/crates/cues) so the app can be shown, and contributors can develop, without a SoundCloud account or server.
- [ ] P11.8 Docs: README with screenshots, a **getting-started guide for local-only users**, a self-hosting guide (VPS + domain + object storage), and an architecture overview for contributors. Contribution notes (`CONTRIBUTING.md`, moved from Phase 0) for when the repo is opened.

**Exit criteria:** you use ScDJ as your main library, on the desktop and in the browser, and prepare gigs with it; and a friend on Linux without a server can install the app, set it up in local-only mode in a few minutes without help, and use it.

---

### Phase 12 — DJ software integration: collection import + USB export (8–12 weeks) → v1.x
Importing and exporting the same formats at the same time pays off: the readers built for import are exactly the
validators the exporters need (write → read back → compare), and import → export round-trips make good tests.
Order: **VirtualDJ first** (simple XML), then **Pioneer legacy**, then **OneLibrary**.

#### 12.0 Preparation
- [ ] P12.1 Collect **reference fixtures**: export a few playlists to USB with real rekordbox (legacy and Device Library Plus/OneLibrary) and with VirtualDJ (on a Windows/macOS machine). Also save a rekordbox XML and a VirtualDJ `database.xml` from a real collection. Commit these to `fixtures/`.
- [ ] P12.2 Study the prior art: Deep Symmetry's *rekordbox export analysis* and **crate-digger** (Kaitai Struct `rekordbox_pdb.ksy` / `rekordbox_anlz.ksy`), **rekordcrate** (Rust), **pyrekordbox** (documents `master.db`), Mixxx's rekordbox code, and beat-link. The GPL license lets you reuse code from GPL-compatible projects directly.
- [ ] P12.3 Spike: minimal `export.pdb` (1 playlist, 3 tracks) → check it in rekordbox's Devices view **and on a real CDJ** before building the full writer.

#### 12.1 Collection import
- [ ] P12.4 **Local music folders:** scan, read tags (`lofty`), hash, watch for changes (`notify`); imported files go to the server's audio store like fetched ones.
- [ ] P12.5 **Matching:** link imported files to existing SoundCloud tracks (normalized artist/title, remix-name parsing, duration ±2 s; low-confidence matches go to a review queue). Unmatched files become local-only tracks.
- [ ] P12.6 **rekordbox:** XML import (tracks, playlists, cues, beatgrids, colours, ratings), plus optional `master.db` import (SQLCipher-encrypted; for My Tags and data the XML lacks).
- [ ] P12.7 **VirtualDJ:** `database.xml` (POIs, scan data, comments, user fields) plus `.vdjfolder`/`.m3u` playlists.
- [ ] P12.8 **USB sticks:** read `export.pdb`/ANLZ from existing rekordbox sticks.
- [ ] P12.9 **Merge rules:** imported cues/grids vs. ScDJ analysis (prefer imported for manually prepared tracks); imported playlists become crates; genres/comments/My Tags can be mapped to ScDJ tags in a mapping dialog.
- [ ] P12.10 Dry-run preview and a single undo for the whole import.

#### 12.2 Device handling
- [ ] P12.11 Detect removable drives (in `scdj-platform`), filesystem (FAT32/exFAT/HFS+), free space, partition scheme, and cluster size; warn when the target needs a different format.
- [ ] P12.12 **Format (explicit confirmation):** MBR + FAT32 or exFAT, with a volume label. On Linux, use `udisks2` over D-Bus, which asks for authorization through polkit; macOS and Windows follow in Phase 13. Use a big red confirmation with a device fingerprint check.
- [ ] P12.13 Per-model capability table (FLAC only on newer players such as CDJ-2000NXS2 and CDJ-3000; older players get AIFF), feeding the transcode step.
- [ ] P12.14 Safe eject; "Sync USB" remembers the profile and crates per stick (recognized by its fingerprint).

#### 12.3 VirtualDJ writer
- [ ] P12.15 Write `<drive>/VirtualDJ/database.xml` with **drive-relative paths**. VirtualDJ keeps a separate database on each external drive.
- [ ] P12.16 Map fields into `<Song>`: `<Tags>`, `<Infos>`, `<Scan>`, `<Poi>` (cues, loops, beatgrid anchor), `<Comment>`.
- [ ] P12.17 Write crates as `.vdjfolder` (and/or `.m3u`); smart crates become *filter folders* where the rules can be translated.
- [ ] P12.18 Tag mapping: tags → Comment / User1 / User2 / Grouping fields, plus auto-generated per-tag lists.

#### 12.4 Pioneer legacy writer (`PIONEER/rekordbox/export.pdb` + `PIONEER/USBANLZ/…`)
- [ ] P12.19 `scdj-pdb`: page-based DeviceSQL writer covering the tables for tracks, artists, albums, genres, keys, labels, colors, artwork, playlist tree, playlist entries, and history. Get the page layout, row index/heap structure, and string encodings exactly right, using the fixtures as golden files.
- [ ] P12.20 `scdj-anlz`: write `.DAT` (PPTH, PQTZ beatgrid, PWAV/PWV2, PCOB cues, PVBR), `.EXT` (PWV3/PWV4/PWV5 colour waveforms, PCO2 extended cues), and `.2EX` (3-band waveforms for CDJ-3000).
- [ ] P12.21 Artwork thumbnails under `PIONEER/Artwork/`.
- [ ] P12.22 Tag mapping: tags → **playlist folders** (e.g. `Tags/Mood/Dark`), **Genre**/**Comment**, **colour**, **rating**; configurable per export profile.

#### 12.5 OneLibrary / Device Library Plus writer (`exportLibrary.db`)
- [ ] P12.23 Find out which players require or prefer it (CDJ-3000X / OPUS-QUAD / XDJ-AZ, plus CDJ-3000 firmware support). Write **both** formats on the same stick by default, the way rekordbox does.
- [ ] P12.24 SQLCipher-encrypted SQLite writer (`rusqlite` with `bundled-sqlcipher`), schema mapped from fixtures. Supports **My Tag**, so ScDJ tags map to real tags here.
- [ ] P12.25 Versioned writer; watch for format changes.

#### 12.6 Testing
- [ ] P12.26 Round-trips: import fixture → export → re-import → compare (cues, grids, playlists, tags must survive).
- [ ] P12.27 Hardware test matrix: CDJ-2000NXS2, CDJ-3000, XDJ-1000MK2, XDJ-RX3/XZ, older CDJ-900/2000 if possible; VirtualDJ on Windows or macOS.

**Exit criteria:** a real rekordbox or VirtualDJ collection imports with cues and playlists intact; a 500-track, 20-playlist export loads and plays on at least two CDJ models and VirtualDJ, with correct beatgrids, cues, colour waveforms, and playlists; incremental re-export of 10 changed tracks takes seconds.

### Phase 13 — macOS and Windows (3–5 weeks) → v1.x
Most DJs use macOS or Windows, so this phase is what makes the app distributable to them. Because of the
platform rules in §6.6, this should be mostly packaging and testing, not porting.
- [ ] P13.1 **CI** (if set up by then, see Phase 15): add macOS (Apple Silicon + Intel, or universal) and Windows runners; run the full test suite on both.
- [ ] P13.2 **Platform-specific parts to implement and test:**
  - Analysis C/C++ libraries (libKeyFinder, QM-DSP/aubio) build with MSVC and Apple Clang
  - Keychain backends (macOS Keychain, Windows Credential Manager) through the `keyring` crate
  - Media controls (macOS Now Playing, Windows SMTC) through `souvlaki`
  - Removable drive detection and formatting: `diskutil` (macOS) and PowerShell `Format-Volume` / Windows Storage APIs (Windows), with the same safety checks as on Linux
  - Paths and filenames (Windows path length limits, reserved names, case-insensitive filesystems on macOS)
  - System tray and autostart on both platforms
  - Webview differences: WKWebView (Safari engine) and WebView2 (Chromium); run the Playwright UI tests on both
- [ ] P13.3 **Signing and distribution:**
  - macOS: signed and **notarized** `.dmg` (needs an Apple developer account); without it, macOS blocks the app for other users
  - Windows: signed MSI/NSIS installer. Signing avoids SmartScreen warnings; free options for open-source projects exist (e.g. SignPath), or use Azure Trusted Signing.
  - Auto-update channels for both
- [ ] P13.4 Get testers on each OS (ideally DJs who use VirtualDJ/rekordbox on those systems).

**Exit criteria:** signed builds install cleanly on current macOS and Windows; the full feature set (local-only and connected modes, playback, downloads, analysis, folder and USB export) passes the same checklist as on Linux.

### Phase 14 — Mobile app (6–10 weeks) → v2.0
- [ ] P14.1 Tauri 2 mobile, reusing the Svelte UI (with mobile layouts) and `scdj-core`. Re-check Tauri mobile's maturity first; Flutter is the fallback.
- [ ] P14.2 Scope: browse the library, streaming playback, **tagging mode** (work through the like backlog during commutes), build crates, the feed.
- [ ] P14.3 **Works standalone (local-only) like the desktop:** its own SQLite library, SoundCloud integration directly from the phone (`client_id` discovery on the device), streaming, tags and crates, and local backups. A phone-only user never needs a desktop or a server.
- [ ] P14.4 **Three ways to share a library between phone and desktop:**
  - *Server:* full sync through the self-hosted server (as on desktop)
  - *Local network, no server:* pair the phone with the desktop by QR code; when both are on the same Wi-Fi, they sync directly. The desktop runs the same sync endpoint as the server, on the LAN only, with an encrypted, paired connection (e.g. TLS with pinned keys exchanged via the QR code). This also works desktop ↔ desktop.
  - *None:* fully separate libraries, with JSON export/import to move data
- [ ] P14.5 **Offline audio:** download selected crates' audio (from your server, from the paired desktop over LAN, or fetched on the phone itself); optional small "listening copies" (Opus/AAC) because FLAC fills a phone fast.
- [ ] P14.6 Mobile-first UX: swipe-to-tag, one-hand tagging mode, offline queue.
- [ ] P14.7 **Export from the phone:** folder export first; DJ USB export via Android USB-OTG + Storage Access Framework (reusing the Phase 12 writers). iOS needs a spike first.
- [ ] P14.8 Distribution: Android APK via GitHub Releases and F-Droid first. App stores (Google Play, Apple App Store) are uncertain, because their review may reject an app built on an undocumented third-party API; check the current guidelines before investing in a store release. iOS also needs an Apple developer account, so start with Android.

### Phase 15 — Future
- Engine DJ export, Traktor NML, Serato crates
- Set builder with a transition planner and harmonic/energy curve visualization
- Recommendations from your own tags ("more like this")
- Shared crates with other DJs on the same server (b2b prep)
- Browser extension: "add to ScDJ" button on soundcloud.com pages
- Cue and beatgrid editing in the web frontend
- **Optional: CI** (GitHub Actions on Linux; the repo is private for now, where Actions minutes are limited). One workflow on every push and pull request, with four parallel jobs:
  1. *Rust:* installs the system libraries (WebKitGTK 4.1, ALSA), `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (offline: mock servers, recorded responses, synthetic audio; never contacts SoundCloud), then `git diff --exit-code packages/types` to catch uncommitted regenerated TypeScript types; build cache via `Swatinem/rust-cache`.
  2. *Frontend:* `pnpm install --frozen-lockfile` (keeps pnpm's supply-chain checks), `pnpm check`, `pnpm lint`, `pnpm format:check`.
  3. *Desktop build:* `pnpm build` (`tauri build --no-bundle`).
  4. *Dependency audit:* `cargo deny` (security advisories plus a license check against GPL-3.0 compatibility, configured in `deny.toml`) and `pnpm audit`.
  - Possible additions: an app smoke test on Xvfb (§6.6) once the UI settles; monthly Dependabot PRs for Cargo, pnpm, and the workflow actions; release builds on tags (Phase 11); macOS/Windows runners (Phase 13).
  - Left out on purpose: tests against the real SoundCloud API (flaky, rate limits, automated traffic to an undocumented API).

---

## 5. Cross-cutting concerns

### 5.1 Testing strategy
- **MVP:**
  - Unit tests in every crate
  - API client tests against **recorded SoundCloud responses** (no network in CI)
  - Manual checks against the live API may use the owner's own SoundCloud account, `suske-313207356` (https://soundcloud.com/suske-313207356); automated tests stay offline
  - Player tests with local HLS fixtures (a generated test tone served from a local HTTP server)
  - Command-layer tests: every command writes both data and `ChangeLog`
  - JSON export/import round-trip test
  - Vitest + Testing Library for Svelte components; a few Playwright flows via `tauri-driver`
- **Later phases:**
  - Ground-truth analysis tests with the synthesizer (Phase 7)
  - Golden-file export tests, read the written tags back with `mutagen` in CI, bit-exact FLAC → AIFF checks (Phase 8)
  - Server in Docker with MinIO in CI; two simulated clients make random concurrent edits and must converge (Phase 9)
  - Web frontend: Playwright tests against the dockerized server (login, tag, crate edits, live update to a second client); shared `packages/ui` components are tested once and run in both apps (Phase 10)
  - Import/export round-trips, fuzzing of all binary/XML parsers, external parsers (crate-digger/pyrekordbox) in CI, and hardware checklists (Phase 12)
- **Property-based tests** (`proptest`) for the search/filter engine, crate ordering, smart-crate rules, the download queue, and sync conflict resolution.
- **Both storage modes in the test suite:** the full desktop test suite runs in local-only mode (no server reachable), plus mode-switching tests (local → server → local without data loss).
- **Performance budgets:** 50k-track library loads in under 1 s, search returns in under 50 ms, playback starts in about 1 s.

### 5.2 Licensing (GPL-3.0-or-later)
- GPL-3.0-or-later for the app and server (AGPL-3.0 for the server is an option; for personal use it makes no difference).
- Compatible dependencies: libKeyFinder (GPL-3), aubio (GPL-3), QM-DSP (GPL-2+), Mixxx code (GPL-2+), essentia (AGPL-3: compatible, but the combined work then carries AGPL terms), ffmpeg (GPL builds are fine).
- Never commit session tokens or server secrets.
- The public web API is undocumented, and using it this way is most likely against SoundCloud's terms of use. Keep attribution (artist names, links back to SoundCloud) in the UI and keep request volume low.
- **Distributing the app raises this risk** compared to personal use. Many users scraping the same `client_id` is more visible, and SoundCloud could ask for the repo or releases to be taken down (as happened to youtube-dl in 2020). Ways to reduce it:
  - Each install discovers its own `client_id` and throttles itself; nothing about SoundCloud is hard-coded or proxied centrally
  - Keep the official-API backend option open (§6.1)
  - Make sure the `AudioProvider`s included in public builds only use sources users are allowed to download (§0)
- Phase 12: Pioneer formats are reverse-engineered. Interoperability work is common (Mixxx, crate-digger, rekordcrate), but avoid using AlphaTheta trademarks in a way that implies endorsement.

### 5.3 Security and privacy
- **MVP:** the optional SoundCloud session token gives full access to your account, so it goes in the OS keychain (without one: an owner-only file and a visible warning, §6.6), is never logged or included in JSON exports, and is only ever sent to `*.soundcloud.com`. The player never writes audio to disk.
- **VPS (Phase 9):**
  - SSH with keys only; firewall allows only SSH, 80, and 443
  - Automatic security updates; containers run as non-root; the server is reachable only through Caddy
- **Server application:**
  - HTTPS only with HSTS
  - Argon2id passwords; rate limiting and lockout on login and pairing
  - Hashed per-device tokens
  - Request size limits; strict CORS
  - No registration endpoint
  - `cargo-audit` (run locally; in CI once it's set up)
- **Web frontend (Phase 10):**
  - Session cookies (`HttpOnly`, `Secure`, `SameSite=Strict`) with idle and absolute timeouts
  - CSRF tokens on mutating requests; strict Content-Security-Policy (only your domain plus the SoundCloud widget)
  - Passkey login recommended; every browser session shows up in the device list and can be revoked
  - The web API exposes library operations only, with no file system, export, or admin shell features
- **Object storage:** private bucket; access only through short-lived presigned URLs; separate credentials for the server and Litestream.
- **Exports** only write inside the chosen destination and only clean up files listed in their own export record.
- **Formatting (Phase 12)** must verify the target is removable and match the fingerprint the user selected, so the app can never format a system disk.
- **Local-only mode** opens no ports and talks only to SoundCloud.
- **LAN device sync (Phase 14)** is off by default. Pairing works only by QR code; the connection is encrypted with keys exchanged during pairing; it only listens while sync is enabled; and paired devices can be revoked.

### 5.4 UX principles for DJs
- Keyboard-first everywhere, with configurable hotkeys. Previewing and tagging must work without touching the mouse.
- Never lose prep work: instant local save, automatic backups, JSON export; later undo and sync.
- Show status per track at a glance: `new` · `heard` · `tagged` · in crates · later `fetched` · `analyzed` · `prepared` · `exported`.
- Dark theme by default (booths are dark), high-density tables, and resizable columns.

---

## 6. Technical reference notes

### 6.1 SoundCloud public web API (`api-v2.soundcloud.com`)
This is the undocumented API the soundcloud.com web app uses. Everything below reflects how it has worked so far;
verify the details in the Phase 0 spikes, and use yt-dlp's extractor as the living reference when something changes.

- **`client_id`:** not registered; it's embedded in SoundCloud's own JavaScript bundles (`https://a-v2.sndcdn.com/assets/*.js`), as `client_id:"<32 chars>"`. Scrape it, cache it, and re-scrape on 401/403. SoundCloud rotates it from time to time.
- **Requests:** add `client_id=<id>` as a query parameter to every call; send a normal browser `User-Agent`; signed-in calls add `Authorization: OAuth <token>`.
- **Pagination:** responses have `collection` and `next_href`. Follow `next_href` (adding `client_id` again) until it's null; use `limit` up to ~200 where accepted.
- **Pages are filtered after paging (verified in Phase 0):** unavailable items (deleted or private tracks) are removed from each page, so `limit=200` may return 146 items, a page can even be empty while `next_href` continues, and the totals in a profile (`likes_count`, `playlist_likes_count`) are higher than what the API actually returns. Always follow `next_href`, never stop on a short or empty page.
- **Liked items:** `/users/{id}/track_likes` returns only tracks; `/users/{id}/likes` mixes tracks and playlists (each item has either `track` or `playlist`), so liked playlists come from there.
- **Playlist stubs (verified):** playlists include full objects only for their first ~5 tracks; the rest are stubs with just `id`, `kind`, `policy`, `monetization_model`, to be loaded with `/tracks?ids=` (max 50 per request). Liked playlists come without any tracks and need `/playlists/{id}` first.
- **Errors:** an invalid or rotated `client_id` gives HTTP 401.
- **Rate limit:** about **600 requests per 10 minutes** (the figure yt-dlp reports); going over gives HTTP 429. The client uses a token bucket of 30 requests, then 0.8/s (at most 510 per 10 minutes). (`crates/scdj-soundcloud/src/rate_limit.rs`)
- **Bot protection (DataDome):** under heavy use SoundCloud answers HTTP 403 with an `x-datadome: protected` header, seen especially on paged endpoints (yt-dlp issue #15660). That 403 is not a `client_id` problem, so the client reports `Error::BotProtection` instead of re-discovering the `client_id`. yt-dlp works around it by impersonating Chrome's TLS fingerprint; ScDJ doesn't so far.
- **Private links:** private tracks and playlists carry a `secret_token`. Stream requests and `/playlists/{id}` need `secret_token=…`, and `/tracks?ids=` needs `playlistId` + `playlistSecretToken` to return a private playlist's tracks.
- **Previews:** besides `snipped: true`, preview streams show `/preview/` in the transcoding URL or `/playlist/0/30/` / `/preview/0/30/` in the stream URL.
- **Feed and followed accounts (verified Oct 2026, used by the feed):** `/stream` (signed in) lists items newest first, each with `type` (`track`, `track-repost`, `playlist`, `playlist-repost`), `created_at` (when posted or reposted), `user` (who did it), and `track` or `playlist`; cursor paging via `next_href`. Playlists in the feed are often single-track release wrappers that come with their tracks in full. `/users/{id}/tracks` is ordered by `display_date` (the publish date, which matches the feed's `created_at`; `created_at` is the upload time, earlier for scheduled releases) and is filtered after paging too: an account with hidden uploads can return page after empty page, so the feed reads at most 3 pages per account. `/users/{id}/followings` returns plain user objects.
- **More endpoints (from yt-dlp, not yet used or verified here):**

  | Purpose | Endpoint |
  |---|---|
  | A user's posts and reposts | `/stream/users/{id}` |
  | A user's reposts | `/stream/users/{id}/reposts` |
  | Albums / spotlight of a user | `/users/{id}/albums`, `/users/{id}/spotlight` |
  | Related tracks ("recommended") | `/tracks/{id}/related` |
  | Albums / playlists containing a track | `/tracks/{id}/albums`, `/tracks/{id}/playlists_without_albums` |
  | Track station (radio of similar tracks) | `/stations/{station_id}/tracks` |
  | Timestamped comments | `/tracks/{id}/comments?sort=…&threaded=1` |
  | Original file, if the uploader allows downloads | `/tracks/{id}/download` → `redirectUri` (only when `downloadable` and `has_downloads_left`; 401 = needs login, 403 = not for this client) |
  | Artwork sizes | replace `-large.jpg` in `artwork_url` with `-t500x500.jpg`, or `-original.<ext>` (extension varies) |
- **Tag lists:** `tag_list` is space-separated with multi-word tags in quotes (`"deep house" techno`); split with the regex `"([^"]+)"|([^ ]+)`.
- **Useful endpoints** (all relative to `https://api-v2.soundcloud.com`):

  | Purpose | Endpoint | Needs token |
  |---|---|---|
  | Resolve any soundcloud.com URL | `/resolve?url=<url>` | No |
  | Track details (batch) | `/tracks?ids=1,2,3` | No |
  | A user's liked tracks | `/users/{id}/track_likes` | No (if public) |
  | A user's playlists | `/users/{id}/playlists_without_albums`, `/users/{id}/playlists` | No (public ones) |
  | Playlist (track stubs need hydration) | `/playlists/{id}` | No (public ones) |
  | Followings | `/users/{id}/followings` | No |
  | A user's uploads | `/users/{id}/tracks` | No |
  | Search | `/search/tracks`, `/search/users`, `/search/playlists` (`q=`) | No |
  | Your own account | `/me` | Yes |
  | Your feed | `/stream` | Yes |
- **Streaming:** each track has `media.transcodings[]`, each with `url`, `format.protocol` (`hls` / `progressive`), `format.mime_type`, and `quality`. Requesting a transcoding's `url` (+ `client_id`, + `track_authorization` from the track) returns JSON with the real, short-lived stream URL (an HLS playlist or file).
- **Stream formats (verified in Phase 0, Oct 2026):**

  | Preset | Protocol | Content |
  |---|---|---|
  | `aac_160k`, `aac_96k` (some tracks also `aac_256k`) | `hls` | Fragmented MP4: `#EXT-X-MAP` `init.mp4` + ~10 s `dataNNN.m4s` segments, AAC-LC 44.1 kHz stereo |
  | `mp3_*` (128 kbps) | `progressive` | One MP3 file |
  | `mp3_*` | `hls` | Plain `.mp3` segments (2–10 s) |
  | `abr_sq` | `hls` | Adaptive master playlist (`audio/mpegurl`); 404 on older tracks; not used |
  | `aac_*`, `abr_sq` | `cbc-encrypted-hls`, `ctr-encrypted-hls` | **DRM-protected**; never used |

  No Opus streams anymore. Preference: AAC HLS (highest bitrate) → MP3 progressive → MP3 HLS.
- **Stream URLs** are signed CDN URLs with an `expires` parameter about **2 hours** ahead; resolve them again when they expire.
- **DRM-only tracks:** about 11% of popular tracks (7 of 61 in a sample of techno/house/DnB search results) offer AAC only DRM-protected, and their listed plain MP3 streams answer 404, so they can't be streamed. ScDJ never gets around DRM: such tracks can be listed, tagged, and put in crates, but show a "DRM" badge. The pattern (AAC only as `*-encrypted-hls`, no plain AAC) predicts it from the track metadata alone: all 7 tracks with it were DRM-only, and none without it were (`stream::likely_drm_only`; confirmed on play by `Error::NoPlayableStream { encrypted_only: true }`). Signed-in accounts see more formats: `hq` ones (`aac_256k` encrypted, a plain `aac_1_0`, `abr_hq`; the Go+ tier). On DRM-only tracks the plain `aac_1_0` answers 404 too, so the check ignores `hq` formats.
- **Decoding note:** symphonia's MP4 demuxer seeks to the end of a *seekable* source while probing, which waits for the whole download; the player therefore hands it an *unseekable* in-memory reader, so playback starts with the first segment.
- **Availability:** `policy` (`ALLOW`, `MONETIZE`, `SNIP` = 30-second preview, `BLOCK`), `streamable`, and `monetization_model`.
- **Important track fields:** `id`, `title`, `user`, `permalink_url`, `artwork_url`, `waveform_url`, `duration` / `full_duration`, `genre`, `tag_list`, `label_name`, `release_date`, `publisher_metadata` (often has artist, ISRC, label), `created_at`.
- **Later, official API:** if you ever get an official app, add it as a second `SoundCloudSource` backend. Track and user IDs are the same, so your library data carries over unchanged.

### 6.2 Folder export: example layout ("pool + playlists")
```
<destination>/
  Music/
    Artist A - Track One.flac
    Artist B - Track Two (Artist C Remix).flac     # or .aiff with an AIFF profile
  Playlists/
    Friday gig.m3u8
    Techno/Peak time.m3u8          # nested crates → subfolders
    Tags/Mood/Dark.m3u8            # optional auto-generated tag playlists
  scdj-library.json                # optional full-metadata sidecar
  rekordbox.xml                    # optional (stretch)
  .scdj/export.json                # export record for incremental sync
```

### 6.3 Analysis choices (GPL allowed)
| Task | Choice | Notes |
|---|---|---|
| Decode | symphonia | Pure Rust, FLAC/AIFF/WAV/MP3/AAC; ffmpeg sidecar as fallback |
| BPM / beatgrid | QM-DSP tempo/beat tracker (via FFI) or `aubio-rs` | What Mixxx uses; fit a constant grid on top |
| Key | libKeyFinder (C++, via `cxx`) | Used by Mixxx; good accuracy on electronic music |
| Loudness | `ebur128` crate | EBU R128 |
| Waveforms | Custom (band-split RMS/peak per frame) | Same data feeds the UI and the later CDJ ANLZ export |

### 6.4 Storage sizing (lossless, from Phase 6)
| Library | FLAC (≈ 45 MB/track) | AIFF/WAV (≈ 70 MB/track) |
|---|---|---|
| 1,000 likes | ≈ 45 GB | ≈ 70 GB |
| 3,000 likes | ≈ 135 GB | ≈ 210 GB |
| 10,000 likes | ≈ 450 GB | ≈ 700 GB |

The MVP stores no audio: the database plus the artwork cache stays well under 1 GB even for large libraries.

### 6.5 Pioneer USB layout (reference for Phase 12)
```
/PIONEER/rekordbox/export.pdb          # main DeviceSQL database
/PIONEER/rekordbox/exportExt.pdb       # extended data (newer rekordbox; investigate)
/PIONEER/rekordbox/exportLibrary.db    # Device Library Plus / OneLibrary (newer players)
/PIONEER/USBANLZ/Pxxx/xxxxxxxx/ANLZ0000.DAT|.EXT|.2EX
/PIONEER/Artwork/…
/Contents/<Artist>/<Album>/<file>       # audio (location is free; path stored in DB + PPTH)
```
Filesystems: FAT32 is the safest choice for all players; exFAT works on newer players (CDJ-3000, recent XDJ). Use MBR partitioning.

### 6.6 Linux platform notes (until Phase 13)

**Development setup (Arch/CachyOS):** `scripts/install-deps.sh` installs everything below that's needed today (`sudo pacman -S --needed …`; on other systems it prints the package list). Add new system dependencies there too, together with the feature that needs them (the tray package with the tray, the analysis libraries in Phase 7). Then `scripts/build.sh [cli|desktop|all]` builds the release binaries (`target/release/scdj`, `target/release/scdj-desktop`).
- Tauri's Linux dependencies: `webkit2gtk-4.1`, `gtk3`, `libsoup3`, `librsvg`, `openssl`, `base-devel`, plus `libayatana-appindicator` for the system tray
- Audio: `cpal` uses ALSA's default device, which reaches PipeWire through `pipewire-alsa` (standard on CachyOS); `alsa-lib` headers are needed to build. The OS picks the output ("Decisions made")
- `gst-plugins-good`, for the login window: WebKitGTK plays page audio through GStreamer's `autoaudiosink` (in this package) and, without it, aborts the page's process as soon as a page loads audio. SoundCloud's bot check (DataDome captcha) preloads an audio challenge, so the login window froze on "Verification Required" with no captcha (§11)
- Only if the webview playback fallback is used: `gst-libav` for AAC in WebKitGTK
- Analysis libraries (Phase 7): `cmake`, a C++ compiler, `fftw` (or vendored sources)

**Desktop integration:**
| Feature | Linux implementation |
|---|---|
| Secrets (session token) | Secret Service via `keyring` (GNOME Keyring or KWallet); if no Secret Service is running, fall back to a file only the user can read (0600) with a clear warning (printed by `scdj login`; shown after login and in the app's Settings). Not encrypted: without a keychain the key would have to sit next to the file, and Firefox keeps the same cookie unencrypted anyway. A token in the file moves into the keychain the next time the CLI or app starts with one available |
| Media keys / now playing | MPRIS via `souvlaki` (pure-Rust zbus backend, no `libdbus`); skipped with a warning when there's no session bus or another ScDJ already owns `org.mpris.MediaPlayer2.scdj` |
| System tray | StatusNotifierItem / AppIndicator (Tauri tray); some Wayland desktops (e.g. GNOME without an extension) hide tray icons, so the tray stays optional |
| Autostart | XDG autostart `.desktop` file |
| Launcher entry + icon | `apps/desktop/linux/scdj-desktop.desktop` (`StartupWMClass=scdj-desktop`, which is also the Wayland app id, so the dock shows the donut icon). For development, `pnpm install-desktop` installs it and the icons into `~/.local/share` pointing at `target/release/scdj-desktop` (`--uninstall` removes them); packaging (Phase 11) reuses the same file |
| Removable drives / formatting | `udisks2` over D-Bus (`zbus`), authorization via polkit |
| File watching | inotify via `notify` |
| Paths | XDG directories via the `directories` crate (`~/.local/share/scdj`, `~/.config/scdj`) |

**UI checks without touching the desktop:** with `xorg-server-xvfb` installed, run the app on a virtual display (`Xvfb :99`, then `DISPLAY=:99 GDK_BACKEND=x11` with `WAYLAND_DISPLAY` unset), take screenshots with ImageMagick (`import -window root -display :99 shot.png`), and simulate input through XTest. Point `HOME`/`XDG_*` at a scratch folder and `DBUS_SESSION_BUS_ADDRESS` at nothing so no real session or keychain is used, and ALSA at its null device for silent playback (which runs faster than real time). Xvfb has no window manager: extra windows (e.g. the login window) have no title bar, so close them by sending `WM_DELETE_WINDOW` (what a close button does) through Xlib. Stop test instances by their process id, never by name, so the app you're running isn't closed. Use your own display number; other sessions may already use one (e.g. `:97`). To check that links open without starting a browser, put a stand-in `xdg-open` that only records its argument first on `PATH`.

**Scripted UI checks (`scripts/uicheck/`, used by the `ui-check` agent in `.claude/agents/ui-check.md`, which runs on Sonnet):** `start.sh` starts a run, each with its own id, display, scratch home and logs in `target/uicheck/run-<id>/`, so several sessions can run checks at once. It starts the app from an empty environment (an explicit allow-list, so no token or audio/accessibility bus leaks in), with an X auth cookie, ALSA's null device, and stand-ins for `xdg-open`/`gio`/`kde-open` that only log to `opened.log`. It refuses the real library (also through links). `shot.sh`, `input.py` (click, key, type, close-extra-windows) and `pixels.py` (col, row, colors, bbox) take `-r <id>`. `stop.sh -r <id>` stops only that run's processes, after checking their start time, command and environment. `list.sh` lists the runs, and `import.sh` creates the scratch library `target/import-test.db` from the test account without the keychain. Needs `xorg-server-xvfb imagemagick libxtst xorg-xdpyinfo xorg-xauth python` (in `install-deps.sh`). Routine checks with a clear checklist go to `ui-check`; an open-ended first look at a new UI goes to a stronger model.

**Known WebKitGTK quirks:**
- Blank or flickering window on some NVIDIA + Wayland setups: setting `WEBKIT_DISABLE_DMABUF_RENDERER=1` usually fixes it. Seen on the user's machine: black flicker while playing when the mouse moves above or below the window (was K4). The desktop app now sets it at startup unless it's already set; start it with `WEBKIT_DISABLE_DMABUF_RENDERER=0` to keep the DMABUF renderer (e.g. to compare performance).
- Slower than Chromium for heavy pages: keep tables virtualized, and avoid large blur/shadow effects and animating many elements.

**Portability rules (so Phase 13 is mostly packaging):**
- Platform-specific code (secrets, tray, autostart, drives, media controls) lives behind small traits in a `platform/` module, with only the Linux implementation for now.
- No hard-coded paths or path separators; use `std::path` and `directories`.
- No shelling out to Linux tools outside `platform/`.
- Filenames are sanitized for the strictest target (Windows/FAT rules) even on Linux, so libraries stay portable.

---

## 7. Risk register

| Risk | Impact | Likelihood | Mitigation |
|---|---|---|---|
| SoundCloud changes the web API or the `client_id` scheme | High | High | All API code in one backend module; tolerant parsing; automatic `client_id` re-discovery; follow yt-dlp's fixes; recorded fixtures so the rest of the app keeps working; a clear "connection broken" status |
| SoundCloud blocks your IP or account for scraping | Medium | Low–Med | Throttled requests, backoff on 429, slow polling for the feed; profile mode doesn't use your account at all |
| Takedown request once the app is distributed publicly | High | Low–Med | No central proxy or shared `client_id`; per-install throttling; official-API backend kept possible; only licensed sources in public builds' audio providers (§5.2) |
| Local-only users lose data (no server copy) | High | Medium | Automatic DB backups, "back up library" to an external drive (with reminders), JSON export; onboarding explains it |
| A feature accidentally starts requiring the server | Medium | Medium | `SyncTarget` abstraction; server-only features explicitly marked; the test suite runs everything in local-only mode |
| macOS/Windows block unsigned builds for other users | Medium | High | Notarization and code signing in the release pipeline (Phase 13) |
| Linux-only assumptions creep into the code before Phase 13 | Medium | Medium | Portability rules (§6.6): platform code behind traits, `directories` crate for paths, no shelling out to Linux tools outside platform modules |
| WebKitGTK rendering/performance quirks on Linux | Medium | Medium | Virtualized tables; avoid heavy CSS effects; known workarounds for NVIDIA/Wayland (§6.6); test on your machine continuously |
| Session token leaks (signed-in mode) | High | Low | Keychain only, never logged or exported, only sent to `*.soundcloud.com`, easy to remove; signing out in the browser invalidates it |
| HLS streaming harder than expected (codec, container, URL expiry) | Medium | ~~Medium~~ Low | Resolved in Phase 0: the native player streams AAC/MP3 and starts in about 0.8 s |
| Part of the catalog is DRM-only (about 11% of popular tracks) | Medium | Certain | Never get around DRM; these tracks stay usable for tagging and crates and are clearly marked as not playable |
| Stream/API rate limits hit while previewing a lot | Medium | Medium | Count requests, preload only the next track, cache metadata and artwork, warn near the limit |
| Library UX not fast enough for real DJ use | High | Medium | MVP focuses on tagging speed; use v0.1 daily and let that drive Phase 5 |
| Local data loss before the server exists | High | Low | SQLite WAL, automatic DB backups, JSON export (optionally into a synced folder) |
| Storage from "every like, lossless" (100+ GB) | Medium | High | FLAC instead of WAV; disk usage forecast; object storage for the master copy; per-device mirror policies |
| Public VPS gets attacked | High | Medium | Hardening checklist (§5.3), no registration endpoint, rate limits, private bucket + presigned URLs |
| VPS or object storage data loss | High | Low | Litestream + nightly snapshots; bucket versioning; every device keeps a full metadata copy; tested restore |
| GPL C/C++ analysis libraries are hard to build cross-platform | Medium | Medium | Build spike at the start of Phase 7; vendor sources and build with the `cc`/`cmake` crates; Linux first |
| Sync bugs lose user data | High | Low–Med | Change log from day one, property tests, local backups before every sync |
| VirtualDJ/rekordbox don't run on Linux | Low | Certain | Use Mixxx for day-to-day checks; a Windows VM or second machine for VirtualDJ/rekordbox checks |
| CDJ writers (Phase 12) produce files the players reject | High | Medium | Folder export + rekordbox XML already gives a working path; early PDB spike; fixtures, import readers as validators |
| Desktop and web UIs drift apart | Medium | Medium | Shared `packages/ui` and the `ScdjBackend` interface from Phase 1; components never call Tauri directly; one set of component tests |
| Scope creep | Medium | High | MVP is deliberately small (Phases 0–4); stick to exit criteria |

---

## 8. Releases and milestones

| Release | Phases | Contents |
|---|---|---|
| **v0.1 (MVP)** | 0–4 | SoundCloud integration, streaming, basic library, hierarchical tags, crates, local save |
| v0.2 | 5 | Advanced library: smart crates, query language, undo |
| v0.3 | 6–7 | Every like fetched as FLAC; analysis and cue editor |
| v0.4 | 8 | Folder export |
| **v1.0** | 9–11 | Sync server on your VPS; web frontend; Linux release (AUR + AppImage) |
| v1.x | 12–13 | Collection import + VirtualDJ/CDJ USB export; macOS and Windows builds |
| v2.0 | 14 | Mobile app (Android first) |

| Milestone | Contents |
|---|---|
| M0 | Phase 0 spikes pass: `client_id` discovery, likes listed, one stream plays *(reached Oct 2026)* |
| M1 | App shell with SQLite and a fast table *(reached Oct 2026)* |
| M2 | Whole like history, playlists, and feed in the app *(reached Oct 2026)* |
| M3 | Stream and preview tracks from the keyboard |
| M4 | **MVP:** tags, crates, tagging mode, local save + backups |
| M5 | Smart crates and undo |
| M6 | Likes fetched as FLAC, analyzed, cue editor |
| M7 | Crates exported to folders |
| M8 | Sync server running on your VPS |
| M9 | Web frontend: manage the library from any browser; v1.0 on Linux |
| M10 | Collection import + DJ USB export |
| M11 | Signed macOS and Windows builds |
| M12 | Mobile app |

---

## 9. Open questions

All major decisions are made (see the table at the top). Smaller choices that can wait until the phase that needs them:
1. ~~**Native player vs webview playback**~~: decided in Phase 0, native (see §2.1).
2. **VPS and object storage provider** (Phase 9): ideally the same provider/region.
3. **Sync engine** (Phase 9): custom change log vs cr-sqlite / Automerge.
4. **Web frontend timing** (after v0.2): keep it as the last step before v1.0 (default), or build a minimal server early and develop the web frontend alongside Phases 6–8 (see the note at the end of Phase 10).
5. **Code signing** (Phase 13): pay for an Apple developer account for notarized macOS builds, or ship macOS builds unsigned with instructions? Windows: SignPath (free for OSS) or Azure Trusted Signing?
6. **LAN device sync** (Phase 14): also offer it desktop ↔ desktop before mobile exists, e.g. for a home PC + gig laptop without a server?
7. **Default export format for CDJs** (Phase 12): FLAC for players that support it, or always AIFF for maximum compatibility?

---

## 10. First concrete steps (this week)

*(Steps 1–6 done in Oct 2026, except step 6's import command, which moved to the Phase 2 importers. Step 7: the hotkey layout is settled (tag keys, P4.4); the tagging-mode sketch is still open.)*

1. Read yt-dlp's SoundCloud extractor to learn how the public web API works.
2. Create the GitHub repo (private for now) with `LICENSE` (GPL-3.0-or-later) and a README.
3. Spike: `client_id` discovery + resolve your profile + list your whole like history from a tiny Rust CLI; save the responses as test fixtures.
4. Spike: play one SoundCloud stream from Rust (`media.transcodings` → stream URL → HLS → decode → `cpal`).
5. Scaffold the app: `npm create tauri-app` with the SvelteKit template (`adapter-static`, `ssr = false`) inside a Cargo workspace.
6. Write the first SQLite migration with the MVP tables (§3.1) and the command layer, plus a CLI command that imports your likes into it.
7. **Open:** Sketch the tagging mode on paper or in Figma before building it in Svelte, since it's the core of the MVP. (The hotkey layout is settled, see "Decisions made".)

---

## 11. Known issues

Problems in what's already built, with their workaround. Remove an entry once it's fixed (and note the fix at the matching phase item). IDs (`K1`, `K2`, …) never change: a new issue takes the next unused number, and a fixed issue's number isn't reused.

| ID | Issue | Since | Workaround | Possible causes / next steps |
|---|---|---|---|---|
| K1 | Login window freezes on "Verification Required" without a captcha when `gst-plugins-good` is missing | Oct 2026 (Phase 2 login window) | Install it (`scripts/install-deps.sh`, or `sudo pacman -S gst-plugins-good`); or use the Firefox login link under the login button (or `scdj login`) | SoundCloud's bot check (DataDome) preloads an audio challenge (`<audio>`, a `.wav`); without GStreamer's `autoaudiosink` (in `gst-plugins-good`), WebKitGTK aborts the page's web process (SIGABRT in libwebkit2gtk, seen in `coredumpctl`) and the window keeps the last frame, before the captcha is drawn. Plain WebKitGTK (MiniBrowser) does the same. Packages will depend on it (Phase 11). To make the window robust anyway: turn off media in the login window when `autoaudiosink` is missing, or show a message when its page crashes instead of a frozen page (both need `webkit2gtk` as a direct dependency) |
| K2 | Login window: Google, Apple, and Facebook sign-in untested | Oct 2026 | Email login in the window, or the Firefox login | Google often refuses sign-in inside embedded webviews; may need the system browser for those |
| K3 | Login window: a page that closes itself (`window.close()`) leaves a blank window, and ScDJ keeps waiting | Oct 2026 | Close the window; that cancels normally | Handle the webview's close request for the login window |

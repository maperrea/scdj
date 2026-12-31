# ScDJ

See `PLAN.md` for the implementation plan. `docs/plan-history.md` holds the full notes on finished work (what was built, how, and why); read the matching entry only when you need those details.

## Working with the plan
- `PLAN.md` is the source of truth. Check it before and during every task.
- Subagents: the main session sends them the `PLAN.md` sections (and, if useful, `docs/plan-history.md` entries) that the task needs, pasted into the prompt or as line ranges. Subagents don't read `PLAN.md` or the history whole: they grep for what they need or read the given ranges, and never edit either file; keeping the plan up to date is the main session's job.
- The plan is the most important part of this project. Only the main session edits `PLAN.md`, `docs/plan-history.md`, and any file later split off from the plan, and it does so itself: never hand those edits to a subagent (implementer included), not even mechanical ones. This overrides the global rule to delegate mechanical changes. After any larger plan edit, read the changed parts back before committing.
- If the user gives an instruction the plan doesn't cover, do it and add it to `PLAN.md` (in the matching phase or section, or in "Decisions made" if it's a decision). Commit the plan change together with the work.
- Keep the plan's progress current with every feature you implement: tick items `[x]`/`[~]` with a one-line note of what's done (details, file lists and reasons go into the item's entry in `docs/plan-history.md`), list what's still open as `- [ ] <ID> **Open:** …` sub-items right under the item (never inside the note; see "Progress markers" in PLAN.md §4), and note work done early at the later phase's item. If an item is only pending because of a feature from another phase, mark it done and move the leftover part to that phase (say where it moved). Fix details the change made outdated (paths, numbers, the crate list in §2.3, milestones).
- If an instruction contradicts the plan, say so first, quote the conflicting part, and wait for confirmation. Once the user confirms, do it and update `PLAN.md` to match.
- Before implementing anything that isn't in the plan on your own initiative (an extra feature, command, or crate, or anything beyond what the task needs), ask the user whether they want it. Only build it, and add it to the plan, after they say yes.
- If you see a better approach for a future phase, finish the current task as planned and then propose the change at the end of your response. Don't change the code or `PLAN.md` until the user agrees.

## Commands
- System packages (Arch/CachyOS): `scripts/install-deps.sh`. A new system dependency goes into that script and PLAN.md §6.6.
- Build: `cargo build` (CLI and libraries; the desktop app is left out on purpose, see below). Release builds of everything: `scripts/build.sh` (`cli`, `desktop`, or `all`, the default)
- Test: `cargo test --workspace` (offline; uses wiremock and the recorded responses in `fixtures/soundcloud/`) and `pnpm test` (UI logic and stores, Vitest). What deserves a test: PLAN.md §5.1.
- Lint: `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check`; frontend: `pnpm lint` (eslint, a small bug-catching rule set in `eslint.config.js`) and `pnpm format:check` (prettier; `pnpm format` fixes)
- Try it: `cargo run -p scdj-cli -- likes <profile> --limit 10`; import into a scratch library (never your real one while testing): `SCDJ_LIBRARY=target/import-test.db cargo run -p scdj-cli -- import <profile>` (`--quick` for an incremental sync)
- Desktop app: `pnpm install` once, then `pnpm dev` (hot reload) or `pnpm build` (release binary `target/release/scdj-desktop`); `pnpm check` runs svelte-check. Never build it with plain `cargo build -p scdj-desktop --release`: that binary has no bundled UI (it refuses to start and says so).
- Launcher entry + icon for the release binary (so the dock/taskbar shows the app icon): `pnpm install-desktop` (`pnpm install-desktop --uninstall` removes it).
- After changing a type that derives `TS` (in `scdj-core`, `scdj-soundcloud` or `apps/desktop/src-tauri/src/dto.rs`): `cargo test --workspace export_bindings` regenerates the TypeScript types in `packages/types/src/generated/`.
- Big test library: `cargo run -p scdj-cli -- dev fake-library target/fake.db` (50k fake tracks in a separate file), then run the app with `SCDJ_LIBRARY=target/fake.db`. Never put fake data in the real library (`~/.local/share/scdj/library.db`).
- UI checks without touching the user's screen: the `ui-check` agent (Sonnet) with `scripts/uicheck/` for routine checks; details in PLAN.md §6.6 (Xvfb + screenshots + XTest input).
- Test playback without sound: point ALSA at its null device for that process, e.g. a file with `pcm.!default { type null }` passed as `ALSA_CONFIG_PATH=<file> cargo run -p scdj-cli -- play <track-url>`.

## Layout
- `crates/scdj-platform`: everything OS-specific (paths via `Paths`, secrets via `SecretStore`, mounted drives and shares via `Mounts`). Other crates must not use `directories`, `keyring`, or hard-coded OS paths; add what they need here.
- `crates/scdj-core`: the library: SQLite schema + migrations (`src/migrations/`, never edit a released one), repository layer (`repo.rs` and `repo/`: reads are `impl Library` methods, writes are functions the commands call), the types the UI gets (`view.rs`), the SoundCloud sync (`import.rs`, `sync_account`), and the command layer. Every change goes through `Library::execute(Command)`, which writes the data and the change log in one transaction.
- Settings: typed keys in `crates/scdj-core/src/settings.rs` (`keys`). Device-scoped (stays on this machine, written directly) or library-scoped (syncs later, goes through a command). Secrets never go into settings; the session token stays in the keychain.
- `crates/scdj-soundcloud`: SoundCloud access. Other crates use only the `SoundCloudSource` trait and its domain types (`ScTrack`, `ScUser`, `ScPlaylist`, in `source.rs`); the api-v2 backend is `Client` (client_id discovery, pagination, the raw response types in `models.rs`, endpoints and conversion in `api_v2.rs`). HLS playlists are parsed only in `hls.rs`, which refuses encrypted ones. All knowledge about the undocumented API stays in this crate.
- `crates/scdj-youtube`: YouTube search, read from the public results page. All knowledge about that page stays in this crate (`parse.rs`).
- `crates/scdj-session`: finding the SoundCloud login in the user's browser (Firefox family) and storing the session token (keychain, file fallback). Never log or print tokens; `SessionToken` redacts its `Debug` output.
- `crates/scdj-player`: playback engine (HLS/progressive download into memory → symphonia decode → cpal output); `stream_source` connects it to SoundCloud for the app and the CLI. Never plays encrypted (DRM) streams.
- `crates/scdj-acquire`: the `AudioProvider` interface (PLAN.md §0), `SoundCloudDownloadProvider` (uploader-enabled originals), `SoundCloudStreamProvider` (non-DRM streams, AAC remuxed to plain `.m4a` in `remux.rs`), `ProviderChain` (original first) and `YouTubeProvider` (runs yt-dlp). Never uses encrypted (DRM) streams.
- `crates/scdj-cli`: the `scdj` command-line tool.
- `apps/desktop`: the Tauri desktop app (SvelteKit SPA in `src/`, Rust commands in `src-tauri/`).
- `packages/ui`: shared Svelte components (`App.svelte` is the app shell; its state lives in class stores under `src/app/`, owned by `AppState`); they use only the `ScdjBackend` interface from `packages/backend`, never Tauri directly. App-level components take `app` or the store they need, small ones plain props. Use the shared `Modal`, `Popover`, `Artwork`, `pointerDrag.ts` and the classes in `theme.css` (`.btn`, `.icon-btn`, `.badge`, …) before writing new ones.
- `packages/backend`: `ScdjBackend` interface + Tauri implementation. `packages/types`: TypeScript types generated from Rust (ts-rs).

## Speed
The sizes small, medium and large are defined in the global `CLAUDE.md`. Here, large or risky means: migrations, deleting or overwriting files, sync, export writes, login and tokens.
- **Early build:** for medium and large changes, build the affected release binary as soon as the first implementation compiles, before review and UI checks. Tell the user its path, what to try, and that the checks are still running.
- **UI checks:** at most one `ui-check` per feature, at the end, after the review fixes, with at most 5 checklist items. None for small changes: the user sees those.
- **Never redo a `ui-check` after a small UI fix**, also not when the fix came from that check. Tests and `pnpm check` are enough.
- **Full checks** (tests, lints, format) run once, after the last fix.

## After implementing
- When you finish implementing something, the release binaries must be up to date: `cargo build --release` for the CLI (`target/release/scdj`), and `pnpm build` if the desktop app is affected (`target/release/scdj-desktop`). Tell the user the path. Rebuild after the early build only if the code changed since.

## Git workflow
- After every change, commit and push to origin without asking first.
- Update `PLAN.md` and commit + push only when everything is done: tests, lints, review, release builds, and any other subagents have finished and their results are handled. It's the very last thing in the turn. If the Stop hook asks for a commit while subagents are still running, don't commit; say the work is still in progress and stop (the hook lets the second stop through).
- Keep commit messages concise: a few words (e.g. "Add crate model", "Fix tag parsing").

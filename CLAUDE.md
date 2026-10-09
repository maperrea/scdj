# ScDJ

See `PLAN.md` for the implementation plan.

## Commands
- Build: `cargo build`
- Test: `cargo test` (offline; uses wiremock and the recorded responses in `fixtures/soundcloud/`)
- Lint: `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check`
- Try it: `cargo run -p scdj-cli -- likes <profile> --limit 10`

## Layout
- `crates/scdj-soundcloud`: SoundCloud api-v2 client (client_id discovery, pagination, models). All knowledge about the undocumented API stays in this crate.
- `crates/scdj-session`: finding the SoundCloud login in the user's browser (Firefox family) and storing the session token (keychain, file fallback). Never log or print tokens; `SessionToken` redacts its `Debug` output.
- `crates/scdj-cli`: the `scdj` command-line tool.

## Git workflow
- After every change, commit and push to origin without asking first.
- Keep commit messages concise: a few words (e.g. "Add crate model", "Fix tag parsing").

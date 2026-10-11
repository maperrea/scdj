-- For the SoundCloud importers (PLAN.md Phase 2).

-- Whether the track can be streamed, as judged by the SoundCloud backend at import:
-- full | preview | blocked | drm | unknown. `drm` is a guess from the stream formats.
ALTER TABLE track ADD COLUMN sc_playability TEXT;
-- What trying to play the track showed: 1 = only available DRM-protected, 0 = playable,
-- NULL = not tried. Beats the guess above; imports never change it.
ALTER TABLE track ADD COLUMN sc_drm_only INTEGER;

-- More of the playlist mirror, for the sidebar and for re-syncs.
ALTER TABLE sc_playlist ADD COLUMN permalink_url TEXT;
ALTER TABLE sc_playlist ADD COLUMN track_count INTEGER;
ALTER TABLE sc_playlist ADD COLUMN last_modified TEXT;
-- Order as SoundCloud lists them (own playlists and liked ones separately).
ALTER TABLE sc_playlist ADD COLUMN sort INTEGER NOT NULL DEFAULT 0;

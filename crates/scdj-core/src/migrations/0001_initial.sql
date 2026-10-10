-- MVP schema (PLAN.md §3.1).
--
-- Conventions:
-- * Ids are UUIDs stored as text. Tracks from SoundCloud get a deterministic id derived
--   from the SoundCloud id (UUID v5), so every device computes the same one; everything
--   else gets a random time-ordered UUID v7.
-- * Times are Unix milliseconds (INTEGER); SoundCloud's own timestamps stay ISO text.
-- * `sc_*` columns mirror SoundCloud and are overwritten by re-imports; the user's own
--   edits live in separate columns and are never touched by imports.
-- * Deleting means setting `deleted_at` (a tombstone), so deletions can be synced.

CREATE TABLE setting (
    key         TEXT PRIMARY KEY,
    value_json  TEXT NOT NULL
);

CREATE TABLE track (
    id                TEXT PRIMARY KEY,
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL,
    deleted_at        INTEGER,

    -- SoundCloud data
    sc_track_id       INTEGER UNIQUE,
    sc_permalink_url  TEXT,
    sc_user_id        INTEGER,
    sc_user_name      TEXT,
    sc_title          TEXT,
    sc_artist         TEXT,      -- publisher_metadata.artist, when set
    sc_artwork_url    TEXT,
    sc_waveform_url   TEXT,
    sc_genre          TEXT,
    sc_tag_list       TEXT,
    sc_bpm            REAL,
    sc_label_name     TEXT,
    sc_release_year   INTEGER,
    sc_duration_ms    INTEGER,
    sc_policy         TEXT,      -- ALLOW | MONETIZE | SNIP | BLOCK
    sc_streamable     INTEGER,
    sc_downloadable   INTEGER,
    sc_purchase_url   TEXT,
    sc_purchase_title TEXT,
    sc_available      INTEGER NOT NULL DEFAULT 1,   -- 0 if deleted/private on SoundCloud
    sc_fetched_at     INTEGER,

    -- The user's own data
    title_override    TEXT,
    artist_override   TEXT,
    remixer           TEXT,
    bpm               REAL,
    musical_key       TEXT,
    energy            INTEGER CHECK (energy BETWEEN 1 AND 10),
    rating            INTEGER CHECK (rating BETWEEN 0 AND 5),
    color             TEXT,
    comment           TEXT,
    play_count        INTEGER NOT NULL DEFAULT 0,
    last_played_at    INTEGER
);
CREATE INDEX track_created ON track (created_at);

-- Full like history of the logged-in account.
CREATE TABLE sc_like (
    track_id    TEXT PRIMARY KEY REFERENCES track (id),
    liked_at    TEXT,               -- SoundCloud's timestamp
    unliked_at  INTEGER
);
CREATE INDEX sc_like_liked_at ON sc_like (liked_at);

-- SoundCloud playlists and albums (own and liked), read-only mirrors.
CREATE TABLE sc_playlist (
    id              TEXT PRIMARY KEY,
    sc_playlist_id  INTEGER NOT NULL UNIQUE,
    title           TEXT NOT NULL,
    owner           TEXT,
    artwork_url     TEXT,
    set_type        TEXT,
    secret_token    TEXT,
    is_private      INTEGER NOT NULL DEFAULT 0,
    is_own          INTEGER NOT NULL DEFAULT 0,
    is_liked        INTEGER NOT NULL DEFAULT 0,
    liked_at        TEXT,
    sc_fetched_at   INTEGER
);

CREATE TABLE sc_playlist_track (
    playlist_id  TEXT NOT NULL REFERENCES sc_playlist (id) ON DELETE CASCADE,
    position     INTEGER NOT NULL,
    track_id     TEXT NOT NULL REFERENCES track (id),
    PRIMARY KEY (playlist_id, position)
);

-- Inbox of new tracks from followed accounts.
CREATE TABLE feed_item (
    track_id       TEXT NOT NULL REFERENCES track (id),
    source         TEXT NOT NULL CHECK (source IN ('following', 'repost')),
    sc_created_at  TEXT,
    seen           INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (track_id, source)
);

CREATE TABLE tag_category (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL,
    color         TEXT,
    is_exclusive  INTEGER NOT NULL DEFAULT 0,  -- only one tag of this category per track
    hotkey_slot   INTEGER,
    sort          TEXT NOT NULL,
    created_at    INTEGER NOT NULL,
    deleted_at    INTEGER
);

CREATE TABLE tag (
    id           TEXT PRIMARY KEY,
    category_id  TEXT NOT NULL REFERENCES tag_category (id),
    name         TEXT NOT NULL,
    color        TEXT,
    hotkey       TEXT,
    sort         TEXT NOT NULL,
    created_at   INTEGER NOT NULL,
    deleted_at   INTEGER
);
CREATE UNIQUE INDEX tag_name ON tag (category_id, name) WHERE deleted_at IS NULL;

CREATE TABLE track_tag (
    track_id    TEXT NOT NULL REFERENCES track (id),
    tag_id      TEXT NOT NULL REFERENCES tag (id),
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (track_id, tag_id)
);
CREATE INDEX track_tag_tag ON track_tag (tag_id);

CREATE TABLE crate (
    id          TEXT PRIMARY KEY,
    parent_id   TEXT REFERENCES crate (id),
    name        TEXT NOT NULL,
    kind        TEXT NOT NULL CHECK (kind IN ('folder', 'crate')),
    sort        TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    deleted_at  INTEGER
);

CREATE TABLE crate_track (
    crate_id  TEXT NOT NULL REFERENCES crate (id),
    track_id  TEXT NOT NULL REFERENCES track (id),
    position  TEXT NOT NULL,      -- fractional index
    added_at  INTEGER NOT NULL,
    PRIMARY KEY (crate_id, track_id)
);
CREATE INDEX crate_track_order ON crate_track (crate_id, position);

-- Previews count too, for "not heard yet" filters.
CREATE TABLE play_history (
    id           TEXT PRIMARY KEY,
    track_id     TEXT NOT NULL REFERENCES track (id),
    started_at   INTEGER NOT NULL,
    listened_ms  INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX play_history_track ON play_history (track_id);

-- Every command, in order; written in the same transaction as the change itself.
-- Powers undo (Phase 5) and sync (Phase 9).
CREATE TABLE change_log (
    seq        INTEGER PRIMARY KEY AUTOINCREMENT,
    hlc        TEXT NOT NULL,     -- hybrid logical clock timestamp, sortable
    device_id  TEXT NOT NULL,
    op         TEXT NOT NULL,     -- command name
    entity     TEXT NOT NULL,     -- main kind of thing changed
    entity_id  TEXT,              -- set when the command changes a single thing
    data_json  TEXT NOT NULL      -- the command itself
);

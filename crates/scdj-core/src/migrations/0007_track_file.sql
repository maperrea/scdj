-- The local audio file linked to a track (PLAN.md P6.2, first part): where a downloaded
-- file lives on this machine. One row per track; a new download replaces it. Paths are
-- per machine, so this table is left out of the JSON export (export.rs).
--
-- `format` is the lowercase file type (flac, wav, aiff, mp3, m4a, ...); `lossless` is
-- NULL when the format alone doesn't tell; `source` is the AudioProvider id that made the
-- file (soundcloud-download, soundcloud-stream); `bitrate_kbps` is set for lossy streams.

CREATE TABLE track_file (
    track_id      TEXT PRIMARY KEY REFERENCES track (id),
    path          TEXT NOT NULL,
    format        TEXT NOT NULL,
    lossless      INTEGER,
    size          INTEGER NOT NULL,
    content_hash  TEXT NOT NULL,
    source        TEXT NOT NULL,
    bitrate_kbps  INTEGER,
    added_at      INTEGER NOT NULL
);

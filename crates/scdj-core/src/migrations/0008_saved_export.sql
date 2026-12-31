-- Saved exports (PLAN.md P8.8), first version. Replaced by 0009, which describes the tables.

CREATE TABLE saved_export (
    id              TEXT PRIMARY KEY,
    source_json     TEXT NOT NULL,
    name            TEXT NOT NULL,
    device_key      TEXT NOT NULL,
    device_name     TEXT NOT NULL,
    device_kind     TEXT NOT NULL,
    folder          TEXT NOT NULL,
    created_at      INTEGER NOT NULL,
    last_synced_at  INTEGER,
    UNIQUE (source_json, device_key, folder)
);

CREATE TABLE exported_file (
    export_id    TEXT NOT NULL REFERENCES saved_export (id) ON DELETE CASCADE,
    track_id     TEXT NOT NULL,
    file_name    TEXT NOT NULL,
    size         INTEGER NOT NULL,
    exported_at  INTEGER NOT NULL,
    PRIMARY KEY (export_id, track_id)
);

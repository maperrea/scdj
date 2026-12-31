-- Saved exports (PLAN.md P8.8): lists copied into a folder, remembered so the songs new in
-- them can be copied later, and what came of each track. Folders and drives are per machine,
-- so these tables are written directly, like device settings: they are not in the change log
-- and left out of the JSON export (export.rs), like track_file.
--
-- `source_json` is an ExportSource (model.rs); `name` is what the list was called when it
-- was saved. `device_key` recognizes the drive (scdj-platform's Volume), `device_kind` is
-- computer, removable or network; `folder` is relative to the root of the drive's file
-- system, however that is mounted (absolute on this computer). `mount_point` and `mount_root`
-- are where the drive was mounted when last seen, and which folder of its file system showed
-- there. `last_synced_at` is NULL until an export finished.
--
-- 0008's first version of these tables was only ever in a development build, before the
-- feature was released; its folders were relative to the mount point, so they are dropped
-- rather than converted.

DROP TABLE exported_file;
DROP TABLE saved_export;

CREATE TABLE saved_export (
    id              TEXT PRIMARY KEY,
    source_json     TEXT NOT NULL,
    name            TEXT NOT NULL,
    device_key      TEXT NOT NULL,
    device_name     TEXT NOT NULL,
    device_kind     TEXT NOT NULL,
    folder          TEXT NOT NULL,
    mount_point     TEXT NOT NULL,
    mount_root      TEXT NOT NULL,
    created_at      INTEGER NOT NULL,
    last_synced_at  INTEGER,
    UNIQUE (source_json, device_key, folder)
);

-- `file_name` is in the export's folder. No size or hash: DJ software changes the tags in
-- the copies.
CREATE TABLE exported_file (
    export_id    TEXT NOT NULL REFERENCES saved_export (id) ON DELETE CASCADE,
    track_id     TEXT NOT NULL,
    file_name    TEXT NOT NULL,
    exported_at  INTEGER NOT NULL,
    PRIMARY KEY (export_id, track_id)
);

-- Tracks that couldn't be downloaded (DRM, nothing offered), so they don't count as new
-- again and again. A sync still tries them; a copy removes the row.
CREATE TABLE export_skipped (
    export_id   TEXT NOT NULL REFERENCES saved_export (id) ON DELETE CASCADE,
    track_id    TEXT NOT NULL,
    skipped_at  INTEGER NOT NULL,
    PRIMARY KEY (export_id, track_id)
);

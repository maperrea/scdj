-- Hierarchical tags (PLAN.md P4.4.1): tag categories become top-level tags, their tags
-- the children. SQLite can't drop NOT NULL or change a foreign key in place, so `tag`
-- is rebuilt, and `track_tag` with it (dropping `tag` while rows still point at it would
-- count as foreign key violations, and the pragma that avoids that can't be set inside
-- a transaction). Renaming a table also rewrites the foreign keys that point at it.

CREATE TABLE tag_new (
    id                  TEXT PRIMARY KEY,
    parent_id           TEXT REFERENCES tag_new (id),   -- NULL = top level
    name                TEXT NOT NULL,
    color               TEXT,                       -- #rrggbb
    children_exclusive  INTEGER NOT NULL DEFAULT 0, -- a track gets at most one direct child
    hotkey              TEXT,                       -- '1'..'9', unique among live siblings (enforced in Rust)
    sort                TEXT NOT NULL,
    created_at          INTEGER NOT NULL,
    deleted_at          INTEGER
);

-- A category keeps its id as a top-level tag (ids are UUIDs, so they never collide).
INSERT INTO tag_new (id, parent_id, name, color, children_exclusive, hotkey, sort, created_at, deleted_at)
    SELECT id, NULL, name, color, is_exclusive, NULL, sort, created_at, deleted_at
    FROM tag_category;
INSERT INTO tag_new (id, parent_id, name, color, children_exclusive, hotkey, sort, created_at, deleted_at)
    SELECT id, category_id, name, color, 0, hotkey, sort, created_at, deleted_at
    FROM tag;

CREATE TABLE track_tag_new (
    track_id    TEXT NOT NULL REFERENCES track (id),
    tag_id      TEXT NOT NULL REFERENCES tag_new (id),
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (track_id, tag_id)
);
INSERT INTO track_tag_new (track_id, tag_id, created_at)
    SELECT track_id, tag_id, created_at FROM track_tag;

DROP TABLE track_tag;
DROP TABLE tag;
DROP TABLE tag_category;
ALTER TABLE tag_new RENAME TO tag;
ALTER TABLE track_tag_new RENAME TO track_tag;

CREATE UNIQUE INDEX tag_name ON tag (coalesce(parent_id, ''), name) WHERE deleted_at IS NULL;
CREATE INDEX tag_parent ON tag (parent_id);
CREATE INDEX track_tag_tag ON track_tag (tag_id);

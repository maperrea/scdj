-- Full-text search (PLAN.md P4.3.1): an FTS5 index over what a search looks at, one row per
-- track with the same rowid as `track`. It is self-contained (not an external-content
-- table) because `tags` is computed from other tables. Tokens are matched by prefix,
-- case- and diacritic-insensitively (see `search_match` in repo.rs).
--
-- Triggers keep it in step with `track`, `track_tag` and `tag`. NOTE: a future migration
-- that rebuilds one of these tables (like 0005 did) drops its triggers with it and must
-- recreate them, then rebuild the index.

CREATE VIRTUAL TABLE track_fts USING fts5(
    title, artist, genre, label, tags, comment,
    tokenize = 'unicode61 remove_diacritics 2',
    prefix = '2 3'
);

INSERT INTO track_fts (rowid, title, artist, genre, label, tags, comment)
    SELECT track.rowid,
           coalesce(track.title_override, track.sc_title, ''),
           coalesce(track.artist_override, track.sc_artist, '') || ' ' || coalesce(track.sc_user_name, '')
               || ' ' || coalesce(track.remixer, ''),
           coalesce(track.sc_genre, ''),
           coalesce(track.sc_label_name, ''),
           coalesce((SELECT group_concat(g.name, ' ') FROM track_tag tt
                     JOIN tag g ON g.id = tt.tag_id AND g.deleted_at IS NULL
                     WHERE tt.track_id = track.id), ''),
           coalesce(track.comment, '')
    FROM track;

CREATE TRIGGER track_fts_insert AFTER INSERT ON track BEGIN
    INSERT INTO track_fts (rowid, title, artist, genre, label, tags, comment)
    SELECT track.rowid,
           coalesce(track.title_override, track.sc_title, ''),
           coalesce(track.artist_override, track.sc_artist, '') || ' ' || coalesce(track.sc_user_name, '')
               || ' ' || coalesce(track.remixer, ''),
           coalesce(track.sc_genre, ''),
           coalesce(track.sc_label_name, ''),
           coalesce((SELECT group_concat(g.name, ' ') FROM track_tag tt
                     JOIN tag g ON g.id = tt.tag_id AND g.deleted_at IS NULL
                     WHERE tt.track_id = track.id), ''),
           coalesce(track.comment, '')
    FROM track WHERE track.rowid = new.rowid;
END;

CREATE TRIGGER track_fts_update AFTER UPDATE OF title_override, sc_title, artist_override,
    sc_artist, sc_user_name, remixer, sc_genre, sc_label_name, comment ON track
WHEN old.title_override IS NOT new.title_override
    OR old.sc_title IS NOT new.sc_title
    OR old.artist_override IS NOT new.artist_override
    OR old.sc_artist IS NOT new.sc_artist
    OR old.sc_user_name IS NOT new.sc_user_name
    OR old.remixer IS NOT new.remixer
    OR old.sc_genre IS NOT new.sc_genre
    OR old.sc_label_name IS NOT new.sc_label_name
    OR old.comment IS NOT new.comment
BEGIN
    DELETE FROM track_fts WHERE rowid IN (SELECT new.rowid);
    INSERT INTO track_fts (rowid, title, artist, genre, label, tags, comment)
    SELECT track.rowid,
           coalesce(track.title_override, track.sc_title, ''),
           coalesce(track.artist_override, track.sc_artist, '') || ' ' || coalesce(track.sc_user_name, '')
               || ' ' || coalesce(track.remixer, ''),
           coalesce(track.sc_genre, ''),
           coalesce(track.sc_label_name, ''),
           coalesce((SELECT group_concat(g.name, ' ') FROM track_tag tt
                     JOIN tag g ON g.id = tt.tag_id AND g.deleted_at IS NULL
                     WHERE tt.track_id = track.id), ''),
           coalesce(track.comment, '')
    FROM track WHERE track.rowid = new.rowid;
END;

CREATE TRIGGER track_fts_delete AFTER DELETE ON track BEGIN
    DELETE FROM track_fts WHERE rowid = old.rowid;
END;

CREATE TRIGGER track_tag_fts_insert AFTER INSERT ON track_tag BEGIN
    DELETE FROM track_fts WHERE rowid IN (SELECT rowid FROM track WHERE id = new.track_id);
    INSERT INTO track_fts (rowid, title, artist, genre, label, tags, comment)
    SELECT track.rowid,
           coalesce(track.title_override, track.sc_title, ''),
           coalesce(track.artist_override, track.sc_artist, '') || ' ' || coalesce(track.sc_user_name, '')
               || ' ' || coalesce(track.remixer, ''),
           coalesce(track.sc_genre, ''),
           coalesce(track.sc_label_name, ''),
           coalesce((SELECT group_concat(g.name, ' ') FROM track_tag tt
                     JOIN tag g ON g.id = tt.tag_id AND g.deleted_at IS NULL
                     WHERE tt.track_id = track.id), ''),
           coalesce(track.comment, '')
    FROM track WHERE track.id = new.track_id;
END;

CREATE TRIGGER track_tag_fts_delete AFTER DELETE ON track_tag BEGIN
    DELETE FROM track_fts WHERE rowid IN (SELECT rowid FROM track WHERE id = old.track_id);
    INSERT INTO track_fts (rowid, title, artist, genre, label, tags, comment)
    SELECT track.rowid,
           coalesce(track.title_override, track.sc_title, ''),
           coalesce(track.artist_override, track.sc_artist, '') || ' ' || coalesce(track.sc_user_name, '')
               || ' ' || coalesce(track.remixer, ''),
           coalesce(track.sc_genre, ''),
           coalesce(track.sc_label_name, ''),
           coalesce((SELECT group_concat(g.name, ' ') FROM track_tag tt
                     JOIN tag g ON g.id = tt.tag_id AND g.deleted_at IS NULL
                     WHERE tt.track_id = track.id), ''),
           coalesce(track.comment, '')
    FROM track WHERE track.id = old.track_id;
END;

CREATE TRIGGER track_tag_fts_update AFTER UPDATE OF track_id, tag_id ON track_tag BEGIN
    DELETE FROM track_fts WHERE rowid IN (SELECT rowid FROM track WHERE id IN (old.track_id, new.track_id));
    INSERT INTO track_fts (rowid, title, artist, genre, label, tags, comment)
    SELECT track.rowid,
           coalesce(track.title_override, track.sc_title, ''),
           coalesce(track.artist_override, track.sc_artist, '') || ' ' || coalesce(track.sc_user_name, '')
               || ' ' || coalesce(track.remixer, ''),
           coalesce(track.sc_genre, ''),
           coalesce(track.sc_label_name, ''),
           coalesce((SELECT group_concat(g.name, ' ') FROM track_tag tt
                     JOIN tag g ON g.id = tt.tag_id AND g.deleted_at IS NULL
                     WHERE tt.track_id = track.id), ''),
           coalesce(track.comment, '')
    FROM track WHERE track.id IN (old.track_id, new.track_id);
END;

CREATE TRIGGER tag_fts_update AFTER UPDATE OF name, deleted_at ON tag
WHEN old.name IS NOT new.name OR old.deleted_at IS NOT new.deleted_at
BEGIN
    DELETE FROM track_fts WHERE rowid IN (SELECT track.rowid FROM track JOIN track_tag tt ON tt.track_id = track.id WHERE tt.tag_id = new.id);
    INSERT INTO track_fts (rowid, title, artist, genre, label, tags, comment)
    SELECT track.rowid,
           coalesce(track.title_override, track.sc_title, ''),
           coalesce(track.artist_override, track.sc_artist, '') || ' ' || coalesce(track.sc_user_name, '')
               || ' ' || coalesce(track.remixer, ''),
           coalesce(track.sc_genre, ''),
           coalesce(track.sc_label_name, ''),
           coalesce((SELECT group_concat(g.name, ' ') FROM track_tag tt
                     JOIN tag g ON g.id = tt.tag_id AND g.deleted_at IS NULL
                     WHERE tt.track_id = track.id), ''),
           coalesce(track.comment, '')
    FROM track WHERE track.id IN (SELECT track_id FROM track_tag WHERE tag_id = new.id);
END;

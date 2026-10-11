-- The feed's tracks stay out of the library until the user adds them (PLAN.md
-- "Decisions made", Feed).

-- 1: in the library (listed under "Library"); 0: only seen in the feed. Liking a track,
-- a playlist mirror, or adding it puts it in.
ALTER TABLE track ADD COLUMN in_library INTEGER NOT NULL DEFAULT 1;
UPDATE track SET in_library = 0
WHERE id IN (SELECT track_id FROM feed_item)
  AND id NOT IN (SELECT track_id FROM sc_like)
  AND id NOT IN (SELECT track_id FROM sc_playlist_track)
  AND id NOT IN (SELECT track_id FROM crate_track)
  AND id NOT IN (SELECT track_id FROM track_tag);
CREATE INDEX track_in_library ON track (in_library, created_at);

-- The rotation through the followed accounts was renamed with the feed; it starts over.
DELETE FROM setting WHERE key = 'device.inbox_followings_poll';

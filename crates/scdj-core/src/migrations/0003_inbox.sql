-- For the inbox (PLAN.md Phase 2): new tracks from the accounts the user follows, from
-- the feed (signed in) or from their uploads (profile mode).

-- Who posted or reposted it (SoundCloud username).
ALTER TABLE feed_item ADD COLUMN sc_user_name TEXT;
-- When it came into the inbox (Unix ms).
ALTER TABLE feed_item ADD COLUMN added_at INTEGER;
CREATE INDEX feed_item_created ON feed_item (sc_created_at);

-- Browse cache (DECISION #21, B3.3).
-- One row per (kind, region, language). Expiry is decided on read from
-- fresh_until / stale_until (see consult/ARCHITECTURE.md §5); the stored
-- feed is the serialised ShelfFeed model verbatim.

CREATE TABLE IF NOT EXISTS browse_cache (
    kind TEXT NOT NULL,
    region TEXT NOT NULL,
    language TEXT NOT NULL,
    feed_json TEXT NOT NULL,
    fetched_at INTEGER NOT NULL,
    fresh_until INTEGER NOT NULL,
    stale_until INTEGER NOT NULL,
    PRIMARY KEY (kind, region, language)
);

CREATE INDEX IF NOT EXISTS idx_browse_cache_stale ON browse_cache(stale_until);

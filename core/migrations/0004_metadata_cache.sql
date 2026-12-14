-- Metadata cache (DECISION #29, B4.3).
-- One row per namespaced track id holding the merged record and its
-- provenance as versioned JSON. Expiry is decided on read from
-- fresh_until / stale_until / negative_until; no image bytes are stored.

CREATE TABLE IF NOT EXISTS metadata_cache (
    track_id TEXT PRIMARY KEY,
    schema_version INTEGER NOT NULL,
    record_json TEXT,
    fetched_at INTEGER NOT NULL,
    fresh_until INTEGER NOT NULL,
    stale_until INTEGER NOT NULL,
    negative_until INTEGER,
    last_used_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_metadata_cache_last_used ON metadata_cache(last_used_at);
CREATE INDEX IF NOT EXISTS idx_metadata_cache_stale ON metadata_cache(stale_until);

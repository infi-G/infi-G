-- Lyrics cache (DECISION #28, B4.2).
-- Replaces the placeholder lyrics_cache from 0001_initial.sql (track_id,
-- lyrics, format, sync_level, source, fetched_at, ttl): no code has ever
-- written to it, and the #28 shape supersedes it. Expiry is decided on
-- read from fresh_until / stale_until / negative_until.

DROP TABLE IF EXISTS lyrics_cache;

CREATE TABLE lyrics_cache (
    track_id TEXT PRIMARY KEY,
    schema_version INTEGER NOT NULL,
    winner_json TEXT,
    runner_up_json TEXT,
    winner_source TEXT,
    winner_granularity TEXT,
    audio_ms INTEGER,
    fetched_at INTEGER NOT NULL,
    fresh_until INTEGER NOT NULL,
    stale_until INTEGER NOT NULL,
    negative_until INTEGER,
    last_used_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_lyrics_cache_last_used ON lyrics_cache(last_used_at);
CREATE INDEX IF NOT EXISTS idx_lyrics_cache_stale ON lyrics_cache(stale_until);

-- Library: queue persistence and the scrobble hand-off (DECISION #30, B5).
-- The tracks/playlists/play_history/accounts/imported_tracks tables from
-- 0001_initial.sql are the library itself; this migration adds only what
-- was missing. Scrobble delivery is B6; B5 persists the event here and
-- in play_history so nothing is lost before B6 drains it.

CREATE TABLE IF NOT EXISTS queue_persistence (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    snapshot_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS scrobble_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    track_id TEXT NOT NULL,
    played_at INTEGER NOT NULL,
    duration_ms INTEGER NOT NULL,
    completed_ms INTEGER,
    dispatched_at INTEGER
);

CREATE INDEX IF NOT EXISTS idx_scrobble_pending ON scrobble_events(dispatched_at);

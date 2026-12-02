-- infi-G initial schema.
-- Source: `8a. The Complete SQLite Schema`.
-- Local-only: no server, no telemetry. Track ids are namespaced
-- ("yt:<video_id>", "local:/path/song.flac", ...) so sources never collide.

CREATE TABLE tracks (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    artist TEXT NOT NULL,
    album TEXT,
    duration_ms INTEGER NOT NULL,
    isrc TEXT,
    mbid TEXT,
    spotify_id TEXT,
    apple_id TEXT,
    deezer_id INTEGER,
    video_id TEXT,
    release_year INTEGER,
    genre TEXT,
    explicit INTEGER,
    bpm INTEGER,
    artwork_250 TEXT,
    artwork_1000 TEXT,
    artwork_3000 TEXT,
    energy REAL,
    danceability REAL,
    valence REAL,
    tempo REAL,
    musical_key TEXT,
    loudness_lufs REAL,
    source TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX idx_tracks_artist ON tracks(artist);
CREATE INDEX idx_tracks_album ON tracks(album);
CREATE INDEX idx_tracks_isrc ON tracks(isrc);
CREATE INDEX idx_tracks_video ON tracks(video_id);

CREATE VIRTUAL TABLE tracks_fts USING fts5(
    title, artist, album,
    content='tracks',
    content_rowid='rowid',
    tokenize='unicode61'
);

CREATE TRIGGER tracks_ai AFTER INSERT ON tracks BEGIN
    INSERT INTO tracks_fts(rowid, title, artist, album)
    VALUES (new.rowid, new.title, new.artist, new.album);
END;

CREATE TRIGGER tracks_ad AFTER DELETE ON tracks BEGIN
    INSERT INTO tracks_fts(tracks_fts, rowid, title, artist, album)
    VALUES ('delete', old.rowid, old.title, old.artist, old.album);
END;

CREATE TRIGGER tracks_au AFTER UPDATE ON tracks BEGIN
    INSERT INTO tracks_fts(tracks_fts, rowid, title, artist, album)
    VALUES ('delete', old.rowid, old.title, old.artist, old.album);
    INSERT INTO tracks_fts(rowid, title, artist, album)
    VALUES (new.rowid, new.title, new.artist, new.album);
END;

CREATE TABLE stream_cache (
    track_id TEXT PRIMARY KEY,
    url TEXT NOT NULL,
    client_used TEXT NOT NULL,
    resolved_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
);

CREATE TABLE lyrics_cache (
    track_id TEXT PRIMARY KEY,
    lyrics TEXT NOT NULL,
    format TEXT NOT NULL,
    sync_level TEXT NOT NULL,
    source TEXT NOT NULL,
    fetched_at INTEGER NOT NULL,
    ttl INTEGER NOT NULL
);

CREATE TABLE play_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    track_id TEXT NOT NULL,
    played_at INTEGER NOT NULL,
    duration_ms INTEGER NOT NULL,
    completed_ms INTEGER,
    skipped INTEGER DEFAULT 0
);

CREATE INDEX idx_history_time ON play_history(played_at DESC);
CREATE INDEX idx_history_track ON play_history(track_id);

CREATE TABLE playlists (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL,
    description TEXT,
    artwork_url TEXT,
    source TEXT NOT NULL,
    source_id TEXT,
    is_liked INTEGER DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE playlist_tracks (
    playlist_id INTEGER NOT NULL,
    track_id TEXT NOT NULL,
    position INTEGER NOT NULL,
    added_at INTEGER NOT NULL,
    PRIMARY KEY (playlist_id, position),
    FOREIGN KEY (playlist_id) REFERENCES playlists(id) ON DELETE CASCADE,
    FOREIGN KEY (track_id) REFERENCES tracks(id) ON DELETE CASCADE
);

CREATE TABLE search_cache (
    query_hash TEXT PRIMARY KEY,
    query TEXT NOT NULL,
    results_json TEXT NOT NULL,
    source TEXT NOT NULL,
    fetched_at INTEGER NOT NULL,
    ttl INTEGER NOT NULL
);

CREATE TABLE search_history (
    query TEXT NOT NULL,
    searched_at INTEGER NOT NULL,
    result_count INTEGER,
    PRIMARY KEY (query, searched_at)
);

CREATE TABLE home_cache (
    cache_key TEXT PRIMARY KEY,
    data_json TEXT NOT NULL,
    fetched_at INTEGER NOT NULL,
    ttl INTEGER NOT NULL
);

CREATE TABLE disliked_tracks (
    video_id TEXT PRIMARY KEY,
    title TEXT,
    artist TEXT,
    disliked_at INTEGER NOT NULL
);

CREATE TABLE imported_tracks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    source_id TEXT NOT NULL,
    title TEXT NOT NULL,
    artist TEXT NOT NULL,
    album TEXT,
    duration_ms INTEGER NOT NULL,
    isrc TEXT,
    artwork_url TEXT,
    video_id TEXT,
    matched INTEGER DEFAULT 0,
    imported_at INTEGER NOT NULL,
    UNIQUE(source, source_id)
);

CREATE TABLE accounts (
    kind TEXT PRIMARY KEY,
    status TEXT NOT NULL,
    auth_json_encrypted TEXT NOT NULL,
    capabilities TEXT NOT NULL,
    last_sync_at INTEGER,
    created_at INTEGER NOT NULL
);

CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE downloads (
    track_id TEXT PRIMARY KEY,
    file_path TEXT NOT NULL,
    file_size INTEGER NOT NULL,
    format TEXT NOT NULL,
    bitrate INTEGER,
    downloaded_at INTEGER NOT NULL,
    status TEXT NOT NULL
);

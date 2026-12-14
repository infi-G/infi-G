//! Lyrics model and cache (DECISION #28, B4.2).
//!
//! Fetching and scoring land in a separate part of this module (#27);
//! this issue is only the plain-data model and its cache.

pub mod cache;
pub mod model;

pub use cache::{
    lyrics_cache_get, lyrics_cache_put, lyrics_cache_put_negative,
    lyrics_cache_replace_if_better, LyricsCacheEntry, LyricsCacheLookup,
    DURATION_TOLERANCE_MS, FRESH_SECS, LAST_USED_INTERVAL_SECS, LYRICS_CACHE_SCHEMA_VERSION,
    MAX_ROWS, NEGATIVE_SECS, PRUNE_TO_ROWS, REVALIDATION_MARGIN, USABLE_SECS,
};
pub use model::{
    compute_granularity, Lyrics, LyricsGranularity, LyricsLine, LyricsProvenance,
    LyricsSyllable, LyricsWord, ScoreBreakdown,
};

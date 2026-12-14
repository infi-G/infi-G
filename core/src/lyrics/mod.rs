//! Lyrics: model and cache (#28), parallel fetch and scored selection
//! (#27). Fetching/scoring providers and the fan-out service live here;
//! the model shape is frozen at B7.

pub mod cache;
pub mod model;
pub mod parsers;
pub mod providers;
pub mod score;
pub mod service;
pub mod text;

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
pub use providers::{
    candidate_from_music_lyrics, default_providers, parse_lrclib_records, parse_lrcmux_response,
    parse_plain_response, parse_unison_response, user_agent, LyricsProvider, LrclibProvider,
    LrcmuxProvider, PlainProvider, ProviderError, UnisonProvider, YtmProvider,
    DEFAULT_RETRY_AFTER_SECS, MAX_CANDIDATES_PER_PROVIDER,
};
pub use score::{
    chain_order, check_gates, select, LyricsCandidate, LyricsQuery, RejectReason, ScoredCandidate,
    Selection, CHAIN_ORDER, MIN_WINNING_TOTAL,
};
pub use service::{
    format_fanout_log, LyricsOutcome, LyricsService, EARLY_ACCEPT_GRACE, EARLY_ACCEPT_MIN_TOTAL,
    FANOUT_DEADLINE, PROVIDER_TIMEOUT,
};
pub use text::{best_name_similarity, normalize_name, similarity, split_artists, text_similarity};

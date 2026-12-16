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
    LyricsCacheEntry, LyricsCacheLookup,
    };
pub use model::{
    Lyrics, LyricsGranularity, LyricsLine, LyricsProvenance,
    LyricsSyllable, LyricsWord, ScoreBreakdown,
};
pub use score::{
    LyricsCandidate, LyricsQuery, };
pub use service::{
    LyricsOutcome, LyricsService, };

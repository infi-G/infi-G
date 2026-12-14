//! Metadata chain (DECISION #29, B4.3): Deezer → iTunes → MusicBrainz
//! stage 1 with ISRC/fuzzy matching and per-field provenance, then the
//! Cover Art Archive for artwork. Title/artist/duration are never
//! written back; no image bytes are downloaded.

pub mod cache;
pub mod providers;
pub mod record;
pub mod service;

pub use cache::{
    metadata_cache_get, metadata_cache_put, metadata_cache_put_negative, MetadataCacheEntry,
    MetadataCacheLookup, METADATA_CACHE_SCHEMA_VERSION,
};
pub use providers::{
    parse_cover_art, parse_deezer_search, parse_itunes_search, parse_musicbrainz_search,
    CoverArtArchiveProvider, CoverArtProvider, DeezerProvider, ItunesProvider, MetadataProvider,
    MusicBrainzProvider,
};
pub use record::{
    contributors, match_anchor, match_query, merge_records, normalize_isrc, select_anchor,
    select_artwork_sizes, ArtworkEntry, FieldProvenance, MatchKind, MetadataFields,
    MetadataProvenance, MetadataQuery, MetadataRecord, MusicBrainzIds, ProviderRecord,
};
pub use service::{
    format_metadata_log, MetadataService, ProviderRun, RateLimiter, CAA_TIMEOUT,
    DEEZER_MIN_INTERVAL, ITUNES_MIN_INTERVAL, MUSICBRAINZ_MIN_INTERVAL, PROVIDER_TIMEOUT,
    STAGE1_DEADLINE,
};

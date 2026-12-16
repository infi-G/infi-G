//! Metadata chain (DECISION #29, B4.3): Deezer → iTunes → MusicBrainz
//! stage 1 with ISRC/fuzzy matching and per-field provenance, then the
//! Cover Art Archive for artwork. Title/artist/duration are never
//! written back; no image bytes are downloaded.

pub mod cache;
pub mod providers;
pub mod record;
pub mod service;

pub use record::{
    ArtworkEntry, MetadataFields,
    MetadataQuery, MetadataRecord, MusicBrainzIds, };
pub use service::{
    MetadataService, };

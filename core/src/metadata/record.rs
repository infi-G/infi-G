//! The merged metadata record, its provenance, matching rules and the
//! field-precedence merge (DECISION #29, B4.3).
//!
//! Title, artist and duration are playback-critical and are **never**
//! part of what this chain writes back: a `MetadataRecord` carries only
//! the additive fields, each beside a provenance entry naming the
//! provider that supplied it (and the differing alternative, if any).

use serde::{Deserialize, Serialize};

use crate::lyrics::text::{
    best_name_similarity, normalize_name, similarity, version_marker_mismatch,
};

/// Minimum normalised title similarity for a fuzzy match.
pub const FUZZY_MIN_TITLE_SIMILARITY: f64 = 0.85;
/// Minimum artist similarity for a fuzzy match.
pub const FUZZY_MIN_ARTIST_SIMILARITY: f64 = 0.70;
/// Maximum duration difference for a fuzzy match when both are known.
pub const FUZZY_MAX_DURATION_DIFF_MS: i64 = 3_000;
/// Provider precedence order for field merging (lower wins).
pub const PROVIDER_ORDER: [&str; 4] = ["deezer", "itunes", "musicbrainz", "caa"];

pub fn provider_order(provider: &str) -> usize {
    PROVIDER_ORDER
        .iter()
        .position(|known| *known == provider)
        .unwrap_or(usize::MAX)
}

/// Normalise an ISRC for comparison: uppercase, alphanumerics only.
pub fn normalize_isrc(isrc: &str) -> String {
    isrc.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .flat_map(|ch| ch.to_uppercase())
        .collect()
}

/// One artwork URL with its size (when the provider offered one), its
/// kind (e.g. "Front") and the provider it came from. URLs only — no
/// image bytes are downloaded in this issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtworkEntry {
    pub url: String,
    pub width: Option<i64>,
    pub kind: String,
    pub source: String,
}

/// MusicBrainz identifiers. MusicBrainz is the only source of these.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MusicBrainzIds {
    pub recording: Option<String>,
    pub release: Option<String>,
    pub artist_ids: Vec<String>,
}

/// The additive metadata fields a provider can supply.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MetadataFields {
    pub isrc: Option<String>,
    pub album: Option<String>,
    pub release_date: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    pub track_number: Option<i64>,
    pub explicit: Option<bool>,
    pub label: Option<String>,
    pub musicbrainz: Option<MusicBrainzIds>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artwork: Vec<ArtworkEntry>,
}

impl MetadataFields {
    /// How many additive fields are filled (for logs/tests).
    pub fn filled_count(&self) -> usize {
        self.isrc.is_some() as usize
            + self.album.is_some() as usize
            + self.release_date.is_some() as usize
            + (!self.genres.is_empty()) as usize
            + self.track_number.is_some() as usize
            + self.explicit.is_some() as usize
            + self.label.is_some() as usize
            + self.musicbrainz.is_some() as usize
            + (!self.artwork.is_empty()) as usize
    }

    pub fn is_empty(&self) -> bool {
        self.filled_count() == 0
    }
}

/// Where one field's winning value came from, plus the differing value
/// another matching provider offered (after normalisation), if any.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldProvenance {
    pub provider: String,
    pub alternative: Option<String>,
}

/// Provenance beside every field of a [`MetadataRecord`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MetadataProvenance {
    pub isrc: Option<FieldProvenance>,
    pub album: Option<FieldProvenance>,
    pub release_date: Option<FieldProvenance>,
    pub genres: Option<FieldProvenance>,
    pub track_number: Option<FieldProvenance>,
    pub explicit: Option<FieldProvenance>,
    pub label: Option<FieldProvenance>,
    pub musicbrainz: Option<FieldProvenance>,
    pub artwork: Option<FieldProvenance>,
}

/// The merged record: additive fields plus per-field provenance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetadataRecord {
    #[serde(flatten)]
    pub fields: MetadataFields,
    pub provenance: MetadataProvenance,
}

impl MetadataRecord {
    pub fn empty() -> Self {
        Self {
            fields: MetadataFields::default(),
            provenance: MetadataProvenance::default(),
        }
    }
}

/// One provider's search hit, before matching and merging. `title`,
/// `artist` and `duration_ms` are used only for matching — they are
/// never written back.
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderRecord {
    pub provider: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub duration_ms: Option<i64>,
    pub fields: MetadataFields,
}

/// The track being looked up. `isrc` is the query's strong key when a
/// caller knows it; title/artist/duration drive the fuzzy path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetadataQuery {
    pub track_id: String,
    pub title: String,
    pub artists: Vec<String>,
    pub duration_ms: Option<i64>,
    pub isrc: Option<String>,
}

/// How a provider record matched the query (or an anchor record).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchKind {
    /// Exact ISRC (uppercase, no hyphens): a strong match on its own.
    Isrc,
    /// Title, artist and (when both known) duration all within limits.
    Fuzzy,
}

fn isrc_equal(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            let (a, b) = (normalize_isrc(a), normalize_isrc(b));
            !a.is_empty() && a == b
        }
        _ => false,
    }
}

/// Fuzzy rules shared by query matching and anchor matching.
fn fuzzy_matches(
    title: Option<&str>,
    query_title: &str,
    artist: Option<&str>,
    query_artists: &[String],
    duration_ms: Option<i64>,
    query_duration_ms: Option<i64>,
) -> bool {
    let Some(title) = title else { return false };
    if similarity(title, query_title) < FUZZY_MIN_TITLE_SIMILARITY {
        return false;
    }
    // Version-marker guard (#29/#32): a "(Live)"/remix record does not
    // match a plain studio query.
    if version_marker_mismatch(title, query_title) {
        return false;
    }
    let Some(artist) = artist else { return false };
    if best_name_similarity(artist, query_artists) < FUZZY_MIN_ARTIST_SIMILARITY {
        return false;
    }
    if let (Some(record_ms), Some(query_ms)) = (duration_ms, query_duration_ms) {
        if (record_ms - query_ms).abs() > FUZZY_MAX_DURATION_DIFF_MS {
            return false;
        }
    }
    true
}

/// Does `record` match `query`? ISRC exactness wins outright; otherwise
/// the fuzzy thresholds apply. A record that does not match supplies
/// nothing.
pub fn match_query(query: &MetadataQuery, record: &ProviderRecord) -> Option<MatchKind> {
    if isrc_equal(query.isrc.as_deref(), record.fields.isrc.as_deref()) {
        return Some(MatchKind::Isrc);
    }
    if fuzzy_matches(
        record.title.as_deref(),
        &query.title,
        record.artist.as_deref(),
        &query.artists,
        record.duration_ms,
        query.duration_ms,
    ) {
        return Some(MatchKind::Fuzzy);
    }
    None
}

/// Does `record` match the anchor (for contributor selection)?
pub fn match_anchor(anchor: &ProviderRecord, record: &ProviderRecord) -> bool {
    if isrc_equal(anchor.fields.isrc.as_deref(), record.fields.isrc.as_deref()) {
        return true;
    }
    let Some(anchor_artist) = anchor.artist.as_deref() else {
        return false;
    };
    fuzzy_matches(
        record.title.as_deref(),
        anchor.title.as_deref().unwrap_or(""),
        record.artist.as_deref(),
        &[anchor_artist.to_owned()],
        record.duration_ms,
        anchor.duration_ms,
    )
}

/// Agreement of `anchor` with the other matching records: how many
/// agree on title and artist (the anchor evidence ranking after ISRC).
fn agreement_count(anchor: &ProviderRecord, others: &[&ProviderRecord]) -> usize {
    others
        .iter()
        .filter(|other| {
            let title_ok = match (&anchor.title, &other.title) {
                (Some(a), Some(b)) => {
                    similarity(a, b) >= FUZZY_MIN_TITLE_SIMILARITY
                        && !version_marker_mismatch(b, a)
                }
                _ => false,
            };
            let artist_ok = match (&anchor.artist, &other.artist) {
                (Some(a), Some(b)) => {
                    best_name_similarity(b, std::slice::from_ref(a)) >= FUZZY_MIN_ARTIST_SIMILARITY
                }
                _ => false,
            };
            title_ok && artist_ok
        })
        .count()
}

/// Pick the anchor: strongest evidence first — ISRC match, then
/// agreement with other records, then provider order. `matching` holds
/// (index into `records`, kind) pairs that matched the query.
pub(crate) fn select_anchor<'a>(
    records: &'a [ProviderRecord],
    matching: &[(usize, MatchKind)],
) -> Option<&'a ProviderRecord> {
    let matched: Vec<&ProviderRecord> = matching.iter().map(|(index, _)| &records[*index]).collect();
    let mut best: Option<(&ProviderRecord, MatchKind)> = None;
    let mut best_key: (i64, usize, usize) = (i64::MIN, usize::MAX, usize::MAX);
    for (index, kind) in matching {
        let record = &records[*index];
        let others: Vec<&ProviderRecord> = matched.iter().copied().filter(|other| !std::ptr::eq(*other, record)).collect();
        let agreement = agreement_count(record, &others);
        let key = (
            if *kind == MatchKind::Isrc { 1_000_000 } else { 0 } + agreement as i64,
            usize::MAX - provider_order(&record.provider),
            usize::MAX - index,
        );
        if best.is_none() || key > best_key {
            best = Some((record, *kind));
            best_key = key;
        }
    }
    best.map(|(record, _)| record)
}

/// Contributors for the merge: the anchor plus every query-matching
/// record that also matches the anchor, in provider precedence order.
pub(crate) fn contributors<'a>(
    records: &'a [ProviderRecord],
    matching: &[(usize, MatchKind)],
    anchor: &ProviderRecord,
) -> Vec<&'a ProviderRecord> {
    let mut chosen: Vec<&ProviderRecord> = matching
        .iter()
        .map(|(index, _)| &records[*index])
        .filter(|record| std::ptr::eq(*record, anchor) || match_anchor(anchor, record))
        .collect();
    chosen.sort_by_key(|record| provider_order(&record.provider));
    chosen
}

/// Merge contributor fields by precedence (Deezer → iTunes →
/// MusicBrainz), recording each field's source and any differing
/// alternative. Artwork comes from all contributors (size-selected).
pub fn merge_records(contributors: &[&ProviderRecord]) -> MetadataRecord {
    let mut record = MetadataRecord::empty();

    // Helper macro-free closures per field keep the rules readable.
    if let Some((value, provider, alternative)) = pick_string(contributors, |f| f.isrc.as_deref()) {
        record.fields.isrc = Some(value);
        record.provenance.isrc = Some(FieldProvenance { provider, alternative });
    }
    if let Some((value, provider, alternative)) = pick_string(contributors, |f| f.album.as_deref()) {
        record.fields.album = Some(value);
        record.provenance.album = Some(FieldProvenance { provider, alternative });
    }
    if let Some((value, provider, alternative)) = pick_string(contributors, |f| f.release_date.as_deref()) {
        record.fields.release_date = Some(value);
        record.provenance.release_date = Some(FieldProvenance { provider, alternative });
    }
    if let Some((value, provider, alternative)) = pick_string(contributors, |f| f.label.as_deref()) {
        record.fields.label = Some(value);
        record.provenance.label = Some(FieldProvenance { provider, alternative });
    }

    // Genres: first non-empty list wins.
    if let Some(winner) = contributors.iter().find(|record| !record.fields.genres.is_empty()) {
        let winner_normalised: Vec<String> = winner
            .fields
            .genres
            .iter()
            .map(|genre| normalize_name(genre))
            .collect();
        let alternative = contributors
            .iter()
            .filter(|record| !std::ptr::eq(**record, *winner) && !record.fields.genres.is_empty())
            .map(|record| record.fields.genres.join(", "))
            .find(|joined| {
                let normalised: Vec<String> = joined
                    .split(", ")
                    .map(normalize_name)
                    .collect();
                normalised != winner_normalised
            });
        record.fields.genres = winner.fields.genres.clone();
        record.provenance.genres = Some(FieldProvenance {
            provider: winner.provider.clone(),
            alternative,
        });
    }

    if let Some(winner) = contributors.iter().find(|record| record.fields.track_number.is_some()) {
        let value = winner.fields.track_number.expect("checked");
        let alternative = contributors
            .iter()
            .filter(|record| !std::ptr::eq(**record, *winner))
            .filter_map(|record| record.fields.track_number)
            .find(|other| *other != value)
            .map(|other| other.to_string());
        record.fields.track_number = Some(value);
        record.provenance.track_number = Some(FieldProvenance {
            provider: winner.provider.clone(),
            alternative,
        });
    }

    if let Some(winner) = contributors.iter().find(|record| record.fields.explicit.is_some()) {
        let value = winner.fields.explicit.expect("checked");
        let alternative = contributors
            .iter()
            .filter(|record| !std::ptr::eq(**record, *winner))
            .filter_map(|record| record.fields.explicit)
            .find(|other| *other != value)
            .map(|other| other.to_string());
        record.fields.explicit = Some(value);
        record.provenance.explicit = Some(FieldProvenance {
            provider: winner.provider.clone(),
            alternative,
        });
    }

    // MusicBrainz ids: MusicBrainz is the only source.
    if let Some(winner) = contributors
        .iter()
        .find(|record| record.provider == "musicbrainz" && record.fields.musicbrainz.is_some())
    {
        record.fields.musicbrainz = winner.fields.musicbrainz.clone();
        record.provenance.musicbrainz = Some(FieldProvenance {
            provider: winner.provider.clone(),
            alternative: None,
        });
    }

    // Artwork: every contributor's entries, size-selected.
    let mut artwork: Vec<ArtworkEntry> = Vec::new();
    for record in contributors {
        artwork.extend(record.fields.artwork.iter().cloned());
    }
    record.fields.artwork = select_artwork_sizes(&artwork);
    record.provenance.artwork = artwork_provenance(&record.fields.artwork);

    record
}

fn pick_string(
    contributors: &[&ProviderRecord],
    pick: impl Fn(&MetadataFields) -> Option<&str>,
) -> Option<(String, String, Option<String>)> {
    let winner = contributors.iter().find(|record| pick(&record.fields).is_some())?;
    let value = pick(&winner.fields).expect("checked").to_owned();
    let winner_normalised = normalize_name(&value);
    let alternative = contributors
        .iter()
        .filter(|record| !std::ptr::eq(**record, *winner))
        .filter_map(|record| pick(&record.fields))
        .find(|other| normalize_name(other) != winner_normalised)
        .map(str::to_owned);
    Some((value, winner.provider.clone(), alternative))
}

/// Provenance for the artwork field as a whole: first source wins the
/// `provider` slot; the other distinct sources are the alternative.
pub fn artwork_provenance(entries: &[ArtworkEntry]) -> Option<FieldProvenance> {
    let mut sources: Vec<String> = Vec::new();
    for entry in entries {
        if !sources.contains(&entry.source) {
            sources.push(entry.source.clone());
        }
    }
    let first = sources.first()?.clone();
    let alternative = if sources.len() > 1 {
        Some(sources[1..].join(", "))
    } else {
        None
    };
    Some(FieldProvenance {
        provider: first,
        alternative,
    })
}

/// Keep one artwork URL per size class (250 / 500 / 1200) when offered,
/// de-duplicated by URL; within a class the entry closest to the class
/// size wins (earliest on a tie, so provider precedence stands).
/// Unknown-width entries are kept one per kind, as offered. No image
/// bytes are involved anywhere here.
pub fn select_artwork_sizes(entries: &[ArtworkEntry]) -> Vec<ArtworkEntry> {
    let targets = [250_i64, 500, 1200];
    let mut deduped: Vec<ArtworkEntry> = Vec::new();
    for entry in entries {
        if !deduped.iter().any(|seen| seen.url == entry.url) {
            deduped.push(entry.clone());
        }
    }
    let class_of = |width: i64| -> usize {
        targets
            .iter()
            .enumerate()
            .min_by_key(|(_, target)| (**target - width).abs())
            .map(|(index, _)| index)
            .unwrap_or(0)
    };

    let mut picked: Vec<ArtworkEntry> = Vec::new();
    for (class, target) in targets.iter().enumerate() {
        let mut best: Option<&ArtworkEntry> = None;
        let mut best_distance = i64::MAX;
        for entry in deduped.iter().filter(|entry| entry.width.is_some()) {
            let width = entry.width.expect("sized");
            if class_of(width) != class {
                continue;
            }
            let distance = (width - *target).abs();
            if distance < best_distance {
                best = Some(entry);
                best_distance = distance;
            }
        }
        if let Some(entry) = best {
            picked.push(entry.clone());
        }
    }

    let mut seen_kinds: Vec<String> = Vec::new();
    for entry in deduped.iter().filter(|entry| entry.width.is_none()) {
        if !seen_kinds.contains(&entry.kind) {
            seen_kinds.push(entry.kind.clone());
            picked.push(entry.clone());
        }
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields_album(album: &str) -> MetadataFields {
        MetadataFields {
            album: Some(album.to_owned()),
            ..Default::default()
        }
    }

    fn record(provider: &str, title: &str, artist: &str, duration_ms: Option<i64>, fields: MetadataFields) -> ProviderRecord {
        ProviderRecord {
            provider: provider.to_owned(),
            title: Some(title.to_owned()),
            artist: Some(artist.to_owned()),
            duration_ms,
            fields,
        }
    }

    fn query() -> MetadataQuery {
        MetadataQuery {
            track_id: "yt:x".to_owned(),
            title: "Never Gonna Give You Up".to_owned(),
            artists: vec!["Rick Astley".to_owned()],
            duration_ms: Some(213_000),
            isrc: None,
        }
    }

    #[test]
    fn isrc_exact_match_is_strong_and_fuzzy_thresholds_apply() {
        let q = MetadataQuery {
            isrc: Some("GBARL-93-00135".to_owned()),
            ..query()
        };
        // Exact ISRC (case/hyphens aside) matches even with a wrong title.
        let other = record("deezer", "Different Song", "Nope", None, MetadataFields {
            isrc: Some("gbarl9300135".to_owned()),
            ..Default::default()
        });
        assert_eq!(match_query(&q, &other), Some(MatchKind::Isrc));

        // Fuzzy: title 8/9 similarity passes, artist 2/3 fails.
        let weak_artist = record("deezer", "Never Gonna Give You", "Rick", Some(213_000), MetadataFields::default());
        assert_eq!(match_query(&query(), &weak_artist), None);

        // Duration 3 s out passes, 3.5 s fails.
        let within = record("itunes", "Never Gonna Give You Up", "Rick Astley", Some(216_000), MetadataFields::default());
        assert_eq!(match_query(&query(), &within), Some(MatchKind::Fuzzy));
        let beyond = record("itunes", "Never Gonna Give You Up", "Rick Astley", Some(216_500), MetadataFields::default());
        assert_eq!(match_query(&query(), &beyond), None);

        // Unknown duration on either side does not block the fuzzy path.
        let no_duration = record("itunes", "Never Gonna Give You Up", "Rick Astley", None, MetadataFields::default());
        assert_eq!(match_query(&query(), &no_duration), Some(MatchKind::Fuzzy));

        // Version-marker guard: a live recording is not the studio query.
        let live = record("deezer", "Never Gonna Give You Up (Live)", "Rick Astley", Some(213_000), MetadataFields::default());
        assert_eq!(match_query(&query(), &live), None);
    }

    #[test]
    fn merge_uses_precedence_and_records_the_alternative() {
        let deezer = record("deezer", "Never Gonna Give You Up", "Rick Astley", Some(213_000), fields_album("Whenever You Need Somebody"));
        let itunes = record("itunes", "Never Gonna Give You Up", "Rick Astley", Some(213_000), fields_album("Ten Years of Pop"));
        let merged = merge_records(&[&deezer, &itunes]);
        assert_eq!(merged.fields.album.as_deref(), Some("Whenever You Need Somebody"));
        let provenance = merged.provenance.album.expect("provenance");
        assert_eq!(provenance.provider, "deezer");
        assert_eq!(provenance.alternative.as_deref(), Some("Ten Years of Pop"));

        // Same value after normalisation: no alternative recorded.
        let itunes_same = record("itunes", "Never Gonna Give You Up", "Rick Astley", Some(213_000), fields_album("whenever you need somebody!"));
        let merged = merge_records(&[&deezer, &itunes_same]);
        assert_eq!(merged.provenance.album.expect("provenance").alternative, None);
    }

    #[test]
    fn a_record_that_fails_the_anchor_supplies_nothing() {
        let q = query();
        let anchor = record("deezer", "Never Gonna Give You Up", "Rick Astley", Some(213_000), fields_album("Anchor Album"));
        let mut bad_fields = fields_album("Bad Album");
        bad_fields.label = Some("Bad Label".to_owned());
        let bad = record("lrcmux", "Totally Different Title Phrase", "Rick Astley", Some(213_000), bad_fields);
        let records = vec![anchor.clone(), bad.clone()];
        let matching: Vec<(usize, MatchKind)> = records
            .iter()
            .enumerate()
            .filter_map(|(index, record)| match_query(&q, record).map(|kind| (index, kind)))
            .collect();
        // The bad record does not even match the query.
        assert_eq!(matching.len(), 1);
        let chosen = contributors(&records, &matching, &anchor);
        let merged = merge_records(&chosen);
        assert_eq!(merged.fields.album.as_deref(), Some("Anchor Album"));
        assert_eq!(merged.fields.label, None);
    }

    #[test]
    fn anchor_prefers_isrc_then_agreement_then_provider_order() {
        let isrc_record = record("musicbrainz", "Never Gonna Give You Up", "Rick Astley", Some(213_000), MetadataFields {
            isrc: Some("GBARL9300135".to_owned()),
            ..Default::default()
        });
        let deezer = record("deezer", "Never Gonna Give You Up", "Rick Astley", Some(213_000), MetadataFields::default());
        let records = vec![deezer.clone(), isrc_record.clone()];
        let matching = vec![(0, MatchKind::Fuzzy), (1, MatchKind::Isrc)];
        let anchor = select_anchor(&records, &matching).expect("anchor");
        assert_eq!(anchor.provider, "musicbrainz");

        // Without ISRC evidence the earliest provider wins the tie.
        let matching = vec![(0, MatchKind::Fuzzy)];
        let records2 = vec![deezer];
        assert_eq!(select_anchor(&records2, &matching).expect("anchor").provider, "deezer");
    }

    #[test]
    fn artwork_keeps_one_per_size_class_and_dedupes() {
        let entry = |url: &str, width: i64, source: &str| ArtworkEntry {
            url: url.to_owned(),
            width: Some(width),
            kind: "Front".to_owned(),
            source: source.to_owned(),
        };
        let entries = vec![
            entry("a100", 100, "deezer"),
            entry("a250", 250, "deezer"),
            entry("a500", 500, "itunes"),
            entry("a1000", 1000, "deezer"),
            entry("a250", 250, "itunes"), // duplicate URL
            ArtworkEntry { url: "full".to_owned(), width: None, kind: "Front".to_owned(), source: "caa".to_owned() },
        ];
        let picked = select_artwork_sizes(&entries);
        let urls: Vec<&str> = picked.iter().map(|entry| entry.url.as_str()).collect();
        assert!(urls.contains(&"a250"), "{urls:?}");
        assert!(urls.contains(&"a500"), "{urls:?}");
        assert!(urls.contains(&"a1000"), "{urls:?}");
        assert!(urls.contains(&"full"), "{urls:?}");
        assert_eq!(urls.iter().filter(|url| **url == "a250").count(), 1);

        // Many usable URLs in one actual size class collapse to one.
        let same_size = vec![
            entry("x100", 100, "itunes"),
            entry("y100", 100, "itunes"),
            entry("z100", 100, "deezer"),
        ];
        assert_eq!(select_artwork_sizes(&same_size).len(), 1);
    }

    #[test]
    fn merged_record_never_carries_playback_critical_fields() {
        let record = MetadataRecord {
            fields: MetadataFields {
                album: Some("Album".to_owned()),
                ..Default::default()
            },
            provenance: MetadataProvenance::default(),
        };
        let json = serde_json::to_string(&record).expect("serializes");
        assert!(!json.contains("\"title\""), "{json}");
        assert!(!json.contains("\"duration\""), "{json}");
    }
}

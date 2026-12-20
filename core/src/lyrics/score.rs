//! Hard gates and the five-signal scoring model (DECISION #27, B4.1).
//!
//! Every weight, threshold and gate limit lives here as a named constant
//! and is pinned by tests; do not tune them without a new DECISION.

use serde::{Deserialize, Serialize};
use crate::lyrics::model::{compute_granularity, Lyrics, LyricsGranularity, ScoreBreakdown};
use crate::lyrics::text::{best_name_similarity, normalize_name, similarity, text_similarity};

/// G1: stated duration must be within this of the audio length.
pub const G1_DURATION_TOLERANCE_MS: i64 = 5_000;
/// G2: last line start must be at least this fraction of the audio length.
pub const G2_MIN_LAST_START_RATIO: f64 = 0.35;
/// G2/G5: last/any line start may run at most this far past the audio.
pub const G2_MAX_OVERRUN_MS: i64 = 3_000;
/// G3: minimum normalised title similarity when a title is returned.
pub const G3_MIN_TITLE_SIMILARITY: f64 = 0.80;
/// G3: minimum artist similarity against any credited artist.
pub const G3_MIN_ARTIST_SIMILARITY: f64 = 0.60;
/// G4: minimum non-empty lines.
pub const G4_MIN_NONEMPTY_LINES: usize = 4;
/// G5: at least this fraction of adjacent line starts strictly increase.
pub const G5_MIN_STRICTLY_INCREASING: f64 = 0.90;
/// Length signal (35): stated-duration difference bands, best first.
#[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
pub const LENGTH_MAX_POINTS: i64 = 35;
/// Timing-detail signal (25) by granularity.
pub const GRANULARITY_POINTS: [(LyricsGranularity, i64); 4] = [
    (LyricsGranularity::Syllable, 25),
    (LyricsGranularity::Word, 21),
    (LyricsGranularity::Line, 14),
    (LyricsGranularity::Static, 5),
];
/// Timing-plausibility signal starts here (timed lyrics only).
pub const TIMING_MAX_POINTS: i64 = 15;
/// Metadata signal (15) at full evidence.
#[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
pub const METADATA_MAX_POINTS: i64 = 15;
/// Consensus signal (10) at full agreement.
#[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
pub const CONSENSUS_MAX_POINTS: i64 = 10;
/// A candidate needs at least this total to win (or be runner-up).
pub const MIN_WINNING_TOTAL: i64 = 60;
/// Cap when no audio/metadata length is known, and for static text with
/// no stated duration at all.
pub const UNCAPPED_REASON_CAP: i64 = 55;
/// Top candidates within this many points are tied; chain order breaks it.
pub const TIE_BREAK_POINTS: i64 = 2;
/// Album match threshold for the +2 metadata points (pinned here).
pub const ALBUM_MATCH_SIMILARITY: f64 = 0.85;

/// Provider chain order (tie-break only). Unknown ids sort last.
pub const CHAIN_ORDER: [&str; 6] = ["ytm", "lrcred", "unison", "lrclib", "lrcmux", "plain"];

pub fn chain_order(provider: &str) -> usize {
    CHAIN_ORDER.iter().position(|known| *known == provider).unwrap_or(usize::MAX)
}

/// One lyrics query: who the track is and how long the audio is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LyricsQuery {
    pub track_id: String,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    /// Resolved stream duration when known.
    pub audio_ms: Option<i64>,
    /// Track metadata duration, the fallback until the stream is known.
    pub metadata_ms: Option<i64>,
}

impl LyricsQuery {
    /// The length gates and the length signal are judged against.
    pub fn effective_audio_ms(&self) -> Option<i64> {
        self.audio_ms.or(self.metadata_ms)
    }
}

/// One provider's candidate for a query.
#[derive(Debug, Clone, PartialEq)]
pub struct LyricsCandidate {
    pub provider: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub stated_duration_ms: Option<i64>,
    /// Set when the provider itself flags the track instrumental.
    pub instrumental: bool,
    pub lyrics: Lyrics,
}

impl LyricsCandidate {
    /// Normalised plain text of the candidate (consensus comparison).
    pub fn plain_text(&self) -> String {
        crate::lyrics::text::plain_text(&self.lyrics.lines)
    }
}

/// Why a candidate was rejected (recorded for the fan-out log line).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    G1Duration,
    G2LastLine,
    G3Title,
    G3Artist,
    G4TooFewLines,
    G4Placeholder,
    G4BrokenText,
    G5Timestamps,
}

impl RejectReason {
    pub fn as_str(self) -> &'static str {
        match self {
            RejectReason::G1Duration => "G1 duration",
            RejectReason::G2LastLine => "G2 last line",
            RejectReason::G3Title => "G3 title",
            RejectReason::G3Artist => "G3 artist",
            RejectReason::G4TooFewLines => "G4 too few lines",
            RejectReason::G4Placeholder => "G4 placeholder",
            RejectReason::G4BrokenText => "G4 broken text",
            RejectReason::G5Timestamps => "G5 timestamps",
        }
    }
}

const PLACEHOLDERS: [&str; 6] = [
    "lyrics not available",
    "no lyrics available",
    "lyrics unavailable",
    "no lyrics found",
    "lyrics not found",
    "instrumental only",
];

/// The hard gates. `Err(reason)` rejects the candidate outright.
pub fn check_gates(query: &LyricsQuery, candidate: &LyricsCandidate) -> Result<(), RejectReason> {
    let audio_ms = query.effective_audio_ms();
    let lyrics = &candidate.lyrics;

    // G1: stated duration against the audio length.
    if let (Some(stated), Some(audio)) = (candidate.stated_duration_ms, audio_ms) {
        if (stated - audio).abs() > G1_DURATION_TOLERANCE_MS {
            return Err(RejectReason::G1Duration);
        }
    }

    let timed_starts: Vec<i64> = lyrics.lines.iter().filter_map(|line| line.start_ms).collect();
    let is_timed = !timed_starts.is_empty();

    // G2: timed lyrics must span a plausible part of the audio.
    if is_timed {
        if let Some(audio) = audio_ms {
            if let Some(last) = timed_starts.iter().max() {
                if *last > audio + G2_MAX_OVERRUN_MS
                    || (*last as f64) < G2_MIN_LAST_START_RATIO * audio as f64
                {
                    return Err(RejectReason::G2LastLine);
                }
            }
        }
    }

    // G3: returned metadata must match the query.
    if let Some(title) = &candidate.title {
        if similarity(title, &query.title) < G3_MIN_TITLE_SIMILARITY {
            return Err(RejectReason::G3Title);
        }
        // Version-marker guard (#29/#32): a "(Live)" candidate does not
        // match a plain studio query however similar the base title.
        if crate::lyrics::text::version_marker_mismatch(title, &query.title) {
            return Err(RejectReason::G3Title);
        }
    }
    if let Some(artist) = &candidate.artist {
        if best_name_similarity(artist, &query.artists) < G3_MIN_ARTIST_SIMILARITY {
            return Err(RejectReason::G3Artist);
        }
    }

    // G4: enough real lines; an instrumental flag covers the empty case.
    if !candidate.instrumental && !lyrics.instrumental {
        if lyrics.non_empty_line_count() < G4_MIN_NONEMPTY_LINES {
            return Err(RejectReason::G4TooFewLines);
        }
        let text = normalize_name(&candidate.plain_text());
        if PLACEHOLDERS.iter().any(|placeholder| text.contains(placeholder)) {
            return Err(RejectReason::G4Placeholder);
        }
        if crate::lyrics::text::has_broken_lyric_text(&candidate.plain_text()) {
            return Err(RejectReason::G4BrokenText);
        }
    }

    // G5: timestamps sane.
    if is_timed {
        let mut pairs = 0usize;
        let mut increasing = 0usize;
        let mut non_decreasing = true;
        for window in timed_starts.windows(2) {
            pairs += 1;
            if window[1] < window[0] {
                non_decreasing = false;
            }
            if window[1] > window[0] {
                increasing += 1;
            }
        }
        if !non_decreasing {
            return Err(RejectReason::G5Timestamps);
        }
        if pairs > 0 && (increasing as f64 / pairs as f64) < G5_MIN_STRICTLY_INCREASING {
            return Err(RejectReason::G5Timestamps);
        }
        if let Some(audio) = audio_ms {
            if timed_starts.iter().any(|start| *start > audio + G2_MAX_OVERRUN_MS) {
                return Err(RejectReason::G5Timestamps);
            }
        }
    }

    Ok(())
}

fn length_points(query: &LyricsQuery, candidate: &LyricsCandidate, audio_ms: Option<i64>) -> i64 {
    if let (Some(stated), Some(audio)) = (candidate.stated_duration_ms, audio_ms) {
        let diff = (stated - audio).abs();
        return match diff {
            0..=1_000 => 35,
            1_001..=2_000 => 30,
            2_001..=3_000 => 24,
            3_001..=5_000 => 14,
            _ => 0,
        };
    }
    let lyrics = &candidate.lyrics;
    let timed = !lyrics.lines.iter().all(|line| line.start_ms.is_none());
    if timed {
        if let (Some(audio), Some(last)) = (audio_ms, lyrics.last_start_ms()) {
            if audio > 0 {
                let ratio = last as f64 / audio as f64;
                return match ratio {
                    r if r >= 0.70 => 24,
                    r if r >= 0.50 => 16,
                    r if r >= 0.35 => 8,
                    _ => 0,
                };
            }
        }
    }
    // Static text with no stated duration gets 0 (and is capped below).
    let _ = query;
    0
}

fn granularity_points(lyrics: &Lyrics) -> i64 {
    let level = compute_granularity(&lyrics.lines);
    GRANULARITY_POINTS
        .iter()
        .find(|(candidate_level, _)| *candidate_level == level)
        .map(|(_, points)| *points)
        .unwrap_or(5)
}

fn timing_points(candidate: &LyricsCandidate, audio_ms: Option<i64>) -> i64 {
    let lyrics = &candidate.lyrics;
    let starts: Vec<i64> = lyrics.lines.iter().filter_map(|line| line.start_ms).collect();
    if starts.is_empty() {
        return 0;
    }
    let mut points: i64 = TIMING_MAX_POINTS;

    // -3 for each 5% of lines out of order.
    let pairs = starts.len().saturating_sub(1);
    if pairs > 0 {
        let out_of_order = starts.windows(2).filter(|w| w[1] < w[0]).count();
        let fraction = out_of_order as f64 / pairs as f64;
        let increments = (fraction / 0.05).floor() as i64;
        points -= 3 * increments;
    }

    // -15 if identical timestamps repeat across more than 30% of lines.
    {
        let mut unique = starts.clone();
        unique.sort_unstable();
        unique.dedup();
        let repeated_fraction =
            (starts.len() - unique.len()) as f64 / starts.len() as f64;
        if repeated_fraction > 0.30 {
            points -= 15;
        }
    }

    // -5 if lines per minute fall outside 2..=40.
    let duration_ms = audio_ms
        .filter(|audio| *audio > 0)
        .or_else(|| starts.iter().max().copied());
    if let Some(duration) = duration_ms {
        if duration > 0 {
            let lines_per_minute = starts.len() as f64 / (duration as f64 / 60_000.0);
            if !(2.0..=40.0).contains(&lines_per_minute) {
                points -= 5;
            }
        }
    }

    // Up to -5 for word timings more than 500 ms outside their line.
    let mut violations: i64 = 0;
    for line in &lyrics.lines {
        if let Some(line_start) = line.start_ms {
            for word in &line.words {
                if word.start_ms < line_start - 500 {
                    violations += 1;
                }
                if let Some(line_end) = line.end_ms {
                    if word.end_ms > line_end + 500 {
                        violations += 1;
                    }
                }
            }
        }
    }
    points -= violations.min(5);

    points.max(0)
}

fn metadata_points(query: &LyricsQuery, candidate: &LyricsCandidate) -> i64 {
    let mut points: f64 = 0.0;

    // Title: 7 / 6 / 4 by similarity band; missing counts half (3.5).
    match &candidate.title {
        Some(title) => {
            let sim = similarity(title, &query.title);
            points += if sim >= 0.95 {
                7.0
            } else if sim >= 0.90 {
                6.0
            } else if sim >= 0.80 {
                4.0
            } else {
                0.0
            };
        }
        None => points += 3.5,
    }

    // Artist: 6 / 3; missing counts half (3).
    match &candidate.artist {
        Some(artist) => {
            let sim = best_name_similarity(artist, &query.artists);
            points += if sim >= 0.90 {
                6.0
            } else if sim >= 0.60 {
                3.0
            } else {
                0.0
            };
        }
        None => points += 3.0,
    }

    // Album: a match adds 2; missing on either side counts half (1).
    match (&candidate.album, &query.album) {
        (Some(candidate_album), Some(query_album)) => {
            if similarity(candidate_album, query_album) >= ALBUM_MATCH_SIMILARITY {
                points += 2.0;
            }
        }
        _ => points += 1.0,
    }

    // Whole numbers: round half up (no metadata at all therefore gets 8).
    points.round() as i64
}

fn consensus_points(candidate: &LyricsCandidate, others_passing: &[&LyricsCandidate]) -> i64 {
    if others_passing.is_empty() {
        return 5;
    }
    let text = candidate.plain_text();
    let best = others_passing
        .iter()
        .map(|other| text_similarity(&text, &other.plain_text()))
        .fold(0.0_f64, f64::max);
    match best {
        r if r >= 0.90 => 10,
        r if r >= 0.75 => 7,
        r if r >= 0.50 => 3,
        _ => 0,
    }
}

/// A candidate with its score (gates already passed).
#[derive(Debug, Clone, PartialEq)]
pub struct ScoredCandidate {
    pub candidate: LyricsCandidate,
    pub breakdown: ScoreBreakdown,
}

/// What selection decided.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)] // in-memory fan-out result; boxing would clutter every match
pub enum Selection {
    Won {
        winner: ScoredCandidate,
        runner_up: Option<ScoredCandidate>,
    },
    /// Every candidate was flagged instrumental: a valid no-lyrics result.
    Instrumental,
    NoLyrics {
        /// (provider, reason) for every rejected candidate.
        rejected: Vec<(String, RejectReason)>,
        /// Candidates that passed the gates but scored below the minimum.
        below_minimum: usize,
    },
}

/// Score every gate-passing candidate. `others` for consensus are the
/// gate-passing candidates from different providers.
fn score_passing(
    query: &LyricsQuery,
    passing: &[LyricsCandidate],
) -> Vec<ScoredCandidate> {
    let audio_ms = query.effective_audio_ms();
    passing
        .iter()
        .map(|candidate| {
            let others: Vec<&LyricsCandidate> = passing
                .iter()
                .filter(|other| other.provider != candidate.provider)
                .collect();
            let length = length_points(query, candidate, audio_ms);
            let granularity = granularity_points(&candidate.lyrics);
            let timing = timing_points(candidate, audio_ms);
            let metadata = metadata_points(query, candidate);
            let consensus = consensus_points(candidate, &others);
            let mut total = length + granularity + timing + metadata + consensus;

            // Caps: no known audio length at all, and static text with no
            // stated duration, cannot exceed 55.
            let static_without_stated = candidate.stated_duration_ms.is_none()
                && candidate.lyrics.lines.iter().all(|line| line.start_ms.is_none());
            if audio_ms.is_none() || static_without_stated {
                total = total.min(UNCAPPED_REASON_CAP);
            }

            ScoredCandidate {
                candidate: candidate.clone(),
                breakdown: ScoreBreakdown {
                    total,
                    length,
                    granularity,
                    timing,
                    metadata,
                    consensus,
                },
            }
        })
        .collect()
}

/// Gates + scoring + selection over one fan-out's candidates.
pub fn select(query: &LyricsQuery, candidates: &[LyricsCandidate]) -> (Selection, Vec<ScoredCandidate>) {
    let mut passing: Vec<LyricsCandidate> = Vec::new();
    let mut rejected: Vec<(String, RejectReason)> = Vec::new();
    for candidate in candidates {
        match check_gates(query, candidate) {
            Ok(()) => passing.push(candidate.clone()),
            Err(reason) => rejected.push((candidate.provider.clone(), reason)),
        }
    }

    // An instrumental flag agreed by the candidates is a valid result.
    if !candidates.is_empty()
        && candidates
            .iter()
            .all(|candidate| candidate.instrumental || candidate.lyrics.instrumental)
    {
        return (Selection::Instrumental, Vec::new());
    }

    let mut scored = score_passing(query, &passing);
    let eligible: Vec<&ScoredCandidate> = scored
        .iter()
        .filter(|item| item.breakdown.total >= MIN_WINNING_TOTAL)
        .collect();

    if eligible.is_empty() {
        // YouTube Music returns lyrics for the exact video id, so its
        // plain text is bound to this track. Static text cannot earn
        // timing/length points and therefore stays under the general
        // winning minimum; accept the best gate-passing bound candidate.
        if let Some(bound) = scored
            .iter()
            .filter(|item| item.candidate.provider == "ytm")
            .max_by_key(|item| item.breakdown.total)
            .cloned()
        {
            return (
                Selection::Won {
                    winner: bound,
                    runner_up: None,
                },
                std::mem::take(&mut scored),
            );
        }
        let below_minimum = scored.len();
        return (
            Selection::NoLyrics {
                rejected,
                below_minimum,
            },
            std::mem::take(&mut scored),
        );
    }

    let best_total = eligible.iter().map(|item| item.breakdown.total).max().unwrap_or(0);
    // Within TIE_BREAK_POINTS of the best is a tie: chain order decides.
    let tied: Vec<&ScoredCandidate> = eligible
        .iter()
        .filter(|item| item.breakdown.total >= best_total - TIE_BREAK_POINTS)
        .copied()
        .collect();
    let winner = tied
        .iter()
        .copied()
        .min_by(|a, b| {
            chain_order(&a.candidate.provider)
                .cmp(&chain_order(&b.candidate.provider))
                .then_with(|| b.breakdown.total.cmp(&a.breakdown.total))
        })
        .expect("eligible is non-empty")
        .clone();

    // Runner-up: the best remaining eligible candidate by total, then chain.
    let mut contenders: Vec<ScoredCandidate> = eligible
        .iter()
        .filter(|item| item.candidate != winner.candidate)
        .map(|item| (*item).clone())
        .collect();
    contenders.sort_by(|a, b| {
        b.breakdown
            .total
            .cmp(&a.breakdown.total)
            .then_with(|| chain_order(&a.candidate.provider).cmp(&chain_order(&b.candidate.provider)))
    });
    let runner_up = contenders.into_iter().next();

    (
        Selection::Won {
            winner,
            runner_up,
        },
        scored,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::model::{LyricsLine, LyricsProvenance};

    const AUDIO: i64 = 213_000;

    fn provenance(provider: &str) -> LyricsProvenance {
        LyricsProvenance {
            provider: provider.to_owned(),
            provider_duration_ms: Some(AUDIO),
            retrieved_at: 1_700_000_000,
            attribution: format!("{provider} (example.test)"),
        }
    }

    fn timed_lyrics(provider: &str, stated_ms: Option<i64>, total_lines: usize, last_start: i64) -> Lyrics {
        // Evenly spaced line starts from 10 s to `last_start`.
        let mut lines = Vec::new();
        for index in 0..total_lines {
            let start = if total_lines <= 1 {
                last_start
            } else {
                10_000 + (last_start - 10_000) * index as i64 / (total_lines - 1) as i64
            };
            lines.push(LyricsLine {
                start_ms: Some(start),
                end_ms: Some(start + 1_000),
                text: format!("line {index} of the song"),
                words: vec![],
            });
        }
        Lyrics::new(lines, Some("en".to_owned()), false, provenance(provider))
            .with_score(ScoreBreakdown { total: 0, length: 0, granularity: 0, timing: 0, metadata: 0, consensus: 0 })
            .clone_with_duration(stated_ms)
    }

    trait CloneWithDuration {
        fn clone_with_duration(self, stated_ms: Option<i64>) -> Lyrics;
    }
    impl CloneWithDuration for Lyrics {
        fn clone_with_duration(mut self, stated_ms: Option<i64>) -> Lyrics {
            self.provenance.provider_duration_ms = stated_ms;
            self
        }
    }

    fn query() -> LyricsQuery {
        LyricsQuery {
            track_id: "yt:dQw4w9WgXcQ".to_owned(),
            title: "Never Gonna Give You Up".to_owned(),
            artists: vec!["Rick Astley".to_owned()],
            album: Some("Whenever You Need Somebody".to_owned()),
            audio_ms: Some(AUDIO),
            metadata_ms: None,
        }
    }

    fn candidate(provider: &str, stated_ms: Option<i64>, lyrics: Lyrics) -> LyricsCandidate {
        LyricsCandidate {
            provider: provider.to_owned(),
            title: Some("Never Gonna Give You Up".to_owned()),
            artist: Some("Rick Astley".to_owned()),
            album: Some("Whenever You Need Somebody".to_owned()),
            stated_duration_ms: stated_ms,
            instrumental: false,
            lyrics,
        }
    }

    #[test]
    fn gates_reject_each_failure() {
        let q = query();

        // G1: stated duration 10 s out.
        let wrong_length = candidate("lrclib", Some(AUDIO + 10_000), timed_lyrics("lrclib", Some(AUDIO), 10, 200_000));
        assert_eq!(check_gates(&q, &wrong_length), Err(RejectReason::G1Duration));

        // G2: last line at 10% of the audio.
        let short = candidate("lrclib", None, timed_lyrics("lrclib", None, 10, 20_000));
        assert_eq!(check_gates(&q, &short), Err(RejectReason::G2LastLine));

        // G3 title / artist.
        let mut bad_title = candidate("lrclib", None, timed_lyrics("lrclib", None, 10, 200_000));
        bad_title.title = Some("Completely Different".to_owned());
        assert_eq!(check_gates(&q, &bad_title), Err(RejectReason::G3Title));
        // Version-marker guard: same base title, different recording.
        let mut live_title = candidate("lrclib", None, timed_lyrics("lrclib", None, 10, 200_000));
        live_title.title = Some(format!("{} (Live)", q.title));
        assert_eq!(check_gates(&q, &live_title), Err(RejectReason::G3Title));
        let mut bad_artist = candidate("lrclib", None, timed_lyrics("lrclib", None, 10, 200_000));
        bad_artist.artist = Some("Someone Else".to_owned());
        assert_eq!(check_gates(&q, &bad_artist), Err(RejectReason::G3Artist));

        // G4: too few lines / placeholder.
        let few = candidate("lrclib", None, timed_lyrics("lrclib", None, 2, 200_000));
        assert_eq!(check_gates(&q, &few), Err(RejectReason::G4TooFewLines));
        let mut placeholder = candidate("lrclib", None, timed_lyrics("lrclib", None, 10, 200_000));
        for line in &mut placeholder.lyrics.lines {
            line.text = "Lyrics not available".to_owned();
        }
        assert_eq!(check_gates(&q, &placeholder), Err(RejectReason::G4Placeholder));

        // G5: decreasing timestamps.
        let mut decreasing = candidate("lrclib", None, timed_lyrics("lrclib", None, 10, 200_000));
        decreasing.lyrics.lines[3].start_ms = Some(1);
        assert_eq!(check_gates(&q, &decreasing), Err(RejectReason::G5Timestamps));
    }

    #[test]
    fn length_signal_bands() {
        let q = query();
        for (diff, expected) in [(0, 35), (1_000, 35), (1_900, 30), (2_900, 24), (4_900, 14)] {
            let cand = candidate("lrclib", Some(AUDIO + diff), timed_lyrics("lrclib", None, 10, 200_000));
            let points = length_points(&q, &cand, Some(AUDIO));
            assert_eq!(points, expected, "diff {diff}");
        }
        // No stated duration, timed: ratio bands.
        let cand = candidate("lrclib", None, timed_lyrics("lrclib", None, 10, 180_000));
        assert_eq!(length_points(&q, &cand, Some(AUDIO)), 24);
        let cand = candidate("lrclib", None, timed_lyrics("lrclib", None, 10, 120_000));
        assert_eq!(length_points(&q, &cand, Some(AUDIO)), 16);
    }

    #[test]
    fn metadata_missing_everything_scores_eight() {
        let bare = LyricsCandidate {
            provider: "plain".to_owned(),
            title: None,
            artist: None,
            album: None,
            stated_duration_ms: None,
            instrumental: false,
            lyrics: timed_lyrics("plain", None, 10, 200_000),
        };
        assert_eq!(metadata_points(&query(), &bare), 8);
    }

    #[test]
    fn two_agreeing_candidates_beat_a_length_perfect_outlier() {
        let q = query();
        // Two providers return the same text (with a stated duration 2 s out:
        // 30 length points each); a third is length-perfect (35) but its
        // text agrees with nobody (consensus 0): 84 beats 79.
        let agreed_a = candidate("lrclib", Some(AUDIO - 2_000), timed_lyrics("lrclib", None, 10, 200_000));
        let agreed_b = candidate("lrcmux", Some(AUDIO - 2_000), timed_lyrics("lrcmux", None, 10, 200_000));
        let mut outlier_lyrics = timed_lyrics("unison", None, 10, 200_000);
        for (index, line) in outlier_lyrics.lines.iter_mut().enumerate() {
            line.text = format!("zx{index} qqq");
        }
        outlier_lyrics.granularity = LyricsGranularity::Line;
        let outlier = candidate("unison", Some(AUDIO), outlier_lyrics);

        let (selection, scored) = select(&q, &[outlier.clone(), agreed_a.clone(), agreed_b.clone()]);
        let Selection::Won { winner, .. } = selection else {
            panic!("expected a winner");
        };
        assert_eq!(winner.candidate.provider, "lrclib");
        let winner_score = scored.iter().find(|s| s.candidate.provider == "lrclib").unwrap();
        let outlier_score = scored.iter().find(|s| s.candidate.provider == "unison").unwrap();
        assert_eq!(winner_score.breakdown.consensus, 10);
        assert_eq!(outlier_score.breakdown.consensus, 0);
        assert!(winner_score.breakdown.total > outlier_score.breakdown.total);
    }

    #[test]
    fn wrong_edit_is_rejected_and_static_without_length_never_wins() {
        let q = query();
        // A longer edit: stated duration fails G1.
        let edit = candidate("lrclib", Some(AUDIO + 60_000), timed_lyrics("lrclib", None, 10, 260_000));
        let (selection, _) = select(&q, &[edit]);
        assert!(matches!(selection, Selection::NoLyrics { .. }), "got {selection:?}");

        // Static text, no stated duration: capped below the minimum.
        let mut static_lyrics = timed_lyrics("plain", None, 10, 200_000);
        for line in &mut static_lyrics.lines {
            line.start_ms = None;
            line.end_ms = None;
        }
        static_lyrics.granularity = LyricsGranularity::Static;
        let plain = candidate("plain", None, static_lyrics);
        let (selection, scored) = select(&q, &[plain]);
        assert!(matches!(selection, Selection::NoLyrics { .. }));
        assert!(scored[0].breakdown.total <= UNCAPPED_REASON_CAP);
    }

    #[test]
    fn tie_is_broken_by_chain_order_and_minimum_is_sixty() {
        let q = query();
        // Identical candidates from lrcmux and lrclib: lrclib is earlier in
        // the chain. Same text also gives both full consensus.
        let from_lrcmux = candidate("lrcmux", Some(AUDIO), timed_lyrics("lrcmux", None, 10, 200_000));
        let from_lrclib = candidate("lrclib", Some(AUDIO), timed_lyrics("lrclib", None, 10, 200_000));
        let (selection, _) = select(&q, &[from_lrcmux, from_lrclib]);
        let Selection::Won { winner, runner_up } = selection else {
            panic!("expected a winner");
        };
        assert_eq!(winner.candidate.provider, "lrclib");
        assert_eq!(runner_up.expect("runner").candidate.provider, "lrcmux");

        // A weak candidate (static, timed-gate-free) scoring under 60 loses.
        let mut weak = timed_lyrics("plain", None, 10, 200_000);
        for line in &mut weak.lines {
            line.start_ms = None;
            line.end_ms = None;
        }
        weak.granularity = LyricsGranularity::Static;
        let mut weak_candidate = candidate("plain", Some(AUDIO), weak);
        weak_candidate.title = None;
        weak_candidate.artist = None;
        weak_candidate.album = None;
        let (selection, scored) = select(&q, &[weak_candidate]);
        assert!(scored[0].breakdown.total < MIN_WINNING_TOTAL, "got {:?}", scored[0].breakdown);
        assert!(matches!(selection, Selection::NoLyrics { below_minimum: 1, .. }));
    }

    #[test]
    fn bound_ytm_plain_lyrics_win_below_the_general_minimum() {
        let q = query();
        let mut static_lyrics = timed_lyrics("ytm", None, 10, 200_000);
        for line in &mut static_lyrics.lines {
            line.start_ms = None;
            line.end_ms = None;
        }
        static_lyrics.granularity = LyricsGranularity::Static;
        let mut bound = candidate("ytm", None, static_lyrics);
        bound.artist = None;
        bound.album = None;
        let (selection, scored) = select(&q, &[bound]);
        assert!(scored[0].breakdown.total < MIN_WINNING_TOTAL);
        let Selection::Won { winner, runner_up } = selection else {
            panic!("expected bound ytm lyrics to win");
        };
        assert_eq!(winner.candidate.provider, "ytm");
        assert!(runner_up.is_none());
    }

    #[test]
    fn agreeing_instrumental_is_a_valid_no_lyrics_result() {
        let q = query();
        let mut a = candidate("lrclib", None, timed_lyrics("lrclib", None, 10, 200_000));
        a.instrumental = true;
        a.lyrics.instrumental = true;
        a.lyrics.lines.clear();
        let mut b = a.clone();
        b.provider = "lrcmux".to_owned();
        let (selection, _) = select(&q, &[a, b]);
        assert_eq!(selection, Selection::Instrumental);
    }

    #[test]
    fn no_audio_length_known_caps_the_total() {
        let mut q = query();
        q.audio_ms = None;
        q.metadata_ms = None;
        let cand = candidate("unison", Some(AUDIO), timed_lyrics("unison", None, 10, 200_000));
        let (_selection, scored) = select(&q, &[cand]);
        assert!(scored[0].breakdown.total <= UNCAPPED_REASON_CAP);
    }
}

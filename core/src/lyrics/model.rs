//! The lyrics model (DECISION #28, B4.2).
//!
//! One plain serde value carries all four timing levels — syllable, word,
//! line, static text — with the highest level present recorded explicitly.
//! No lifetimes, no generics: this is the shape later reviewed and frozen
//! at B7, so it has to be representable from the start rather than grow a
//! breaking change when a provider first supplies syllable timing.

use serde::{Deserialize, Serialize};

/// The finest timing detail present in a [`Lyrics`] value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricsGranularity {
    Syllable,
    Word,
    Line,
    Static,
}

impl LyricsGranularity {
    pub fn as_str(self) -> &'static str {
        match self {
            LyricsGranularity::Syllable => "syllable",
            LyricsGranularity::Word => "word",
            LyricsGranularity::Line => "line",
            LyricsGranularity::Static => "static",
        }
    }
}

/// One timed fragment inside a word.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricsSyllable {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

/// One timed word inside a line; may carry syllable fragments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricsWord {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub syllables: Vec<LyricsSyllable>,
}

/// One line. `start_ms` is `None` for static text; `words` is empty below
/// word granularity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricsLine {
    pub start_ms: Option<i64>,
    pub end_ms: Option<i64>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<LyricsWord>,
}

/// Where a lyrics value came from. Attribution names the provider and its
/// host; a full URL is never stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricsProvenance {
    pub provider: String,
    pub provider_duration_ms: Option<i64>,
    pub retrieved_at: i64,
    pub attribution: String,
}

/// The five scoring signals plus the total, as whole numbers (DECISION
/// #27). Stored with the winner so a choice stays explainable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoreBreakdown {
    pub total: i64,
    pub length: i64,
    pub granularity: i64,
    pub timing: i64,
    pub metadata: i64,
    pub consensus: i64,
}

/// A lyrics value at one granularity: plain data, no lifetimes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lyrics {
    pub granularity: LyricsGranularity,
    pub language: Option<String>,
    pub instrumental: bool,
    pub lines: Vec<LyricsLine>,
    pub provenance: LyricsProvenance,
    pub score: Option<ScoreBreakdown>,
}

/// The highest timing level actually present in `lines`.
pub fn compute_granularity(lines: &[LyricsLine]) -> LyricsGranularity {
    fn rank(level: LyricsGranularity) -> u8 {
        match level {
            LyricsGranularity::Static => 0,
            LyricsGranularity::Line => 1,
            LyricsGranularity::Word => 2,
            LyricsGranularity::Syllable => 3,
        }
    }
    let mut level = LyricsGranularity::Static;
    let mut raise = |candidate: LyricsGranularity| {
        if rank(candidate) > rank(level) {
            level = candidate;
        }
    };
    for line in lines {
        if line.start_ms.is_some() {
            raise(LyricsGranularity::Line);
        }
        for word in &line.words {
            raise(LyricsGranularity::Word);
            if !word.syllables.is_empty() {
                return LyricsGranularity::Syllable;
            }
        }
    }
    level
}

impl Lyrics {
    pub fn new(
        lines: Vec<LyricsLine>,
        language: Option<String>,
        instrumental: bool,
        provenance: LyricsProvenance,
    ) -> Self {
        let granularity = compute_granularity(&lines);
        Self {
            granularity,
            language,
            instrumental,
            lines,
            provenance,
            score: None,
        }
    }

    pub fn with_score(mut self, score: ScoreBreakdown) -> Self {
        self.score = Some(score);
        self
    }

    /// Start of the last timed line, if any line is timed.
    pub fn last_start_ms(&self) -> Option<i64> {
        self.lines.iter().filter_map(|line| line.start_ms).max()
    }

    /// Non-empty line count (the G4 gate counts these).
    pub fn non_empty_line_count(&self) -> usize {
        self.lines.iter().filter(|line| !line.text.trim().is_empty()).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provenance() -> LyricsProvenance {
        LyricsProvenance {
            provider: "lrclib".to_owned(),
            provider_duration_ms: Some(213_000),
            retrieved_at: 1_700_000_000,
            attribution: "LRCLIB (lrclib.net)".to_owned(),
        }
    }

    fn static_lyrics() -> Lyrics {
        Lyrics::new(
            vec![
                LyricsLine { start_ms: None, end_ms: None, text: "first".to_owned(), words: vec![] },
                LyricsLine { start_ms: None, end_ms: None, text: "second".to_owned(), words: vec![] },
            ],
            Some("en".to_owned()),
            false,
            provenance(),
        )
    }

    fn word_lyrics() -> Lyrics {
        Lyrics::new(
            vec![LyricsLine {
                start_ms: Some(1_000),
                end_ms: Some(3_000),
                text: "hello world".to_owned(),
                words: vec![
                    LyricsWord { start_ms: 1_000, end_ms: 1_900, text: "hello".to_owned(), syllables: vec![] },
                    LyricsWord { start_ms: 2_000, end_ms: 3_000, text: "world".to_owned(), syllables: vec![] },
                ],
            }],
            None,
            false,
            provenance(),
        )
    }

    #[test]
    fn round_trips_at_all_four_levels() {
        // Static.
        let value = static_lyrics();
        assert_eq!(value.granularity, LyricsGranularity::Static);
        let json = serde_json::to_string(&value).expect("serializes");
        let back: Lyrics = serde_json::from_str(&json).expect("parses");
        assert_eq!(back, value);

        // Line.
        let mut value = static_lyrics();
        value.lines[0].start_ms = Some(500);
        value.lines[0].end_ms = Some(1_500);
        value.lines[1].start_ms = Some(1_600);
        value.granularity = LyricsGranularity::Line;
        let json = serde_json::to_string(&value).expect("serializes");
        let back: Lyrics = serde_json::from_str(&json).expect("parses");
        assert_eq!(back, value);
        assert_eq!(back.last_start_ms(), Some(1_600));

        // Word: every timing value survives.
        let value = word_lyrics();
        assert_eq!(value.granularity, LyricsGranularity::Word);
        let json = serde_json::to_string(&value).expect("serializes");
        let back: Lyrics = serde_json::from_str(&json).expect("parses");
        assert_eq!(back, value);
        assert_eq!(back.lines[0].words[0].start_ms, 1_000);
        assert_eq!(back.lines[0].words[1].end_ms, 3_000);

        // Syllable.
        let mut value = word_lyrics();
        value.lines[0].words[0].syllables = vec![
            LyricsSyllable { start_ms: 1_000, end_ms: 1_400, text: "hel".to_owned() },
            LyricsSyllable { start_ms: 1_400, end_ms: 1_900, text: "lo".to_owned() },
        ];
        value.granularity = LyricsGranularity::Syllable;
        let json = serde_json::to_string(&value).expect("serializes");
        let back: Lyrics = serde_json::from_str(&json).expect("parses");
        assert_eq!(back, value);
        assert_eq!(back.lines[0].words[0].syllables[1].text, "lo");

        // The score breakdown and provenance attribution round-trip too.
        let value = word_lyrics().with_score(ScoreBreakdown {
            total: 88,
            length: 35,
            granularity: 21,
            timing: 15,
            metadata: 7,
            consensus: 10,
        });
        let json = serde_json::to_string(&value).expect("serializes");
        let back: Lyrics = serde_json::from_str(&json).expect("parses");
        assert_eq!(back, value);
        assert_eq!(back.provenance.attribution, "LRCLIB (lrclib.net)");
        assert!(!json.contains("http"), "no full URL is stored: {json}");
    }

    #[test]
    fn granularity_is_the_highest_present() {
        assert_eq!(compute_granularity(&[]), LyricsGranularity::Static);
        assert_eq!(static_lyrics().granularity, LyricsGranularity::Static);
        assert_eq!(word_lyrics().granularity, LyricsGranularity::Word);
    }
}

//! Name/text normalisation and similarity (DECISIONS #27/#29, shared).
//!
//! Simple and dependency-free: lowercase, strip bracketed and "feat."
//! suffixes and punctuation, collapse spaces; non-Latin text is kept
//! as it is. Similarity is Dice over normalised word tokens.

use std::collections::HashSet;

/// Normalise one title/artist string for comparison.
pub fn normalize_name(input: &str) -> String {
    let lowered = input.to_lowercase();
    // Cut "feat." / "featuring" / "ft." suffixes (before bracket removal,
    // so "(feat. X)" disappears with the brackets too; a bare trailing
    // "feat. X" outside brackets is cut here).
    let lowered = cut_feat_suffix(&lowered);
    let mut out = String::with_capacity(lowered.len());
    let mut depth: i32 = 0;
    for ch in lowered.chars() {
        match ch {
            '[' | '(' | '{' => depth += 1,
            ']' | ')' | '}' => depth = (depth - 1).max(0),
            _ if depth == 0 => {
                // Punctuation separates words; letters/digits (including
                // non-Latin) are kept.
                if ch.is_alphanumeric() {
                    out.push(ch);
                } else if !out.ends_with(' ') && !out.is_empty() {
                    out.push(' ');
                }
            }
            _ => {}
        }
    }
    collapse_spaces(&out)
}

fn cut_feat_suffix(lowered: &str) -> String {
    for marker in [" feat.", " feat ", " featuring ", " ft.", " ft "] {
        if let Some(pos) = lowered.find(marker) {
            return lowered[..pos].to_owned();
        }
    }
    lowered.to_owned()
}

fn collapse_spaces(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last_was_space = true;
    for ch in input.chars() {
        if ch.is_whitespace() {
            if !last_was_space {
                out.push(' ');
                last_was_space = true;
            }
        } else {
            out.push(ch);
            last_was_space = false;
        }
    }
    out.trim().to_owned()
}

/// Split a credited-artist string ("A, B & C") into its names.
pub fn split_artists(input: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    for ch in input.chars() {
        if matches!(ch, ',' | ';' | '&') {
            push_part(&mut parts, &mut current);
        } else {
            current.push(ch);
        }
    }
    push_part(&mut parts, &mut current);
    parts
}

fn push_part(parts: &mut Vec<String>, current: &mut String) {
    let trimmed = current.trim().to_owned();
    if !trimmed.is_empty() {
        parts.push(trimmed);
    }
    current.clear();
}

/// Best similarity between `candidate` (possibly several credited names)
/// and any of `credited` names. Both the whole string and its split
/// parts are compared on both sides, so "Justice, Connan Mockasin" can
/// match "Justice", and "Justice" can match a combined credited string.
pub fn best_name_similarity(candidate: &str, credited: &[String]) -> f64 {
    let mut candidate_names: Vec<String> = vec![candidate.to_owned()];
    candidate_names.extend(split_artists(candidate));
    let mut credited_names: Vec<String> = Vec::new();
    for name in credited {
        credited_names.push(name.clone());
        credited_names.extend(split_artists(name));
    }
    let mut best = 0.0_f64;
    for candidate_name in &candidate_names {
        for credited_name in &credited_names {
            best = best.max(similarity(candidate_name, credited_name));
        }
    }
    best
}

/// Dice similarity over the normalised token sets of two strings.
/// Both empty (after normalisation) is 1.0; exactly one empty is 0.0.
pub fn similarity(a: &str, b: &str) -> f64 {
    similarity_tokens(&token_set(a), &token_set(b))
}

pub fn token_set(input: &str) -> HashSet<String> {
    normalize_name(input).split_whitespace().map(str::to_owned).collect()
}

pub fn similarity_tokens(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let shared = a.intersection(b).count() as f64;
    2.0 * shared / (a.len() as f64 + b.len() as f64)
}

/// Tokens for consensus comparison: normalised lyric text, bracketed
/// notes dropped, punctuation treated as separators.
pub fn consensus_tokens(text: &str) -> HashSet<String> {
    token_set(text)
}

/// Word-overlap similarity of two lyric texts (consensus signal).
pub fn text_similarity(a: &str, b: &str) -> f64 {
    similarity_tokens(&consensus_tokens(a), &consensus_tokens(b))
}

/// Plain lyric text of a model value (lines joined with newlines).
pub fn plain_text(lines: &[crate::lyrics::model::LyricsLine]) -> String {
    lines.iter().map(|line| line.text.as_str()).collect::<Vec<_>>().join("\n")
}

/// Mojibake digraphs left by UTF-8 decoded as Latin-1
/// (é→Ã©, '→â€™, ©→Â© …). Two or more means the text was mangled.
const MOJIBAKE_MARKERS: [&str; 7] = ["Ã©", "Ã¨", "Ã§", "â€™", "â€œ", "Â©", "Ã±"];

/// True when lyric text looks encoding-broken: replacement chars,
/// repeated mojibake digraphs, or stray control characters.
/// Legitimate accented/non-Latin text does not trigger this.
pub fn has_broken_lyric_text(text: &str) -> bool {
    if text.contains('\u{fffd}') {
        return true;
    }
    let mojibake_hits: usize = MOJIBAKE_MARKERS
        .iter()
        .map(|marker| text.matches(marker).count())
        .sum();
    if mojibake_hits >= 2 {
        return true;
    }
    let controls = text
        .chars()
        .filter(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
        .count();
    controls >= 3
}

/// Version markers (DECISIONs #29/#32): words that change which
/// recording a title refers to. A candidate carrying a marker the
/// query lacks is a different recording (live vs studio, remix,
/// karaoke...), however similar the base title is.
pub const VERSION_MARKERS: &[&str] = &[
    "live", "remix", "acoustic", "demo", "instrumental", "karaoke", "bootleg", "cover",
    "tribute", "8-bit",
];

fn marker_tokens(title: &str) -> Vec<String> {
    title
        .to_lowercase()
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || ch == '-' {
                ch
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

/// True when the candidate title carries a version marker the query
/// title does not (the candidate is a different recording).
pub fn version_marker_mismatch(candidate_title: &str, query_title: &str) -> bool {
    let query_tokens = marker_tokens(query_title);
    marker_tokens(candidate_title).iter().any(|token| {
        VERSION_MARKERS.contains(&token.as_str())
            && !query_tokens.iter().any(|q| q == token)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_strips_brackets_feat_and_punctuation() {
        assert_eq!(normalize_name("Song (feat. X) [Remastered]"), "song");
        assert_eq!(normalize_name("Song feat. X"), "song");
        assert_eq!(normalize_name("Don't Stop!"), "don t stop");
        assert_eq!(normalize_name("  A   B\tC "), "a b c");
        // Non-Latin text is kept as it is (lowercased only).
        assert_eq!(normalize_name("Песня (2024)"), "песня");
        assert_eq!(normalize_name("歌曲"), "歌曲");
    }

    #[test]
    fn similarity_is_token_dice() {
        assert_eq!(similarity("Rick Astley", "rick astley"), 1.0);
        assert_eq!(similarity("", ""), 1.0);
        assert_eq!(similarity("a", ""), 0.0);
        assert_eq!(similarity("a b c d", "a b c d e"), 8.0 / 9.0);
        assert_eq!(similarity("a b", "c d"), 0.0);
    }

    #[test]
    fn multi_artist_strings_match_any_credited_name() {
        let credited = vec!["Justice".to_owned(), "Connan Mockasin".to_owned()];
        assert_eq!(best_name_similarity("Justice, Connan Mockasin", &credited), 1.0);
        assert_eq!(best_name_similarity("Justice", &credited[1..]), 0.0);
        assert!(best_name_similarity("Rick Astley, Rick Astley", &["Rick Astley".to_owned()]) > 0.9);
        // A combined credited string matches one of its artists.
        let combined = vec!["Masoom Sharma, Swara Verma, DK Sharma Buwana".to_owned()];
        assert_eq!(best_name_similarity("Masoom Sharma", &combined), 1.0);
        assert_eq!(best_name_similarity("Swara Verma", &combined), 1.0);
    }

    #[test]
    fn broken_text_detection_catches_mojibake_not_legit_accents() {
        assert!(has_broken_lyric_text("cafÃ© fermÃ©"));
        assert!(has_broken_lyric_text("bad \u{fffd} encoding"));
        assert!(has_broken_lyric_text("a\u{1}b\u{2}c\u{3}d"));
        assert!(!has_broken_lyric_text("Café fermé — São Paulo"));
        assert!(!has_broken_lyric_text("歌曲歌词第一行"));
        assert!(!has_broken_lyric_text("plain english lines\nsecond line"));
        // A single digraph mention inside otherwise fine text is not enough.
        assert!(!has_broken_lyric_text("one Ã© mention only"));
    }

    #[test]
    fn consensus_ignores_punctuation_case_and_bracketed_notes() {
        let a = "Hello, WORLD! (yeah)\nSing it";
        let b = "hello world sing it";
        assert_eq!(text_similarity(a, b), 1.0);
        assert_eq!(text_similarity("a b c", "x y z"), 0.0);
    }
    #[test]
    fn version_marker_mismatch_detects_live_vs_studio() {
        assert!(version_marker_mismatch("Song (Live)", "Song"));
        assert!(version_marker_mismatch("Song - Remix", "Song"));
        assert!(version_marker_mismatch("Song (8-Bit Version)", "Song"));
        assert!(version_marker_mismatch("Song Karaoke Version", "Song"));
        assert!(!version_marker_mismatch("Song", "Song"));
        assert!(!version_marker_mismatch("Song (Live)", "Song live"));
        assert!(!version_marker_mismatch("Song (Remastered)", "Song"));
        assert!(!version_marker_mismatch("Alive Nights", "Alive Nights"));
    }

}

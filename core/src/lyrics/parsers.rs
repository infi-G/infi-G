//! Payload parsers: LRC (plain and enhanced word-tagged), plain text,
//! and TTML (Unison). Parsers are pure text transforms: no I/O, no panics
//! on garbage in — unparseable input yields whatever lines did parse.

use crate::lyrics::model::{LyricsLine, LyricsSyllable, LyricsWord};

/// Parse `[mm:ss.xx]` timestamp at the start of `input`; returns
/// (milliseconds, bytes consumed including the closing bracket).
fn parse_timestamp_at(input: &str) -> Option<(i64, usize)> {
    let bytes = input.as_bytes();
    if bytes.first() != Some(&b'[') {
        return None;
    }
    let mut i = 1;
    let mut minutes = String::new();
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        minutes.push(bytes[i] as char);
        i += 1;
    }
    if minutes.is_empty() || i >= bytes.len() || bytes[i] != b':' {
        return None;
    }
    i += 1;
    let mut seconds = String::new();
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        seconds.push(bytes[i] as char);
        i += 1;
    }
    if seconds.is_empty() || i >= bytes.len() {
        return None;
    }
    let mut millis: i64 = 0;
    if bytes[i] == b'.' {
        i += 1;
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            millis = millis * 10 + (bytes[i] - b'0') as i64;
            i += 1;
        }
        let digits = i - start;
        // ".5" is 500 ms, ".05" 50 ms, ".123" 123 ms; extra digits truncate.
        for _ in digits..3 {
            millis *= 10;
        }
    }
    if i >= bytes.len() || bytes[i] != b']' {
        return None;
    }
    let total = minutes.parse::<i64>().ok()? * 60_000
        + seconds.parse::<i64>().ok()? * 1_000
        + millis.min(999);
    Some((total, i + 1))
}

/// Parse an enhanced `<mm:ss.xx>` word tag at the start of `input`;
/// returns (milliseconds, bytes consumed including `<` and `>`).
fn parse_angle_timestamp(input: &str) -> Option<(i64, usize)> {
    let close = input.find('>')?;
    let synthetic = format!("[{}]", &input[1..close]);
    let (ms, consumed) = parse_timestamp_at(&synthetic)?;
    Some((ms, consumed))
}

/// Parse enhanced `<mm:ss.xx>` word tags inside an LRC line body.
/// Returns the words and the plain text of the line.
fn parse_enhanced_words(body: &str, line_end: Option<i64>) -> (Vec<LyricsWord>, String) {
    let mut segments: Vec<(i64, String)> = Vec::new();
    let mut remaining = body;
    let mut text = String::new();
    while let Some(open) = remaining.find('<') {
        let Some((ms, consumed)) = parse_angle_timestamp(&remaining[open..]) else {
            break;
        };
        text.push_str(&remaining[..open]);
        let after = &remaining[open + consumed..];
        // This word's text runs to the next '<' that opens a word tag.
        let mut end = after.len();
        let mut scan = 0;
        while let Some(next) = after[scan..].find('<') {
            let at = scan + next;
            if parse_angle_timestamp(&after[at..]).is_some() {
                end = at;
                break;
            }
            scan = at + 1;
        }
        segments.push((ms, after[..end].to_owned()));
        remaining = &after[end..];
        if remaining.is_empty() {
            break;
        }
    }
    let mut words: Vec<LyricsWord> = Vec::new();
    for (index, (start, word_text)) in segments.iter().enumerate() {
        let end = segments
            .get(index + 1)
            .map(|(next_start, _)| *next_start)
            .or(line_end)
            .unwrap_or(*start);
        text.push_str(word_text);
        words.push(LyricsWord {
            start_ms: *start,
            end_ms: end.max(*start),
            text: word_text.clone(),
            syllables: Vec::new(),
        });
    }
    (words, text)
}

/// Parse LRC text (standard and enhanced) into timed lines.
pub fn parse_lrc(text: &str) -> Vec<LyricsLine> {
    let mut raw: Vec<(i64, String)> = Vec::new();
    for source_line in text.lines() {
        let mut rest = source_line.trim();
        let mut stamps: Vec<i64> = Vec::new();
        while let Some((ms, consumed)) = parse_timestamp_at(rest) {
            stamps.push(ms);
            rest = &rest[consumed..];
            if rest.starts_with('[') && parse_timestamp_at(rest).is_none() {
                break;
            }
        }
        if stamps.is_empty() {
            continue;
        }
        for stamp in stamps {
            raw.push((stamp, rest.to_owned()));
        }
    }
    raw.sort_by_key(|(ms, _)| *ms);

    let mut lines: Vec<LyricsLine> = Vec::with_capacity(raw.len());
    for (index, (start, body)) in raw.iter().enumerate() {
        let next_start = raw.get(index + 1).map(|(ms, _)| *ms);
        if body.contains('<') {
            let (words, plain) = parse_enhanced_words(body, next_start);
            if !words.is_empty() {
                lines.push(LyricsLine {
                    start_ms: Some(*start),
                    end_ms: next_start,
                    text: plain.trim_end().to_owned(),
                    words,
                });
                continue;
            }
        }
        lines.push(LyricsLine {
            start_ms: Some(*start),
            end_ms: next_start,
            text: body.trim().to_owned(),
            words: Vec::new(),
        });
    }
    lines
}

/// Parse plain text into static lines (empty lines preserved).
pub fn parse_plain(text: &str) -> Vec<LyricsLine> {
    text.lines()
        .map(|line| LyricsLine {
            start_ms: None,
            end_ms: None,
            text: line.trim_end().to_owned(),
            words: Vec::new(),
        })
        .collect()
}

/// Parse an `m:ss.mmm` / `h:mm:ss.mmm` TTML timestamp.
fn parse_ttml_time(value: &str) -> Option<i64> {
    let mut total_ms: i64 = 0;
    let mut parts = value.trim().split(':');
    let first = parts.next()?;
    let second = parts.next()?;
    let third = parts.next();
    let (hours, minutes, seconds_part) = match third {
        Some(sec) => (first.parse::<i64>().ok()?, second.parse::<i64>().ok()?, sec),
        None => (0, first.parse::<i64>().ok()?, second),
    };
    let (secs, frac) = match seconds_part.split_once('.') {
        Some((s, f)) => (s, f),
        None => (seconds_part, ""),
    };
    let mut millis: i64 = 0;
    for (index, ch) in frac.chars().take(3).enumerate() {
        if !ch.is_ascii_digit() {
            break;
        }
        let scale = [100, 10, 1][index];
        millis += (ch as u64 - b'0' as u64) as i64 * scale;
    }
    total_ms += hours * 3_600_000 + minutes * 60_000 + secs.parse::<i64>().ok()? * 1_000 + millis;
    Some(total_ms)
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let start = tag.find(&needle)? + needle.len();
    let rest = &tag[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

fn unescape_xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        let Some(end) = after.find(';') else {
            out.push('&');
            rest = after;
            continue;
        };
        let entity = &after[..end];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                if let Some(code) = u32::from_str_radix(&entity[2..], 16).ok().and_then(char::from_u32) {
                    out.push(code);
                }
            }
            _ if entity.starts_with('#') => {
                if let Some(code) = entity[1..].parse::<u32>().ok().and_then(char::from_u32) {
                    out.push(code);
                }
            }
            _ => {
                out.push('&');
                out.push_str(entity);
                out.push(';');
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// One open element on the TTML scanner stack.
struct Frame {
    tag: String,
    begin: Option<i64>,
    end: Option<i64>,
    text: String,
    words: Vec<LyricsWord>,
}

/// Parse Unison-style TTML: `<p>` lines with `<span>` word/syllable timing.
pub fn parse_ttml(text: &str) -> Vec<LyricsLine> {
    let mut lines: Vec<LyricsLine> = Vec::new();
    let mut stack: Vec<Frame> = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let before = &rest[..open];
        if let Some(frame) = stack.last_mut() {
            frame.text.push_str(&unescape_xml(before));
        }
        let Some(close) = rest[open..].find('>') else { break };
        let tag = &rest[open + 1..open + close];
        rest = &rest[open + close + 1..];
        let tag_trimmed = tag.trim();
        if let Some(name) = tag_trimmed.strip_prefix('/') {
            close_frame(name.trim(), &mut stack, &mut lines);
            if name.trim() == "p" {
                continue;
            }
            continue;
        }
        let self_closing = tag_trimmed.ends_with('/');
        let name = tag_trimmed
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_end_matches('/');
        if name == "p" || name == "span" {
            stack.push(Frame {
                tag: name.to_owned(),
                begin: attr(tag, "begin").and_then(|v| parse_ttml_time(&v)),
                end: attr(tag, "end").and_then(|v| parse_ttml_time(&v)),
                text: String::new(),
                words: Vec::new(),
            });
            if self_closing {
                let name_owned = name.to_owned();
                close_frame(&name_owned, &mut stack, &mut lines);
            }
        }
    }
    lines
}

fn close_frame(name: &str, stack: &mut Vec<Frame>, lines: &mut Vec<LyricsLine>) {
    let Some(position) = stack.iter().rposition(|frame| frame.tag == name) else {
        return;
    };
    // Close any unclosed inner frames first.
    while stack.len() > position + 1 {
        let inner = stack.pop().expect("frame");
        deliver(inner, stack, lines);
    }
    let frame = stack.pop().expect("frame");
    deliver(frame, stack, lines);
}

fn deliver(frame: Frame, stack: &mut [Frame], lines: &mut Vec<LyricsLine>) {
    match frame.tag.as_str() {
        "span" => {
            if let Some(parent) = stack.last_mut() {
                let word = if parent.words.is_empty() && frame.words.is_empty() {
                    LyricsWord {
                        start_ms: frame.begin.unwrap_or(0),
                        end_ms: frame.end.unwrap_or_else(|| frame.begin.unwrap_or(0)),
                        text: frame.text.clone(),
                        syllables: Vec::new(),
                    }
                } else if frame.words.is_empty() {
                    LyricsWord {
                        start_ms: frame.begin.unwrap_or(0),
                        end_ms: frame.end.unwrap_or_else(|| frame.begin.unwrap_or(0)),
                        text: frame.text.clone(),
                        syllables: Vec::new(),
                    }
                } else {
                    // A span wrapping syllable spans is the word; the
                    // inner spans are its syllables.
                    let syllables: Vec<LyricsSyllable> = frame
                        .words
                        .iter()
                        .map(|word| LyricsSyllable {
                            start_ms: word.start_ms,
                            end_ms: word.end_ms,
                            text: word.text.clone(),
                        })
                        .collect();
                    LyricsWord {
                        start_ms: frame.begin.unwrap_or_else(|| syllables.first().map(|s| s.start_ms).unwrap_or(0)),
                        end_ms: frame.end.unwrap_or_else(|| syllables.last().map(|s| s.end_ms).unwrap_or(0)),
                        text: frame.text.clone(),
                        syllables,
                    }
                };
                parent.text.push_str(&frame.text);
                parent.words.push(word);
            }
        }
        "p" => {
            lines.push(LyricsLine {
                start_ms: frame.begin,
                end_ms: frame.end,
                text: frame.text.trim().to_owned(),
                words: frame.words,
            });
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_lrc() {
        let lines = parse_lrc("[ti:Song]\n[00:01.00]first\n[00:02.50]second\nnot a lyric line");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].start_ms, Some(1_000));
        assert_eq!(lines[0].end_ms, Some(2_500));
        assert_eq!(lines[1].text, "second");
    }

    #[test]
    fn parses_enhanced_word_lrc() {
        let lines = parse_lrc("[00:01.00]<00:01.00>hello <00:01.50>world\n[00:03.00]next");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].words.len(), 2);
        assert_eq!(lines[0].words[0].text, "hello ");
        assert_eq!(lines[0].words[0].end_ms, 1_500);
        assert_eq!(lines[0].words[1].end_ms, 3_000);
        assert_eq!(lines[0].text, "hello world");
    }

    #[test]
    fn parses_plain_text_as_static_lines() {
        let lines = parse_plain("one\n\nthree  \n");
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].start_ms, None);
        assert_eq!(lines[2].text, "three");
    }

    #[test]
    fn parses_ttml_words_and_syllables() {
        let ttml = "<tt><body><div>\
            <p begin=\"0:01.000\" end=\"0:03.000\"><span begin=\"0:01.000\" end=\"0:01.500\">hel</span><span begin=\"0:01.500\" end=\"0:02.000\">lo</span> <span begin=\"0:02.000\" end=\"0:03.000\">world</span></p>\
            <p begin=\"0:03.500\" end=\"0:04.000\">plain &amp; simple</p>\
            </div></body></tt>";
        let lines = parse_ttml(ttml);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].start_ms, Some(1_000));
        assert_eq!(lines[0].words.len(), 3);
        assert_eq!(lines[0].words[0].text, "hel");
        assert_eq!(lines[0].words[2].end_ms, 3_000);
        assert_eq!(lines[1].text, "plain & simple");
        assert!(lines[1].words.is_empty());
    }

    #[test]
    fn garbage_yields_no_lines_not_a_panic() {
        assert!(parse_lrc("").is_empty());
        assert!(parse_lrc("[99]nope\n<broken").is_empty());
        assert!(parse_ttml("<p begin=\"x\">").is_empty() || parse_ttml("<p begin=\"x\">").len() <= 1);
    }
}

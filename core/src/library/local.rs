//! Local audio file inspection for My files: read container tags (ID3v2,
//! MP4 ilst, Vorbis comments, FLAC) and the real duration with symphonia,
//! then fill gaps from a cleaned filename.

use std::fs::File;
use std::path::Path;

use serde::{Deserialize, Serialize};
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, StandardTagKey};
use symphonia::core::probe::Hint;

use crate::error::{AppError, ErrorSource};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LocalFileInfo {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_ms: i64,
    pub format: Option<String>,
    pub bitrate_kbps: Option<i64>,
}

fn clean_tag(value: &str) -> Option<String> {
    let trimmed = value.trim().trim_matches('\0').trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn valid_artist(value: &str) -> Option<String> {
    let tag = clean_tag(value)?;
    // Broken taggers often write the track number into the artist field.
    if tag.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(tag)
}

fn strip_track_prefix(input: &str) -> &str {
    let trimmed = input.trim_start();
    let digits = trimmed.chars().take_while(|c| c.is_ascii_digit()).count();
    if !(1..=3).contains(&digits) {
        return trimmed;
    }
    let rest = trimmed[digits..].trim_start();
    for separator in ['-', '.', ')', '_'] {
        if let Some(after) = rest.strip_prefix(separator) {
            let after = after.trim_start();
            if !after.is_empty() {
                return after;
            }
        }
    }
    trimmed
}

/// Fallback display name from the file name: strip a leading track number
/// ("02 - ", "03. ") and split "Artist - Title" only when the prefix is not
/// a bare number.
pub fn filename_parts(path: &Path) -> (String, String) {
    let raw_stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("")
        .trim();
    let stem = strip_track_prefix(raw_stem);
    if let Some((left, right)) = stem.split_once(" - ") {
        let left = left.trim();
        let right = right.trim();
        if !left.is_empty()
            && !right.is_empty()
            && !left.chars().all(|c| c.is_ascii_digit())
        {
            return (right.to_owned(), left.to_owned());
        }
    }
    let title = if stem.is_empty() { "Local file".to_owned() } else { stem.to_owned() };
    (title, "Local file".to_owned())
}

pub fn inspect_file(path: &Path) -> Result<LocalFileInfo, AppError> {
    let file = File::open(path).map_err(|error| {
        AppError::permanent(
            ErrorSource::Storage,
            format!("cannot open local file {}: {error}", path.display()),
            None,
        )
    })?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|ext| ext.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|error| {
            AppError::permanent(
                ErrorSource::Storage,
                format!("cannot read audio file {}: {error}", path.display()),
                None,
            )
        })?;
    let mut reader = probed.format;

    let mut info = LocalFileInfo {
        format: path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.to_ascii_lowercase()),
        ..LocalFileInfo::default()
    };

    if let Some(track) = reader.default_track() {
        let params = &track.codec_params;
        if let (Some(time_base), Some(frames)) = (params.time_base, params.n_frames) {
            let time = time_base.calc_time(frames);
            info.duration_ms = time
                .seconds
                .saturating_mul(1000)
                .saturating_add((time.frac * 1000.0) as u64)
                as i64;
        }
    }

    // CodecParameters has no bitrate field; average file bitrate is a good
    // display estimate for Song info (lossless files just show a high value).
    let file_size = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    if info.duration_ms > 0 && file_size > 0 {
        let kbps = (file_size as f64 * 8.0) / (info.duration_ms as f64 / 1000.0) / 1000.0;
        info.bitrate_kbps = Some(kbps.round() as i64);
    }

    let metadata = reader.metadata();
    let mut title: Option<String> = None;
    let mut artist: Option<String> = None;
    let mut album_artist: Option<String> = None;
    let mut album: Option<String> = None;
    if let Some(revision) = metadata.current() {
        for tag in revision.tags() {
            let Some(value) = clean_tag(&tag.value.to_string()) else {
                continue;
            };
            match tag.std_key {
                Some(StandardTagKey::TrackTitle) => {
                    if title.is_none() {
                        title = Some(value);
                    }
                }
                Some(StandardTagKey::Artist) => {
                    if artist.is_none() {
                        artist = valid_artist(&value);
                    }
                }
                Some(StandardTagKey::AlbumArtist) => {
                    if album_artist.is_none() {
                        album_artist = valid_artist(&value);
                    }
                }
                Some(StandardTagKey::Album) => {
                    if album.is_none() {
                        album = Some(value);
                    }
                }
                _ => {}
            }
        }
    }

    let (fallback_title, fallback_artist) = filename_parts(path);
    info.title = title.or(Some(fallback_title));
    info.artist = artist.or(album_artist).or(Some(fallback_artist));
    info.album = album;
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn filename_parts_strip_track_numbers_and_split_artist() {
        assert_eq!(
            filename_parts(&PathBuf::from("02 - Civilian (performed by Wye Oak).mp3")),
            ("Civilian (performed by Wye Oak)".to_owned(), "Local file".to_owned())
        );
        assert_eq!(
            filename_parts(&PathBuf::from("03. Less Than a Lover.flac")),
            ("Less Than a Lover".to_owned(), "Local file".to_owned())
        );
        assert_eq!(
            filename_parts(&PathBuf::from("Wye Oak - Civilian (feat. Jenn Wasner).ogg")),
            ("Civilian (feat. Jenn Wasner)".to_owned(), "Wye Oak".to_owned())
        );
        assert_eq!(
            filename_parts(&PathBuf::from("Ambarsariya.mp3")),
            ("Ambarsariya".to_owned(), "Local file".to_owned())
        );
    }

    #[test]
    fn numeric_artist_tags_are_rejected() {
        assert_eq!(valid_artist("02"), None);
        assert_eq!(valid_artist("  Wye Oak "), Some("Wye Oak".to_owned()));
        assert_eq!(clean_tag("  "), None);
    }
}

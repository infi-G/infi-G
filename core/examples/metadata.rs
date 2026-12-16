//! Live metadata probe (DECISION #29, B4.3) through `Core`
//! (DECISION #32): run the chain on 10 real tracks of different
//! languages and eras. One-off and run by hand, never by CI.
//! Per-provider detail lands in `infi-g.log` under `INFI_G_LOG_DIR`.

use std::path::PathBuf;

use infi_g_core::{Core, CoreConfig, MetadataQuery};

struct ProbeTrack {
    title: &'static str,
    artist: &'static str,
    duration_s: i64,
}

const TRACKS: [ProbeTrack; 10] = [
    ProbeTrack { title: "Never Gonna Give You Up", artist: "Rick Astley", duration_s: 213 },
    ProbeTrack { title: "Despacito", artist: "Luis Fonsi", duration_s: 282 },
    ProbeTrack { title: "Gangnam Style", artist: "PSY", duration_s: 219 },
    ProbeTrack { title: "Smells Like Teen Spirit", artist: "Nirvana", duration_s: 279 },
    ProbeTrack { title: "Bohemian Rhapsody", artist: "Queen", duration_s: 354 },
    ProbeTrack { title: "Hello", artist: "Adele", duration_s: 295 },
    ProbeTrack { title: "Explorer", artist: "Justice", duration_s: 249 },
    ProbeTrack { title: "See You Again", artist: "Wiz Khalifa", duration_s: 237 },
    ProbeTrack { title: "Waka Waka (This Time for Africa)", artist: "Shakira", duration_s: 202 },
    ProbeTrack { title: "Billie Jean", artist: "Michael Jackson", duration_s: 294 },
];

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = std::env::var_os("INFI_G_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/tmp/metadata-data"));
    let log_dir = std::env::var_os("INFI_G_LOG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/tmp/metadata-logs"));
    let core = Core::open_async(CoreConfig::new(data_dir, log_dir)).await?;

    for track in &TRACKS {
        let query = MetadataQuery {
            track_id: format!("probe:{}:{}", track.artist, track.title),
            title: track.title.to_owned(),
            artists: vec![track.artist.to_owned()],
            duration_ms: Some(track.duration_s * 1_000),
            isrc: None,
        };
        let record = core.metadata_get(query).await?;
        let fields = &record.fields;
        println!(
            "{} — {}: filled={} album={:?} release_date={:?} genres={:?} track_number={:?} explicit={:?} label={:?} isrc={:?}",
            track.artist,
            track.title,
            fields.filled_count(),
            fields.album,
            fields.release_date,
            fields.genres,
            fields.track_number,
            fields.explicit,
            fields.label,
            fields.isrc,
        );
        if let Some(ids) = &fields.musicbrainz {
            println!(
                "    musicbrainz recording={:?} release={:?} artists={:?}",
                ids.recording, ids.release, ids.artist_ids
            );
        }
        if let Some(provenance) = &record.provenance.album {
            println!(
                "    album source={} alternative={:?}",
                provenance.provider, provenance.alternative
            );
        }
        for artwork in &fields.artwork {
            println!(
                "    artwork width={:?} kind={} source={} url={}",
                artwork.width, artwork.kind, artwork.source, artwork.url
            );
        }
        if fields.is_empty() {
            println!("    (no matching record)");
        }
    }

    core.await_background().await;
    tokio::task::spawn_blocking(move || core.close())
        .await
        .expect("close task");
    Ok(())
}

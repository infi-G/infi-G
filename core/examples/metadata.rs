//! Live metadata probe (DECISION #29, B4.3): run the chain on 10 real
//! tracks of different languages and eras. One-off and run by hand,
//! never by CI. Per-provider detail lands in `infi-g.log` when
//! `INFI_G_LOG_DIR` is set.

use std::sync::Arc;

use infi_g_core::db::Database;
use infi_g_core::logging::{flush_tracing, install_tracing, LogLevel, LogWriter};
use infi_g_core::metadata::providers::{
    CoverArtArchiveProvider, CoverArtProvider, DeezerProvider, ItunesProvider,
    MusicBrainzProvider,
};
use infi_g_core::metadata::{MetadataProvider, MetadataQuery, MetadataService};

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
    let log_dir = std::env::var("INFI_G_LOG_DIR").unwrap_or_else(|_| ".".to_owned());
    let writer = std::sync::Arc::new(LogWriter::new(&log_dir, cfg!(target_os = "android"))?);
    writer.set_level(LogLevel::Info);
    install_tracing(std::sync::Arc::clone(&writer), LogLevel::Info);

    let db_path = std::env::var("INFI_G_METADATA_DB")
        .unwrap_or_else(|_| "target/tmp/metadata-probe.db".to_owned());
    let db = Database::connect(&db_path).await?;
    let providers: Vec<Arc<dyn MetadataProvider>> = vec![
        Arc::new(DeezerProvider::new()),
        Arc::new(ItunesProvider::new()),
        Arc::new(MusicBrainzProvider::new()),
    ];
    let service = MetadataService::new(
        db,
        providers,
        Some(Arc::new(CoverArtArchiveProvider::new()) as Arc<dyn CoverArtProvider>),
    );

    for track in &TRACKS {
        let query = MetadataQuery {
            track_id: format!("probe:{}:{}", track.artist, track.title),
            title: track.title.to_owned(),
            artists: vec![track.artist.to_owned()],
            duration_ms: Some(track.duration_s * 1_000),
            isrc: None,
        };
        let record = service.get(&query).await;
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

    service.await_background().await;
    flush_tracing(std::time::Duration::from_secs(2));
    Ok(())
}

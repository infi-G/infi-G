// Real application state bound to the Rust Core over the #32 C-ABI.
// Every screen reads this model; there is no mock data path. All
// blocking ABI calls run on Dispatchers.IO; Core events are drained by
// a dedicated poll thread every 100 ms.

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.awt.Desktop
import java.io.File
import javax.swing.SwingUtilities

// ------------------------------------------------------------------ model

data class Track(
    val id: String,
    val title: String,
    val artist: String,
    val album: String? = null,
    val durationMs: Long = 0,
    val explicit: Boolean = false,
    val art: String? = null,
) {
    val duration: String get() = fmtDuration(durationMs)
}

fun fmtTime(ms: Long): String {
    val totalSec = (ms / 1000).coerceAtLeast(0)
    val m = totalSec / 60
    val s = totalSec % 60
    return if (m >= 60) "%d:%02d:%02d".format(m / 60, m % 60, s) else "%d:%02d".format(m, s)
}

/** Row duration label: never show a fake 0:00 before a length is known. */
fun fmtDuration(ms: Long): String = if (ms <= 0) "--:--" else fmtTime(ms)

private val fallbackStops = listOf(
    Color(0xFF8D5EF2) to Color(0xFF1DB954),
    Color(0xFFF2B8B5) to Color(0xFF633B48),
    Color(0xFFF08C28) to Color(0xFF8D5EF2),
    Color(0xFF539DF5) to Color(0xFF4A4458),
    Color(0xFF1DB954) to Color(0xFF005321),
    Color(0xFFE8DEF8) to Color(0xFFF08C28),
    Color(0xFF6FFBBE) to Color(0xFF539DF5),
    Color(0xFFF3727F) to Color(0xFF633B48),
)

fun fallbackPalette(key: String): Pair<Color, Color> =
    fallbackStops[(key.hashCode() and 0x7fffffff) % fallbackStops.size]

fun artUrlFor(id: String, thumb: String?): String? {
    if (!thumb.isNullOrBlank()) return thumb
    if (id.startsWith("yt:")) return "https://i.ytimg.com/vi/${id.removePrefix("yt:")}/mqdefault.jpg"
    return null
}

data class QueueUi(val id: String, val title: String, val artist: String, val durationMs: Long, val art: String? = null) {
    val duration: String get() = fmtDuration(durationMs)
    fun toTrack() = Track(id, title, artist, durationMs = durationMs, art = art ?: artUrlFor(id, null))
}

data class ShelfItemUi(
    val id: String,
    val kind: String,
    val title: String,
    val subtitle: String?,
    val thumb: String?,
    val durationMs: Long?,
    val round: Boolean,
)

data class ShelfUi(val title: String, val items: List<ShelfItemUi>)

data class AlbumUi(
    val browseId: String,
    val title: String,
    val artist: String?,
    val year: String?,
    val thumb: String?,
    val trackCount: Long?,
)

data class ArtistUi(val browseId: String, val name: String, val subscribers: String?, val thumb: String?)

data class PlaylistHitUi(
    val browseId: String,
    val title: String,
    val author: String?,
    val trackCount: Long?,
    val thumb: String?,
)

data class SearchUi(
    val songs: List<Track>,
    val albums: List<AlbumUi>,
    val artists: List<ArtistUi>,
    val playlists: List<PlaylistHitUi>,
    val local: Boolean,
    val fallback: Boolean,
)

data class PlaylistUi(
    val id: Long,
    val title: String,
    val description: String?,
    val isLiked: Boolean,
    val source: String,
)

data class DownloadUi(
    val trackId: String,
    val path: String,
    val format: String,
    val bitrate: Long?,
    val status: String,
    val error: String?,
    val size: Long,
    val downloadedAt: Long = 0L,
    val updatedAt: Long = 0L,
)

/** Tags and duration read from one local audio file by Core. */
data class LocalAudioInfo(
    val title: String? = null,
    val artist: String? = null,
    val album: String? = null,
    val durationMs: Long = 0L,
    val format: String? = null,
    val bitrateKbps: Long? = null,
)

fun normalizeCountryCode(raw: String?): String {
    val value = raw?.trim().orEmpty()
    return if (value.length == 2 && value.all { it.isLetter() }) value.uppercase() else ""
}

data class LyricLineUi(val startMs: Long?, val text: String)

data class CoreSettings(
    val audioQuality: String = "high",
    val onlineLyrics: Boolean = true,
    val onlineMetadata: Boolean = true,
    val downloadFormat: String = "m4a",
    val downloadDir: String? = null,
    val scrobble: Boolean = true,
    val crashReports: Boolean = true,
)


data class AlbumDetailUi(
    val browseId: String, val title: String, val artist: String?, val artists: List<String>,
    val albumType: String?, val year: String?, val description: String?, val thumbnail: String?,
    val trackCount: Long?, val duration: String?, val explicit: Boolean, val tracks: List<Track>,
)
data class ArtistDetailUi(
    val browseId: String, val name: String, val description: String?, val subscribers: String?,
    val monthlyListeners: String?, val thumbnail: String?, val topSongs: List<Track>,
    val albums: List<AlbumUi>, val singles: List<AlbumUi>,
)
data class PlaylistDetailUi(
    val browseId: String, val title: String, val description: String?, val author: String?,
    val trackCount: Long?, val thumbnail: String?, val tracks: List<Track>,
)
data class PlaylistEntryUi(val position: Long, val addedAt: Long, val track: Track)

// ------------------------------------------------------------------ model

class AppModel {
    val baseDir = File(System.getProperty("user.home"), ".infi-g")
    val client = CoreClient(baseDir)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    @Volatile private var pollRunning = false
    private var pollThread: Thread? = null

    private val known = java.util.concurrent.ConcurrentHashMap<String, Track>()

    var coreReady by mutableStateOf(false)
    var coreVersion by mutableStateOf("core…")
    var coreError by mutableStateOf<String?>(null)
    var toast by mutableStateOf<ToastData?>(null)

    fun showToast(message: String) {
        SwingUtilities.invokeLater { toast = ToastData(System.nanoTime(), message) }
    }

    /** Toast that keeps its loading spinner until it is replaced. */
    fun showLoadingToast(message: String) {
        SwingUtilities.invokeLater { toast = ToastData(System.nanoTime(), message, loading = true) }
    }

    var showLayoutCustomizer by mutableStateOf(false)
    var showYoutubeSignIn by mutableStateOf(false)
    var youtubeAccessToken by mutableStateOf<String?>(null)
    var youtubeRefreshToken by mutableStateOf<String?>(null)

    fun acceptYoutubeTokens(access: String?, refresh: String?) {
        youtubeAccessToken = access
        youtubeRefreshToken = refresh
        SwingUtilities.invokeLater { showToast("Signed in to YouTube") }
    }

    var addToPlaylistTarget by mutableStateOf<Track?>(null)

    fun openAddToPlaylist(track: Track) {
        addToPlaylistTarget = track
    }

    fun shareTrack(track: Track) {
        val raw = track.id
        val link = when {
            raw.startsWith("http://") || raw.startsWith("https://") -> raw
            raw.startsWith("yt:") -> "https://music.youtube.com/watch?v=" + raw.removePrefix("yt:")
            raw.startsWith("url:") -> raw.removePrefix("url:")
            else -> null
        }
        if (link == null) {
            showToast("No share link for this track")
            return
        }
        runCatching {
            java.awt.Toolkit.getDefaultToolkit().systemClipboard.setContents(
                java.awt.datatransfer.StringSelection(link), null,
            )
        }.onSuccess { showToast("Link copied to clipboard") }
            .onFailure { showToast("Copy failed: ${it.message}") }
    }

    var youtubeImporting by mutableStateOf(false)
    var youtubeImportMessage by mutableStateOf<String?>(null)

    fun importYoutubeLibrary() {
        if (youtubeImporting) return
        if (youtubeAccessToken == null) { showYoutubeSignIn = true; return }
        youtubeImporting = true
        youtubeImportMessage = "Importing your YouTube playlists..."
        SwingUtilities.invokeLater { showToast("Importing your YouTube playlists...") }
        scope.launch {
            runCatching { client.call("youtube_import_library") }.onSuccess { res ->
                val o = res.obj()
                val imported = o?.get("imported")?.long()?.toInt() ?: 0
                val status = o?.get("status")?.str() ?: "connected"
                SwingUtilities.invokeLater {
                    youtubeImporting = false
                    youtubeImportMessage = if (status == "connected") {
                        "Imported $imported tracks from YouTube"
                    } else {
                        "YouTube import failed ($status)"
                    }
                    showToast(youtubeImportMessage ?: "YouTube import done")
                    refreshLibrary()
                }
            }.onFailure { error ->
                SwingUtilities.invokeLater {
                    youtubeImporting = false
                    youtubeImportMessage = "YouTube import failed: ${error.message}"
                    showToast(youtubeImportMessage ?: "YouTube import failed")
                }
            }
        }
    }

    // --- player state
    var playing by mutableStateOf(false)
    var playbackState by mutableStateOf("idle")
    var positionMs by mutableStateOf(0L)
    var durationMs by mutableStateOf(0L)
    var volume by mutableStateOf(0.8f)
    var sleepTimerMode by mutableStateOf("off")
    var sleepTimerEndsAt by mutableStateOf(0L)
    private var sleepJob: Job? = null
    var preset by mutableStateOf(Preset.Default)
    var current by mutableStateOf<Track?>(null)
    var palette by mutableStateOf<Pair<Color, Color>?>(null)
    var currentId by mutableStateOf<String?>(null)

    // --- queue
    val queue = mutableStateListOf<QueueUi>()
    var shuffle by mutableStateOf(false)
    var repeat by mutableStateOf("off")

    // --- browse
    var homeShelves by mutableStateOf<List<ShelfUi>>(emptyList())
    var homeLoading by mutableStateOf(true)
    var homeError by mutableStateOf<String?>(null)
    var homeStale by mutableStateOf(false)
    var homeOffline by mutableStateOf(false)
    var homeLoadedOnce by mutableStateOf(false)
    var chartTracks by mutableStateOf<List<Track>>(emptyList())
    var chartPlaylistId by mutableStateOf<String?>(null)

    // --- search
    var searchHistory by mutableStateOf<List<String>>(emptyList())
    var searchResults by mutableStateOf<SearchUi?>(null)
    var searchLoading by mutableStateOf(false)
    var searchError by mutableStateOf<String?>(null)
    private var searchSeq = 0

    // --- library
    var liked by mutableStateOf<List<Track>>(emptyList())
    var likedIds by mutableStateOf<Set<String>>(emptySet())
    var recent by mutableStateOf<List<Track>>(emptyList())
    var playlists by mutableStateOf<List<PlaylistUi>>(emptyList())
    var libraryLoading by mutableStateOf(false)

    // --- downloads
    var downloads by mutableStateOf<List<DownloadUi>>(emptyList())
    var downloadsLoading by mutableStateOf(false)
    var downloadInfo by mutableStateOf<Map<String, LocalAudioInfo>>(emptyMap())
    var downloadBusy by mutableStateOf<Set<String>>(emptySet())
    private val inFlightDownloads: MutableSet<String> =
        java.util.Collections.synchronizedSet(mutableSetOf())

    // --- covers
    var coverMaxPx by mutableStateOf(1500)
    private val coverRequests: MutableSet<String> = java.util.Collections.synchronizedSet(mutableSetOf())

    // --- lyrics
    var lyrics by mutableStateOf<List<LyricLineUi>>(emptyList())
    var lyricsState by mutableStateOf("none") // none | loading | ok | instrumental | missing | error
    var lyricsSource by mutableStateOf<String?>(null)
    @Volatile private var lyricsTrackId: String? = null

    // --- core settings
    var coreSettings by mutableStateOf(CoreSettings())
    var health by mutableStateOf<String?>(null)
    var recommendationCountry by mutableStateOf("")
    private val homeLoadSeq = java.util.concurrent.atomic.AtomicInteger(0)
    private val chartLoadSeq = java.util.concurrent.atomic.AtomicInteger(0)

    // ------------------------------------------------------------ lifecycle

    fun start() {
        scope.launch {
            try {
                client.open()
                runCatching { File(baseDir, "last-error.log").delete() }
                val ui = readUiSettings()
                val savedCountry = normalizeCountryCode(ui["recommendationCountry"])
                recommendationCountry = savedCountry
                runCatching {
                    client.call("browse_set_region", mapOf("region" to savedCountry.takeIf { it.isNotBlank() }))
                }
                val version = client.call("core_version").str() ?: "?"
                refreshSettingsBlocking()
                refreshQueueBlocking()
                val st = client.call("player_state").str() ?: "Idle"
                val pos = client.call("player_position_ms").long() ?: 0L
                val curPreset = client.call("player_current_preset").str() ?: "default"
                val shuf = client.call("queue_shuffle").bool() ?: false
                val rep = client.call("queue_repeat").str() ?: "off"
                val cur = client.call("queue_current").obj()
                SwingUtilities.invokeLater {
                    coreVersion = version
                    coreReady = true
                    coreError = null
                    playbackState = st.lowercase()
                    playing = st.equals("Playing", ignoreCase = true)
                    positionMs = pos
                    preset = Preset.fromWire(curPreset)
                    shuffle = shuf
                    repeat = rep
                    cur?.let { refreshCurrentFromQueueItem(it) }
                }
                // Restore the persisted volume + search history.
                ui["volume"]?.toFloatOrNull()?.let { v ->
                    val clamped = v.coerceIn(0f, 1f)
                    SwingUtilities.invokeLater { volume = clamped }
                    runCatching { client.call("player_set_volume", mapOf("volume" to clamped)) }
                }
                ui["search_history"]?.let { raw ->
                    val hist = runCatching { parseJson(raw).strList() }.getOrDefault(emptyList())
                    SwingUtilities.invokeLater { searchHistory = hist }
                }
                startPolling()
                loadHome()
                refreshLibrary()
                refreshLocalTracks()
                refreshDownloads()
                loadSavedAlbums()
            } catch (t: Throwable) {
                runCatching {
                    baseDir.mkdirs()
                    File(baseDir, "last-error.log").writeText(
                        "user.dir=" + System.getProperty("user.dir") + "\n" + t.stackTraceToString(),
                    )
                }
                SwingUtilities.invokeLater {
                    coreError = t.message ?: t.toString()
                    coreReady = false
                    homeLoading = false
                }
            }
        }
    }

    fun shutdown() {
        pollRunning = false
        pollThread?.interrupt()
        runCatching { client.close() }
    }

    private fun refreshQueueBlocking() {
        val items = client.call("queue_items").arr()?.items ?: emptyList()
        val list = items.mapNotNull { item ->
            val o = item.obj() ?: return@mapNotNull null
            val id = o["id"].str() ?: return@mapNotNull null
            val thumb = o["thumbnail"].str() ?: o["art"].str()
            QueueUi(
                id = id,
                title = o["title"].str() ?: "",
                artist = o["artist"].str() ?: "",
                durationMs = o["duration_ms"].long() ?: 0L,
                art = known[id]?.art ?: artUrlFor(id, thumb),
            ).also { queueUi -> known.putIfAbsent(queueUi.id, queueUi.toTrack()) }
        }
        val curId = client.call("queue_current").obj()?.get("id").str()
        SwingUtilities.invokeLater {
            queue.clear()
            queue.addAll(list)
            currentId = curId
        }
    }

    private fun refreshCurrentFromQueueItem(o: J.Obj) {
        val id = o["id"].str() ?: return
        val t = trackForId(id) ?: Track(
            id = id,
            title = o["title"].str() ?: "Unknown title",
            artist = o["artist"].str() ?: "Unknown artist",
            durationMs = o["duration_ms"].long() ?: 0L,
            art = artUrlFor(id, null),
        ).also { known[id] = it }
        current = t
        currentId = id
        if (t.durationMs > 0) durationMs = t.durationMs
        loadPalette(t)
        loadLyricsFor(t, isLocalPlayback(t.id))
    }

    private fun trackForId(id: String): Track? {
        known[id]?.let { return it }
        val q = queue.firstOrNull { it.id == id } ?: return null
        val t = q.toTrack().copy(art = q.art ?: artUrlFor(id, null))
        known[id] = t
        return t
    }

    private fun loadPalette(t: Track) {
        scope.launch {
            val pal = runCatching { Artwork.paletteFor(t.art) }.getOrNull() ?: fallbackPalette(t.id)
            SwingUtilities.invokeLater { if (current?.id == t.id) palette = pal }
        }
    }

    // -------------------------------------------------------------- events

    private fun startPolling() {
        if (pollRunning) return
        pollRunning = true
        pollThread = Thread({
            while (pollRunning) {
                val events = runCatching { client.poll() }.getOrDefault(emptyList())
                for (event in events) runCatching { handleEvent(event) }
                try {
                    Thread.sleep(100)
                } catch (_: InterruptedException) {
                    break
                }
            }
        }, "core-poll").apply {
            isDaemon = true
            start()
        }
    }

    private fun handleEvent(event: J) {
        val o = event.obj() ?: return
        o["Player"]?.obj()?.let { p ->
            when (p["kind"].str()) {
                "progress" -> {
                    val pos = p["position_ms"].long()
                    val dur = p["duration_ms"].long()?.takeIf { it > 0 }
                    SwingUtilities.invokeLater {
                        if (pos != null) positionMs = pos
                        if (dur != null) {
                            durationMs = dur
                            applyLoadedDuration(currentId, dur)
                        }
                    }
                }
                "loaded" -> {
                    val dur = p["duration_ms"].long()?.takeIf { it > 0 }
                    if (dur != null) SwingUtilities.invokeLater {
                        durationMs = dur
                        applyLoadedDuration(currentId, dur)
                    }
                }
                "state" -> {
                    val s = (p["state"].str() ?: return@let).lowercase()
                    SwingUtilities.invokeLater {
                        playbackState = s
                        playing = s == "playing"
                    }
                    if (s == "paused" || s == "idle" || s == "ended") {
                        scope.launch {
                            val pos = runCatching { client.call("player_position_ms").long() }.getOrNull()
                            if (pos != null) SwingUtilities.invokeLater { positionMs = pos }
                        }
                    }
                }
                "ended" -> onEnded()
                "failed" -> {
                    val err = p["error"]
                    val msg = err.obj()?.get("message").str() ?: err.str() ?: "see core logs"
                    SwingUtilities.invokeLater {
                        playing = false
                        playbackState = "failed"
                    }
                    showToast("Playback failed: $msg")
                }
            }
        }
        o["DownloadFinished"]?.obj()?.let { _ ->
            refreshDownloads()
        }
        o["HealthChanged"]?.obj()?.let { h ->
            val overall = h["overall"].str()
            if (overall != null) SwingUtilities.invokeLater { health = overall }
        }
    }

    /** Fill in a real duration once Core opens the stream: current track,
     *  queue item, cached metadata and open detail/search lists all update,
     *  so rows stop showing "--:--" without replaying the stream. */
    private fun applyLoadedDuration(id: String?, dur: Long) {
        if (id == null || dur <= 0) return
        known[id]?.let { if (it.durationMs != dur) known[id] = it.copy(durationMs = dur) }
        if (current?.id == id && current?.durationMs != dur) current = current?.copy(durationMs = dur)
        val qi = queue.indexOfFirst { it.id == id }
        if (qi >= 0 && queue[qi].durationMs != dur) queue[qi] = queue[qi].copy(durationMs = dur)
        searchResults?.let { sr ->
            if (sr.songs.any { it.id == id && it.durationMs != dur }) {
                searchResults = sr.copy(songs = sr.songs.map { if (it.id == id) it.copy(durationMs = dur) else it })
            }
        }
        albumDetail?.let { ad ->
            if (ad.tracks.any { it.id == id && it.durationMs != dur }) {
                albumDetail = ad.copy(tracks = ad.tracks.map { if (it.id == id) it.copy(durationMs = dur) else it })
            }
        }
        artistDetail?.let { ad ->
            if (ad.topSongs.any { it.id == id && it.durationMs != dur }) {
                artistDetail = ad.copy(topSongs = ad.topSongs.map { if (it.id == id) it.copy(durationMs = dur) else it })
            }
        }
        remotePlaylistDetail?.let { pd ->
            if (pd.tracks.any { it.id == id && it.durationMs != dur }) {
                remotePlaylistDetail = pd.copy(tracks = pd.tracks.map { if (it.id == id) it.copy(durationMs = dur) else it })
            }
        }
        if (playlistEntries.any { it.track.id == id && it.track.durationMs != dur }) {
            playlistEntries = playlistEntries.map {
                if (it.track.id == id) it.copy(track = it.track.copy(durationMs = dur)) else it
            }
        }
    }

    private fun onEnded() {
        if (sleepTimerMode == "end") {
            scope.launch {
                runCatching { client.call("player_pause") }
                SwingUtilities.invokeLater {
                    playing = false
                    playbackState = "idle"
                    sleepTimerMode = "off"
                    sleepTimerEndsAt = 0L
                }
                showToast("Sleep timer: paused at end of track")
            }
            return
        }
        scope.launch {
            val advance = runCatching { client.call("queue_ended") }.getOrElse {
                showToast("Queue advance failed: ${it.message}")
                return@launch
            }
            val o = advance.obj()
            val play = o?.get("Play")?.obj()
            val replay = o?.get("Replay")?.obj()
            refreshQueueBlocking()
            val item = play ?: replay
            if (item == null) {
                SwingUtilities.invokeLater {
                    playing = false
                    playbackState = "idle"
                    positionMs = 0L
                }
                return@launch
            }
            val id = item["id"].str() ?: return@launch
            SwingUtilities.invokeLater { refreshCurrentFromQueueItem(item) }
            startPlayback(id, replay = replay != null)
        }
    }

    // ------------------------------------------------------------- playback

    private fun queueJson(t: Track): Map<String, Any?> =
        mapOf("id" to t.id, "title" to t.title, "artist" to t.artist, "duration_ms" to t.durationMs)

    fun knownTrack(id: String): Track? = known[id]

    private fun registerKnown(t: Track) {
        if (t.id.isNotEmpty()) known[t.id] = t
    }

    private fun splitArtistNames(raw: String): List<String> =
        raw.split(',', '&', ';').map { it.trim() }.filter { it.isNotEmpty() }.ifEmpty { listOf(raw.trim()) }

    /** Fetch a separate high-resolution cover through Core's metadata chain
     *  when a track is clicked. Core caches the metadata; the display layer
     *  upgrades provider URLs to the size chosen in Settings. */
    private fun fetchHighResCover(t: Track) {
        if (t.id.isBlank() || t.id.startsWith("local:")) return
        val key = "${t.id}:${coverMaxPx}"
        if (!coverRequests.add(key)) return
        scope.launch {
            runCatching {
                client.call(
                    "metadata_get",
                    mapOf(
                        "query" to mapOf(
                            "track_id" to t.id,
                            "title" to t.title,
                            "artists" to splitArtistNames(t.artist),
                            "duration_ms" to t.durationMs.takeIf { it > 0 },
                            "isrc" to null,
                        ),
                    ),
                )
            }.onSuccess { res ->
                val o = res.obj() ?: return@onSuccess
                val urls = o["artwork"].arr()?.items?.mapNotNull { it.obj()?.get("url").str() }.orEmpty()
                if (urls.isEmpty()) return@onSuccess
                val picked = urls.firstOrNull { it.contains("mzstatic") }
                    ?: urls.firstOrNull { it.contains("dzcdn") }
                    ?: urls.first()
                val hi = upgradeCoverUrl(picked, coverMaxPx) ?: picked
                SwingUtilities.invokeLater {
                    CoverArtwork.overrides[t.id] = hi
                    known[t.id] = (known[t.id] ?: t).copy(art = hi)
                    if (currentId == t.id && current?.id == t.id) current = current?.copy(art = hi)
                }
            }
        }
    }

    private fun parseTrack(o: J.Obj): Track {
        val id = o["id"].str() ?: ""
        val thumb = o["thumbnail"].str() ?: o["artwork_250"].str() ?: o["art"].str()
        val t = Track(
            id = id,
            title = o["title"].str() ?: "Unknown title",
            artist = o["artist"].str() ?: "Unknown artist",
            album = o["album"].str(),
            durationMs = o["duration_ms"].long() ?: 0L,
            explicit = o["explicit"].bool() ?: false,
            art = artUrlFor(id, thumb),
        )
        registerKnown(t)
        return t
    }

    /** Replace the core queue with [tracks] and start playing at [startIndex]. */
    fun playList(tracks: List<Track>, startIndex: Int) {
        if (tracks.isEmpty() || startIndex !in tracks.indices) return
        tracks.forEach { registerKnown(it) }
        val index = startIndex
        scope.launch {
            runCatching {
                client.call(
                    "queue_replace",
                    mapOf(
                        "items" to tracks.map { queueJson(it) },
                        "start" to index,
                    ),
                )
                val wasShuffle = shuffle
                if (wasShuffle) client.call("queue_set_shuffle", mapOf("on" to true))
                refreshQueueBlocking()
                val t = tracks[index]
                val local = localPathFor(t.id) != null
                SwingUtilities.invokeLater {
                    current = t
                    currentId = t.id
                    positionMs = 0
                    if (t.durationMs > 0) durationMs = t.durationMs
                    playbackState = "loading"
                }
                loadPalette(t)
                loadLyricsFor(t, local)
                if (!local) fetchHighResCover(t)
                startPlayback(t.id, replay = false)
            }.onFailure { showToast("Play failed: ${it.message}") }
        }
    }

    fun playTrack(track: Track, context: List<Track> = listOf(track)) {
        registerKnown(track)
        val idx = context.indexOfFirst { it.id == track.id }.let { if (it < 0) 0 else it }
        val list = if (context.any { it.id == track.id }) context else listOf(track)
        playList(list, idx)
    }

    /** Local file path for a My files entry or a finished download. Falls back
     *  to a fresh Core `downloads_list` call so a stale startup list can never
     *  send a downloaded track back through online streaming. */
    private fun localPathFor(id: String): String? {
        if (id.startsWith("local:")) {
            return id.removePrefix("local:").takeIf { it.isNotBlank() && File(it).isFile }
        }
        downloads.firstOrNull {
            it.trackId == id && it.status.equals("done", true) && it.path.isNotBlank() && File(it.path).isFile
        }?.let { return it.path }
        val res = runCatching { client.call("downloads_list") }.getOrNull() ?: return null
        val row = res.arr()?.items?.mapNotNull { it.obj() }.orEmpty().firstOrNull {
            it["track_id"].str() == id && it["status"].str().equals("done", true)
        } ?: return null
        val path = row["file_path"].str() ?: return null
        return path.takeIf { it.isNotBlank() && File(it).isFile }
    }

    private fun isLocalPlayback(id: String): Boolean =
        id.startsWith("local:") || downloads.any {
            it.trackId == id && it.status.equals("done", true) && it.path.isNotBlank() && File(it.path).isFile
        }

    /** Load [id] into Core's player: local files and finished downloads play
     *  from disk through `player_load_file`; everything else resolves online. */
    private fun loadTrackBlocking(id: String) {
        val localPath = localPathFor(id)
        if (localPath != null) {
            client.call("player_load_file", mapOf("track_id" to id, "path" to localPath))
        } else {
            client.call("resolve_and_load", mapOf("track_id" to id))
        }
    }

    /** Downloaded and local files must not trigger online metadata/lyrics. */
    private fun loadLyricsFor(t: Track, local: Boolean) {
        if (local) {
            lyricsTrackId = t.id
            SwingUtilities.invokeLater {
                lyrics = emptyList()
                lyricsState = "none"
                lyricsSource = null
            }
        } else {
            loadLyricsAsync(t)
        }
    }

    private fun startPlayback(id: String, replay: Boolean) {
        if (!replay) SwingUtilities.invokeLater { playbackState = "loading"; positionMs = 0L }
        runCatching {
            if (replay) {
                client.call("player_seek", mapOf("position_ms" to 0))
                client.call("player_play")
            } else {
                loadTrackBlocking(id)
                client.call("player_play")
            }
            recordHistory(id)
        }.onFailure { e ->
            playing = false
            playbackState = "failed"
            showToast("Play failed: ${e.message}")
        }
    }

    fun togglePlay() {
        val cur = current
        if (!playing && cur == null) {
            showToast("Nothing playing — pick a song first")
            return
        }
        val needsLoad = playbackState == "idle" || playbackState == "ended" || playbackState == "failed"
        scope.launch {
            runCatching {
                if (playing) {
                    client.call("player_pause")
                } else {
                    if (needsLoad && cur != null) {
                        SwingUtilities.invokeLater { playbackState = "loading" }
                        loadTrackBlocking(cur.id)
                    }
                    client.call("player_play")
                    if (needsLoad && cur != null) recordHistory(cur.id)
                }
            }.onFailure { e ->
                showToast("Play failed: ${e.message}")
            }
        }
    }

    fun seekTo(ms: Long) {
        val target = ms.coerceIn(0L, if (durationMs > 0) durationMs else ms)
        positionMs = target
        scope.launch {
            runCatching { client.call("player_seek", mapOf("position_ms" to target)) }
        }
    }

    // ---------------------------------------------------------- sleep timer

    fun setSleepTimer(minutes: Int) {
        sleepJob?.cancel()
        sleepTimerMode = "minutes"
        sleepTimerEndsAt = System.currentTimeMillis() + minutes * 60_000L
        sleepJob = scope.launch {
            delay(minutes * 60_000L)
            fadeOutAndPause()
        }
        showToast("Sleep timer: $minutes min")
    }

    fun sleepAtEndOfTrack() {
        sleepJob?.cancel()
        sleepTimerMode = "end"
        sleepTimerEndsAt = 0L
        showToast("Sleep timer: end of track")
    }

    fun turnOffSleepTimer() {
        sleepJob?.cancel()
        sleepTimerMode = "off"
        sleepTimerEndsAt = 0L
        showToast("Sleep timer turned off")
    }

    private suspend fun fadeOutAndPause() {
        val start = volume
        for (i in 1..20) {
            val v = start * (1f - i / 20f)
            runCatching { client.call("player_set_volume", mapOf("volume" to v)) }
            delay(150)
        }
        runCatching { client.call("player_pause") }
        runCatching { client.call("player_set_volume", mapOf("volume" to start)) }
        SwingUtilities.invokeLater {
            sleepTimerMode = "off"
            sleepTimerEndsAt = 0L
        }
        showToast("Sleep timer: paused")
    }

    fun applyAudioPayload(payload: Map<String, Any?>) {
        scope.launch {
            runCatching { client.call("player_set_audio", mapOf("settings" to payload)) }
                .onFailure { showToast("Audio settings failed: ${it.message}") }
        }
    }

    fun next() {
        scope.launch {
            runCatching {
                val adv = client.call("queue_next")
                val o = adv.obj()
                val play = o?.get("Play")?.obj() ?: o?.get("Replay")?.obj()
                refreshQueueBlocking()
                if (play == null) {
                    showToast("End of queue")
                } else {
                    val id = play["id"].str() ?: return@runCatching
                    SwingUtilities.invokeLater { refreshCurrentFromQueueItem(play) }
                    startPlayback(id, replay = false)
                }
            }.onFailure { showToast("Next failed: ${it.message}") }
        }
    }

    fun previous() {
        scope.launch {
            runCatching {
                val prev = client.call("queue_previous", mapOf("position_ms" to positionMs))
                val o = prev.obj()
                val play = o?.get("Play")?.obj()
                val restart = prev is J.Str && prev.value == "Restart"
                refreshQueueBlocking()
                when {
                    play != null -> {
                        val id = play["id"].str() ?: return@runCatching
                        SwingUtilities.invokeLater { refreshCurrentFromQueueItem(play) }
                        startPlayback(id, replay = false)
                    }
                    restart -> {
                        client.call("player_seek", mapOf("position_ms" to 0))
                        positionMs = 0
                        client.call("player_play")
                    }
                    else -> showToast("Start of queue")
                }
            }.onFailure { showToast("Previous failed: ${it.message}") }
        }
    }

    fun playQueueIndex(index: Int) {
        val list = queue.toList()
        if (index !in list.indices) return
        val wasShuffle = shuffle
        scope.launch {
            runCatching {
                client.call(
                    "queue_replace",
                    mapOf(
                        "items" to list.map { mapOf("id" to it.id, "title" to it.title, "artist" to it.artist, "duration_ms" to it.durationMs) },
                        "start" to index,
                    ),
                )
                if (wasShuffle) client.call("queue_set_shuffle", mapOf("on" to true))
                refreshQueueBlocking()
                val item = list[index]
                val t = trackForId(item.id) ?: item.toTrack()
                val local = localPathFor(item.id) != null
                SwingUtilities.invokeLater {
                    current = t
                    currentId = t.id
                    positionMs = 0
                    if (t.durationMs > 0) durationMs = t.durationMs
                }
                loadPalette(t)
                loadLyricsFor(t, local)
                if (!local) fetchHighResCover(t)
                startPlayback(item.id, replay = false)
            }.onFailure { showToast("Play failed: ${it.message}") }
        }
    }

    fun reorderQueue(newOrder: List<QueueUi>) {
        val start = newOrder.indexOfFirst { it.id == currentId }.let { if (it < 0) 0 else it }
        val wasShuffle = shuffle
        scope.launch {
            runCatching {
                client.call(
                    "queue_replace",
                    mapOf(
                        "items" to newOrder.map { mapOf("id" to it.id, "title" to it.title, "artist" to it.artist, "duration_ms" to it.durationMs) },
                        "start" to start,
                    ),
                )
                if (wasShuffle) client.call("queue_set_shuffle", mapOf("on" to true))
                refreshQueueBlocking()
            }.onFailure { showToast("Reorder failed: ${it.message}") }
        }
    }

    fun addToQueue(track: Track) {
        registerKnown(track)
        scope.launch {
            runCatching {
                client.call("queue_push_back", mapOf("item" to queueJson(track)))
                refreshQueueBlocking()
                showToast("Added to queue: ${track.title}")
            }.onFailure { showToast("Queue: ${it.message}") }
        }
    }

    fun playNext(track: Track) {
        registerKnown(track)
        val currentIndex = queue.indexOfFirst { it.id == currentId }
        if (currentIndex < 0) {
            addToQueue(track)
            return
        }
        val next = queue.toList().toMutableList()
        next.add(currentIndex + 1, QueueUi(track.id, track.title, track.artist, track.durationMs, track.art))
        val wasShuffle = shuffle
        scope.launch {
            runCatching {
                client.call(
                    "queue_replace",
                    mapOf(
                        "items" to next.map { mapOf("id" to it.id, "title" to it.title, "artist" to it.artist, "duration_ms" to it.durationMs) },
                        "start" to currentIndex,
                    ),
                )
                if (wasShuffle) client.call("queue_set_shuffle", mapOf("on" to true))
                refreshQueueBlocking()
                showToast("Playing next: ${track.title}")
            }.onFailure { showToast("Queue failed: ${it.message}") }
        }
    }

    fun applyShuffle(on: Boolean) {
        scope.launch {
            runCatching {
                client.call("queue_set_shuffle", mapOf("on" to on))
                SwingUtilities.invokeLater { shuffle = on }
                refreshQueueBlocking()
            }.onFailure { showToast("Shuffle: ${it.message}") }
        }
    }

    fun cycleRepeat() {
        val next = when (repeat) {
            "off" -> "all"
            "all" -> "one"
            else -> "off"
        }
        scope.launch {
            runCatching {
                client.call("queue_set_repeat", mapOf("mode" to next))
                SwingUtilities.invokeLater { repeat = next }
            }.onFailure { showToast("Repeat: ${it.message}") }
        }
    }

    fun changeVolume(v: Float) {
        val clamped = v.coerceIn(0f, 1f)
        volume = clamped
        scope.launch {
            runCatching { client.call("player_set_volume", mapOf("volume" to clamped)) }
        }
    }

    fun selectPreset(p: Preset) {
        scope.launch {
            runCatching {
                val applied = client.call("player_set_preset", mapOf("preset" to p.wire, "force" to false))
                val result = Preset.fromWire(applied.str() ?: p.wire)
                SwingUtilities.invokeLater {
                    preset = result
                    if (result != p) {
                        showToast("Preset ignored: Song quality is Low (Performance tier)")
                    } else {
                        showToast("Preset: ${result.label} applied")
                    }
                }
            }.onFailure { showToast("Preset failed: ${it.message}") }
        }
    }

    // ---------------------------------------------------------------- home

    /** Sidebar banner Radio: starts playback from a shuffled mix of the
     *  tracks on the home shelves, recent history and liked songs. */
    fun playRadio() {
        val picks = LinkedHashMap<String, Track>()
        fun offer(t: Track) {
            if (t.id.isNotBlank()) picks.putIfAbsent(t.id, t)
        }
        recent.forEach(::offer)
        homeShelves.forEach { shelf ->
            shelf.items
                .filter { (it.kind == "track" || it.kind == "video") && it.id.isNotBlank() }
                .forEach { item ->
                    offer(
                        Track(
                            item.id, item.title, item.subtitle ?: "Unknown artist",
                            durationMs = item.durationMs ?: 0L, art = artUrlFor(item.id, item.thumb),
                        ),
                    )
                }
        }
        liked.forEach(::offer)
        val mix = picks.values.shuffled().take(60)
        if (mix.isEmpty()) {
            showToast("Like or play a few tracks to start Radio")
            return
        }
        playList(mix, 0)
        showToast("Playing Radio · ${mix.size} tracks")
    }

    /** Riff 0.8.2 Home "Top chart": tracks of the first playlist in the Core
     *  charts feed. Real Core data; the section stays hidden if it fails. */
    private fun loadChartFeed() {
        val seq = chartLoadSeq.incrementAndGet()
        scope.launch {
            runCatching {
                val feed = client.call("browse_feed", mapOf("kind" to "charts")).obj()
                    ?.get("feed")?.obj()
                val shelves = feed?.get("shelves").arr()?.items ?: emptyList()
                val playlistId = shelves.asSequence()
                    .mapNotNull { it.obj()?.get("items").arr()?.items }
                    .flatten()
                    .mapNotNull { it.obj() }
                    .firstOrNull { it["kind"].str() == "playlist" }
                    ?.get("id").str()
                if (playlistId != null) {
                    val detail = client.call("browse_playlist", mapOf("browse_id" to playlistId)).obj()
                    val tracks = detail?.get("tracks").arr()?.items
                        ?.mapNotNull { it.obj()?.let(::parseHit) } ?: emptyList()
                    if (tracks.isNotEmpty() && seq == chartLoadSeq.get()) {
                        SwingUtilities.invokeLater {
                            if (seq == chartLoadSeq.get()) {
                                chartTracks = tracks
                                chartPlaylistId = playlistId
                            }
                        }
                    }
                }
            }
        }
    }

    fun loadHome() {
        val seq = homeLoadSeq.incrementAndGet()
        homeLoading = true
        homeError = null
        // Home shelves and Top chart load together so a region change refreshes
        // both without waiting for the other request.
        loadChartFeed()
        scope.launch {
            runCatching { client.call("browse_feed", mapOf("kind" to "home")) }
                .onSuccess { res ->
                    val o = res.obj()
                    val feed = o?.get("feed")?.obj()
                    val shelves = feed?.get("shelves").arr()?.items?.mapNotNull { s ->
                        val so = s.obj() ?: return@mapNotNull null
                        val kind = so["kind"].str() ?: "mixed"
                        val items = so["items"].arr()?.items?.mapNotNull { item ->
                            val io = item.obj() ?: return@mapNotNull null
                            ShelfItemUi(
                                id = io["id"].str() ?: return@mapNotNull null,
                                kind = io["kind"].str() ?: "track",
                                title = io["title"].str() ?: "",
                                subtitle = io["subtitle"].str(),
                                thumb = io["thumbnail"].str(),
                                durationMs = io["duration_ms"].long(),
                                round = kind == "artists" || io["kind"].str() == "artist",
                            )
                        } ?: emptyList()
                        ShelfUi(so["title"].str() ?: "", items)
                    } ?: emptyList()
                    if (seq == homeLoadSeq.get()) {
                        SwingUtilities.invokeLater {
                            if (seq == homeLoadSeq.get()) {
                                homeShelves = shelves
                                homeLoading = false
                                homeError = null
                                homeLoadedOnce = true
                                homeStale = o?.get("stale").bool() ?: false
                                homeOffline = o?.get("offline").bool() ?: false
                            }
                        }
                    }
                }
                .onFailure { e ->
                    if (seq == homeLoadSeq.get()) {
                        SwingUtilities.invokeLater {
                            if (seq == homeLoadSeq.get()) {
                                homeLoading = false
                                homeLoadedOnce = true
                                if (homeShelves.isEmpty()) homeError = e.message
                            }
                        }
                    }
                }
        }
    }

    // -------------------------------------------------------------- search

    fun search(query: String) {
        val q = query.trim()
        val seq = ++searchSeq
        if (q.isEmpty()) {
            searchResults = null
            searchLoading = false
            searchError = null
            return
        }
        searchLoading = true
        searchError = null
        searchResults = null
        scope.launch {
            runCatching { client.call("search_all", mapOf("query" to q)) }
                .onSuccess { res ->
                    val parsed = parseSearch(res)
                    if (seq == searchSeq) SwingUtilities.invokeLater {
                        searchResults = parsed
                        searchLoading = false
                        searchError = null
                    }
                }
                .onFailure { e ->
                    if (seq == searchSeq) SwingUtilities.invokeLater {
                        searchLoading = false
                        searchError = e.message
                        searchResults = null
                    }
                }
        }
    }

    fun addSearchHistory(q: String) {
        val query = q.trim()
        if (query.isEmpty() || searchHistory.firstOrNull() == query) return
        val next = (listOf(query) + searchHistory.filter { it != query }).take(12)
        SwingUtilities.invokeLater { searchHistory = next }
        val map = readUiSettings().toMutableMap()
        map["search_history"] = toJson(next)
        writeUiSettings(map)
    }

    private fun parseSearch(res: J): SearchUi {
        val o = res.obj() ?: return SearchUi(emptyList(), emptyList(), emptyList(), emptyList(), false, false)
        val songs = o["songs"].arr()?.items?.mapNotNull { it.obj()?.let(::parseTrack) } ?: emptyList()
        val albums = o["albums"].arr()?.items?.mapNotNull { a ->
            val ao = a.obj() ?: return@mapNotNull null
            AlbumUi(
                browseId = ao["browse_id"].str() ?: "",
                title = ao["title"].str() ?: "",
                artist = ao["artist"].str(),
                year = ao["year"].str(),
                thumb = ao["thumbnail"].str(),
                trackCount = ao["track_count"].long(),
            )
        } ?: emptyList()
        val artists = o["artists"].arr()?.items?.mapNotNull { a ->
            val ao = a.obj() ?: return@mapNotNull null
            ArtistUi(
                browseId = ao["browse_id"].str() ?: "",
                name = ao["name"].str() ?: "",
                subscribers = ao["subscribers"].str(),
                thumb = ao["thumbnail"].str(),
            )
        } ?: emptyList()
        val playlists = o["playlists"].arr()?.items?.mapNotNull { p ->
            val po = p.obj() ?: return@mapNotNull null
            PlaylistHitUi(
                browseId = po["browse_id"].str() ?: "",
                title = po["title"].str() ?: "",
                author = po["author"].str(),
                trackCount = po["track_count"].long(),
                thumb = po["thumbnail"].str(),
            )
        } ?: emptyList()
        return SearchUi(
            songs = songs,
            albums = albums,
            artists = artists,
            playlists = playlists,
            local = o["local"].bool() ?: false,
            fallback = o["fallback"].bool() ?: false,
        )
    }

    // ------------------------------------------------------------- library

    fun refreshLibrary() {
        libraryLoading = true
        scope.launch {
            runCatching { client.call("library_list_liked") }.onSuccess { res ->
                val list = res.arr()?.items?.mapNotNull { it.obj()?.let(::parseTrack) } ?: emptyList()
                SwingUtilities.invokeLater {
                    liked = list
                    likedIds = list.map { it.id }.toSet()
                }
            }
            refreshRecent()
            runCatching { client.call("library_list_playlists") }.onSuccess { res ->
                val list = res.arr()?.items?.mapNotNull { item ->
                    val o = item.obj() ?: return@mapNotNull null
                    PlaylistUi(
                        id = o["id"].long() ?: return@mapNotNull null,
                        title = o["title"].str() ?: "",
                        description = o["description"].str(),
                        isLiked = o["is_liked"].bool() ?: false,
                        source = o["source"].str() ?: "local",
                    )
                } ?: emptyList()
                SwingUtilities.invokeLater { playlists = list }
            }
            SwingUtilities.invokeLater { libraryLoading = false }
        }
    }

    fun refreshRecent() {
        scope.launch {
            runCatching { client.call("library_recent", mapOf("limit" to 60)) }.onSuccess { res ->
                val list = res.arr()?.items?.mapNotNull { item ->
                    val o = item.obj() ?: return@mapNotNull null
                    o["track"]?.obj()?.let(::parseTrack)
                } ?: emptyList()
                SwingUtilities.invokeLater { recent = list }
            }
        }
    }

    fun clearHistory() {
        scope.launch {
            runCatching { client.call("library_clear_history") }
                .onSuccess {
                    SwingUtilities.invokeLater { recent = emptyList() }
                    showToast("History cleared")
                    refreshRecent()
                }
                .onFailure { showToast("Clear history failed: ${it.message}") }
        }
    }

    fun applyRecommendationCountry(code: String) {
        val norm = normalizeCountryCode(code)
        if (norm == recommendationCountry) return
        recommendationCountry = norm
        // Drop old-country recommendations and stale in-flight loads at once.
        homeLoadSeq.incrementAndGet()
        chartLoadSeq.incrementAndGet()
        SwingUtilities.invokeLater {
            homeShelves = emptyList()
            chartTracks = emptyList()
            chartPlaylistId = null
            homeLoading = true
            homeError = null
            homeStale = false
        }
        scope.launch {
            runCatching {
                client.call("browse_set_region", mapOf("region" to norm.takeIf { it.isNotBlank() }))
            }.onSuccess {
                loadHome()
            }.onFailure { e ->
                SwingUtilities.invokeLater { homeLoading = false }
                showToast("Country change failed: ${e.message}")
            }
        }
    }

    private fun recordHistory(id: String) {
        scope.launch {
            val t = current?.takeIf { it.id == id } ?: known[id]
                ?: queue.firstOrNull { it.id == id }?.toTrack() ?: return@launch
            val dur = t.durationMs.takeIf { it > 0 } ?: durationMs
            val full = if (t.durationMs > 0) t else t.copy(durationMs = dur)
            runCatching {
                client.call("library_upsert_track", mapOf("track" to libraryTrackJson(full)))
                client.call("library_record_play", mapOf("track_id" to id, "duration_ms" to dur))
            }.onSuccess { refreshRecent() }
        }
    }

    fun playPlaylist(playlist: PlaylistUi) {
        scope.launch {
            runCatching { client.call("library_playlist_tracks", mapOf("playlist_id" to playlist.id)) }
                .onSuccess { res ->
                    val tracks = res.arr()?.items?.mapNotNull { item ->
                        item.obj()?.get("track")?.obj()?.let(::parseTrack)
                    } ?: emptyList()
                    if (tracks.isEmpty()) {
                        showToast("${playlist.title} is empty")
                    } else {
                        playList(tracks, 0)
                    }
                }
                .onFailure { showToast("Playlist: ${it.message}") }
        }
    }

    fun saveSearchPlaylist(hit: PlaylistHitUi, onDone: (Boolean) -> Unit = {}) {
        scope.launch {
            runCatching {
                showToast("Adding playlist to library...")
                val detail = client.call("browse_playlist", mapOf("browse_id" to hit.browseId)).obj()
                    ?: error("Empty playlist reply")
                val tracks = detail["tracks"]?.arr()?.items?.mapNotNull { it.obj()?.let(::parseHit) } ?: emptyList()
                if (tracks.isEmpty()) error("Playlist has no tracks")
                val created = client.call(
                    "library_create_playlist",
                    mapOf(
                        "title" to (detail["title"]?.str() ?: hit.title),
                        "description" to detail["description"]?.str()?.takeIf { it.isNotBlank() },
                    ),
                ).obj() ?: error("Could not create playlist")
                val playlistId = created["id"]?.long() ?: error("Could not create playlist")
                for (track in tracks) {
                    client.call("library_upsert_track", mapOf("track" to libraryTrackJson(track)))
                    client.call("library_add_to_playlist", mapOf("playlist_id" to playlistId, "track_id" to track.id))
                }
                tracks.size
            }.onSuccess { count ->
                showToast("Playlist added to your library ($count tracks)")
                refreshLibrary()
                SwingUtilities.invokeLater { onDone(true) }
            }.onFailure { error ->
                showToast(error.message ?: "Could not import playlist")
                SwingUtilities.invokeLater { onDone(false) }
            }
        }
    }

    fun toggleLike(track: Track) {
        registerKnown(track)
        val like = track.id !in likedIds
        scope.launch {
            runCatching {
                if (like) {
                    client.call("library_upsert_track", mapOf("track" to libraryTrackJson(track)))
                }
                client.call("library_set_liked", mapOf("track_id" to track.id, "liked" to like))
                showToast(if (like) "Added to Liked Songs" else "Removed from Liked Songs")
                refreshLibrary()
            }.onFailure { showToast("Like failed: ${it.message}") }
        }
    }

    private fun libraryTrackJson(t: Track): Map<String, Any?> = mapOf(
        "id" to t.id,
        "title" to t.title,
        "artist" to t.artist,
        "album" to t.album,
        "duration_ms" to t.durationMs,
        "isrc" to null,
        "video_id" to t.id.removePrefix("yt:").takeIf { t.id.startsWith("yt:") },
        "release_year" to null,
        "genre" to null,
        "explicit" to t.explicit,
        "artwork_250" to upgradeCoverUrl(CoverArtwork.overrides[t.id] ?: t.art, coverMaxPx),
        "source" to if (t.id.startsWith("yt:")) "ytm" else "local",
    )

    // ----------------------------------------------------------- download folder

    fun downloadFolderPath(): String = coreSettings.downloadDir?.takeIf { it.isNotBlank() }
        ?: File(System.getProperty("user.home"), "Music/infi-G").absolutePath

    fun openDownloadFolder() {
        runCatching {
            val dir = File(downloadFolderPath())
            dir.mkdirs()
            Desktop.getDesktop().open(dir)
        }.onFailure { showToast("Could not open folder: ${it.message}") }
    }

    fun openDownloadInFolder(path: String?) {
        if (path.isNullOrBlank()) { openDownloadFolder(); return }
        val file = File(path)
        runCatching {
            if (System.getProperty("os.name").orEmpty().lowercase().contains("win")) {
                ProcessBuilder("explorer.exe", "/select,${file.absolutePath}").start()
            } else {
                Desktop.getDesktop().open(file.parentFile ?: file)
            }
        }.onFailure { openDownloadFolder() }
    }

    fun openFile(path: String) {
        runCatching {
            val file = File(path)
            if (!file.exists()) { showToast("File is missing: ${file.name}"); return }
            Desktop.getDesktop().open(file)
        }.onFailure { showToast("Could not open file: ${it.message}") }
    }

    // ----------------------------------------------------------- downloads

    fun refreshDownloads() {
        downloadsLoading = true
        scope.launch {
            runCatching { client.call("downloads_list") }.onSuccess { res ->
                val list = res.arr()?.items?.mapNotNull { item ->
                    val o = item.obj() ?: return@mapNotNull null
                    DownloadUi(
                        trackId = o["track_id"].str() ?: return@mapNotNull null,
                        path = o["file_path"].str() ?: "",
                        format = o["format"].str() ?: "",
                        bitrate = o["bitrate"].long(),
                        status = o["status"].str() ?: "queued",
                        error = o["error_message"].str(),
                        size = o["file_size"].long() ?: 0L,
                        downloadedAt = o["downloaded_at"].long() ?: 0L,
                        updatedAt = o["updated_at"].long() ?: 0L,
                    )
                } ?: emptyList()
                val info = mutableMapOf<String, LocalAudioInfo>()
                for (d in list) {
                    if (d.status.equals("done", true) && d.path.isNotBlank() && File(d.path).isFile) {
                        inspectLocalBlocking(d.path)?.let { info[d.path] = it }
                    }
                }
                SwingUtilities.invokeLater {
                    downloads = list
                    downloadInfo = info
                    downloadsLoading = false
                }
            }.onFailure {
                SwingUtilities.invokeLater { downloadsLoading = false }
            }
        }
    }

    private fun inspectLocalBlocking(path: String): LocalAudioInfo? {
        val o = runCatching { client.call("local_inspect_file", mapOf("path" to path)) }.getOrNull()?.obj()
            ?: return null
        return LocalAudioInfo(
            title = o["title"].str(),
            artist = o["artist"].str(),
            album = o["album"].str(),
            durationMs = o["duration_ms"].long() ?: 0L,
            format = o["format"].str(),
            bitrateKbps = o["bitrate_kbps"].long(),
        )
    }

    fun playDownloaded(d: DownloadUi) {
        if (d.status.lowercase() != "done" || d.path.isBlank()) return
        if (currentId == d.trackId) {
            togglePlay()
            return
        }
        val file = File(d.path)
        if (!file.isFile) {
            showToast("File is missing: ${file.name}")
            refreshDownloads()
            return
        }
        val known = knownTrack(d.trackId)
        val stem = file.nameWithoutExtension
        val fallbackArtist = if (stem.contains(" - ")) stem.substringBefore(" - ").trim() else "Downloaded track"
        val fallbackTitle = if (stem.contains(" - ")) stem.substringAfter(" - ").trim() else stem.ifBlank { "Downloaded track" }
        val track = known ?: Track(
            id = d.trackId,
            title = fallbackTitle,
            artist = fallbackArtist,
        )
        playList(listOf(track), 0)
    }

    fun deleteDownload(d: DownloadUi) {
        scope.launch {
            runCatching {
                if (currentId == d.trackId) {
                    runCatching { client.call("player_stop") }
                    SwingUtilities.invokeLater {
                        current = null
                        currentId = null
                        playing = false
                        playbackState = "idle"
                        positionMs = 0L
                        durationMs = 0L
                        lyrics = emptyList()
                        lyricsTrackId = null
                    }
                }
                client.call("downloads_delete", mapOf("track_id" to d.trackId))
                SwingUtilities.invokeLater { downloadInfo = downloadInfo - d.path }
                refreshDownloads()
                showToast("Deleted download")
            }.onFailure { showToast("Delete failed: ${it.message}") }
        }
    }

    fun downloadTrack(track: Track) {
        registerKnown(track)
        if (!inFlightDownloads.add(track.id)) {
            showToast("Already downloading: ${track.title}")
            return
        }
        SwingUtilities.invokeLater { downloadBusy = downloadBusy + track.id }
        val dir = downloadFolderPath()
        val format = coreSettings.downloadFormat
        showLoadingToast("Resolving download: ${track.title}")
        scope.launch {
            var message: String
            try {
                val url = client.call("resolve_url", mapOf("track_id" to track.id)).str()
                    ?: throw CoreCallException("no stream url")
                showLoadingToast("Downloading: ${track.title}")
                File(dir).mkdirs()
                client.call("library_upsert_track", mapOf("track" to libraryTrackJson(track)))
                val request = mapOf(
                    "track" to libraryTrackJson(track),
                    "source" to mapOf("Url" to url),
                    "dest_dir" to dir,
                    "format" to format,
                )
                val result = client.call("downloads_download", mapOf("request" to request))
                val o = result.obj()
                val status = o?.get("status").str() ?: ""
                val error = o?.get("error_message").str()
                message = when {
                    status == "done" -> "Downloaded: ${track.title}"
                    status == "failed" -> "Download failed: ${error ?: "unknown error"}"
                    else -> "Download ${status.ifBlank { "finished" }}: ${track.title}"
                }
                refreshDownloads()
                if (status == "done") refreshLibrary()
            } catch (e: Exception) {
                message = "Download failed: ${e.message ?: "unknown error"}"
            } finally {
                inFlightDownloads.remove(track.id)
                SwingUtilities.invokeLater { downloadBusy = downloadBusy - track.id }
            }
            showToast(message)
        }
    }

    // -------------------------------------------------------------- lyrics

    fun loadLyricsAsync(t: Track) {
        lyricsTrackId = t.id
        SwingUtilities.invokeLater {
            lyrics = emptyList()
            lyricsState = "loading"
            lyricsSource = null
        }
        scope.launch {
            val query = mapOf(
                "track_id" to t.id,
                "title" to t.title,
                "artists" to listOf(t.artist),
                "album" to t.album,
                "audio_ms" to null,
                "metadata_ms" to t.durationMs.takeIf { it > 0 },
            )
            runCatching { client.call("lyrics_get", mapOf("query" to query)) }
                .onSuccess { res ->
                    if (lyricsTrackId != t.id) return@onSuccess
                    val o = res.obj()
                    val won = o?.get("Won")?.obj()
                    val instrumental = o?.fields?.containsKey("Instrumental") == true
                    val lines: List<LyricLineUi>
                    val state: String
                    val source: String?
                    if (won != null) {
                        val winner = won["winner"]?.obj()
                        lines = winner?.get("lines").arr()?.items?.mapNotNull { l ->
                            val lo = l.obj() ?: return@mapNotNull null
                            LyricLineUi(lo["start_ms"].long(), lo["text"].str() ?: return@mapNotNull null)
                        } ?: emptyList()
                        val prov = winner?.get("provider").str()
                            ?: winner?.get("provenance")?.obj()?.get("provider").str()
                        source = prov
                        state = if (lines.isEmpty()) "missing" else "ok"
                    } else if (instrumental) {
                        lines = emptyList()
                        source = null
                        state = "instrumental"
                    } else {
                        lines = emptyList()
                        source = null
                        state = "missing"
                    }
                    SwingUtilities.invokeLater {
                        if (lyricsTrackId == t.id) {
                            lyrics = lines
                            lyricsState = state
                            lyricsSource = source
                        }
                    }
                }
                .onFailure {
                    if (lyricsTrackId == t.id) SwingUtilities.invokeLater { lyricsState = "error" }
                }
        }
    }

    fun retryLyrics() {
        current?.let { loadLyricsAsync(it) }
    }

    fun saveCustomLyrics(text: String) {
        val t = current ?: run { showToast("Nothing playing"); return }
        scope.launch {
            runCatching {
                client.call(
                    "lyrics_save_custom",
                    mapOf("title" to t.title, "artist" to t.artist, "text" to text),
                )
            }.onSuccess {
                showToast(if (text.isBlank()) "Lyrics removed" else "Custom lyrics saved")
                loadLyricsAsync(t)
            }.onFailure { showToast("Save lyrics failed: ${it.message}") }
        }
    }

    // ------------------------------------------------------------ settings

    private fun refreshSettingsBlocking() {
        val o = client.call("settings_snapshot").obj() ?: return
        val cs = CoreSettings(
            audioQuality = o["audio_quality"].str() ?: "high",
            onlineLyrics = o["online_lyrics"].bool() ?: true,
            onlineMetadata = o["online_metadata"].bool() ?: true,
            downloadFormat = o["download_format"].str() ?: "m4a",
            downloadDir = o["download_dir"].str(),
            scrobble = o["scrobble_enabled"].bool() ?: true,
            crashReports = o["crash_reports_enabled"].bool() ?: true,
        )
        SwingUtilities.invokeLater { coreSettings = cs }
    }

    fun saveCoreSettings(cs: CoreSettings) {
        SwingUtilities.invokeLater { coreSettings = cs }
        scope.launch {
            runCatching {
                client.call(
                    "settings_save",
                    mapOf(
                        "settings" to mapOf(
                            "audio_quality" to cs.audioQuality,
                            "online_lyrics" to cs.onlineLyrics,
                            "online_metadata" to cs.onlineMetadata,
                            "download_format" to cs.downloadFormat,
                            "download_dir" to cs.downloadDir,
                            "scrobble_enabled" to cs.scrobble,
                            "crash_reports_enabled" to cs.crashReports,
                        ),
                    ),
                )
            }.onFailure { showToast("Settings save failed: ${it.message}") }
        }
    }

    fun runHealthCheck() {
        scope.launch {
            showToast("Running source health check…")
            runCatching { client.call("health_run") }
                .onSuccess { res ->
                    val overall = res.obj()?.get("overall").str() ?: "?"
                    SwingUtilities.invokeLater { health = overall }
                    showToast("Health: $overall")
                }
                .onFailure { showToast("Health check failed: ${it.message}") }
        }
    }

    // ------------------------------------------------------- UI persistence

    private val uiFile: File get() = File(baseDir, "ui-settings.json")

    fun readUiSettings(): Map<String, String> = runCatching {
        parseJson(uiFile.readText()).obj()?.fields?.mapNotNull { (k, v) ->
            v.str()?.let { k to it }
        }?.toMap() ?: emptyMap()
    }.getOrDefault(emptyMap())

    fun writeUiSettings(map: Map<String, String>) {
        runCatching {
            baseDir.mkdirs()
            uiFile.writeText(toJson(map))
        }
    }

    fun persistUiValue(key: String, value: String) {
        val map = readUiSettings().toMutableMap()
        map[key] = value
        writeUiSettings(map)
    }

    // --- settings modal (Riff #view-settings overlay)
    var settingsOpen by mutableStateOf(false)
    var karaokeOpen by mutableStateOf(false)
    fun openKaraoke() { karaokeOpen = true }
    fun closeKaraoke() { karaokeOpen = false }
    var settingsCategory by mutableStateOf("interface")
    fun openSettings(category: String? = null) {
        if (category != null) settingsCategory = category
        settingsOpen = true
    }
    fun closeSettings() { settingsOpen = false }

    // --- navigation + browse detail (Riff views; Core owns all data)
    var view by mutableStateOf("discover")
    var myFilesTab by mutableStateOf("local") // "local" | "downloads"
    private val backStack = mutableStateListOf<String>()
    fun navigate(v: String) {
        val dest = if (v == "downloads") { myFilesTab = "downloads"; "local" } else v
        if (dest == view) return
        backStack.add(view)
        view = dest
    }
    fun resetTo(v: String) {
        backStack.clear()
        if (v == "downloads") {
            myFilesTab = "downloads"
            view = "local"
        } else {
            view = v
        }
    }
    fun goBack() {
        view = if (backStack.isNotEmpty()) backStack.removeAt(backStack.lastIndex) else "discover"
    }

    var detailLoading by mutableStateOf(false)
    var detailError by mutableStateOf<String?>(null)
    var albumDetail by mutableStateOf<AlbumDetailUi?>(null)
    var artistDetail by mutableStateOf<ArtistDetailUi?>(null)
    var remotePlaylistDetail by mutableStateOf<PlaylistDetailUi?>(null)

    private fun parseHit(o: J.Obj): Track? {
        val id = o["id"].str() ?: return null
        val t = Track(
            id = id,
            title = o["title"].str() ?: "Unknown title",
            artist = o["artist"].str() ?: "Unknown artist",
            album = o["album"].str(),
            durationMs = o["duration_ms"].long() ?: 0L,
            explicit = o["explicit"].bool() ?: false,
            art = artUrlFor(id, o["thumbnail"].str()),
        )
        registerKnown(t)
        return t
    }
    private fun parseAlbumHit(o: J.Obj) = AlbumUi(
        browseId = o["browse_id"].str() ?: "",
        title = o["title"].str() ?: "",
        artist = o["artist"].str(),
        year = o["year"].str(),
        thumb = o["thumbnail"].str(),
        trackCount = o["track_count"].long(),
    )

    fun openAlbum(browseId: String) {
        if (browseId.isBlank()) return
        detailLoading = true; detailError = null
        navigate("album")
        scope.launch {
            runCatching { client.call("browse_album", mapOf("browse_id" to browseId)) }
                .onSuccess { res ->
                    val o = res.obj()
                    val detail = o?.let { d ->
                        AlbumDetailUi(
                            browseId = d["browse_id"].str() ?: browseId,
                            title = d["title"].str() ?: "Album",
                            artist = d["artist"].str(),
                            artists = d["artists"].arr()?.items?.mapNotNull { it.str() } ?: emptyList(),
                            albumType = d["album_type"].str(),
                            year = d["year"].str(),
                            description = d["description"].str(),
                            thumbnail = d["thumbnail"].str(),
                            trackCount = d["track_count"].long(),
                            duration = d["duration"].str(),
                            explicit = d["explicit"].bool() ?: false,
                            tracks = d["tracks"].arr()?.items?.mapNotNull { it.obj()?.let(::parseHit) } ?: emptyList(),
                        )
                    }
                    SwingUtilities.invokeLater {
                        albumDetail = detail; detailLoading = false
                        detailError = if (detail == null) "Empty album reply" else null
                        detail?.tracks?.forEach { registerKnown(it) }
                    }
                }
                .onFailure { e -> SwingUtilities.invokeLater { detailLoading = false; detailError = e.message } }
        }
    }

    fun openArtist(browseId: String) {
        if (browseId.isBlank()) return
        detailLoading = true; detailError = null
        navigate("artist")
        scope.launch {
            runCatching { client.call("browse_artist", mapOf("browse_id" to browseId)) }
                .onSuccess { res ->
                    val o = res.obj()
                    val detail = o?.let { d ->
                        ArtistDetailUi(
                            browseId = d["browse_id"].str() ?: browseId,
                            name = d["name"].str() ?: "Artist",
                            description = d["description"].str(),
                            subscribers = d["subscribers"].str(),
                            monthlyListeners = d["monthly_listeners"].str(),
                            thumbnail = d["thumbnail"].str(),
                            topSongs = d["top_songs"].arr()?.items?.mapNotNull { it.obj()?.let(::parseHit) } ?: emptyList(),
                            albums = d["albums"].arr()?.items?.mapNotNull { it.obj()?.let(::parseAlbumHit) } ?: emptyList(),
                            singles = d["singles"].arr()?.items?.mapNotNull { it.obj()?.let(::parseAlbumHit) } ?: emptyList(),
                        )
                    }
                    SwingUtilities.invokeLater {
                        artistDetail = detail; detailLoading = false
                        detailError = if (detail == null) "Empty artist reply" else null
                        detail?.topSongs?.forEach { registerKnown(it) }
                    }
                }
                .onFailure { e -> SwingUtilities.invokeLater { detailLoading = false; detailError = e.message } }
        }
    }

    fun openArtistByName(rawName: String) {
        val name = splitArtistNames(rawName).firstOrNull().orEmpty()
        if (name.isBlank()) return
        scope.launch {
            runCatching { client.call("search_artists", mapOf("query" to name)) }.onSuccess { res ->
                val hits = res.obj()?.get("hits").arr()?.items?.mapNotNull { it.obj() } ?: emptyList()
                val pick = hits.firstOrNull { (it["name"].str() ?: "").equals(name, true) } ?: hits.firstOrNull()
                val id = pick?.get("browse_id").str()
                if (id != null) SwingUtilities.invokeLater { openArtist(id) }
                else showToast("Artist not found: $name")
            }.onFailure { showToast("Artist lookup failed: ${it.message}") }
        }
    }

    fun openArtistForTrack(track: Track) = openArtistByName(track.artist)

    fun openAlbumForTrack(track: Track) {
        val album = track.album?.takeIf { it.isNotBlank() }
        if (album == null) { showToast("No album for this track"); return }
        scope.launch {
            runCatching { client.call("search_albums", mapOf("query" to "${track.artist} $album")) }.onSuccess { res ->
                val hits = res.obj()?.get("hits").arr()?.items?.mapNotNull { it.obj()?.let(::parseAlbumHit) } ?: emptyList()
                val pick = hits.firstOrNull { it.title.equals(album, true) } ?: hits.firstOrNull()
                if (pick != null) SwingUtilities.invokeLater { openAlbum(pick.browseId) }
                else showToast("Album not found: $album")
            }.onFailure { showToast("Album lookup failed: ${it.message}") }
        }
    }

    fun addToLibrary(track: Track) {
        registerKnown(track)
        scope.launch {
            runCatching {
                client.call("library_upsert_track", mapOf("track" to libraryTrackJson(track)))
            }.onSuccess {
                showToast("Saved to library: ${track.title}")
                refreshLibrary()
            }.onFailure { showToast("Library save failed: ${it.message}") }
        }
    }

    fun openPlaylist(browseId: String) {
        if (browseId.isBlank()) return
        detailLoading = true; detailError = null
        navigate("playlist")
        scope.launch {
            runCatching { client.call("browse_playlist", mapOf("browse_id" to browseId)) }
                .onSuccess { res ->
                    val o = res.obj()
                    val detail = o?.let { d ->
                        PlaylistDetailUi(
                            browseId = d["browse_id"].str() ?: browseId,
                            title = d["title"].str() ?: "Playlist",
                            description = d["description"].str(),
                            author = d["author"].str(),
                            trackCount = d["track_count"].long(),
                            thumbnail = d["thumbnail"].str(),
                            tracks = d["tracks"].arr()?.items?.mapNotNull { it.obj()?.let(::parseHit) } ?: emptyList(),
                        )
                    }
                    SwingUtilities.invokeLater {
                        remotePlaylistDetail = detail; detailLoading = false
                        detailError = if (detail == null) "Empty playlist reply" else null
                        detail?.tracks?.forEach { registerKnown(it) }
                    }
                }
                .onFailure { e -> SwingUtilities.invokeLater { detailLoading = false; detailError = e.message } }
        }
    }

    fun openShelfItem(item: ShelfItemUi, shelf: ShelfUi) {
        when (item.kind) {
            "album" -> openAlbum(item.id)
            "artist" -> openArtist(item.id)
            "playlist" -> openPlaylist(item.id)
            else -> {
                val playable = shelf.items.filter { it.durationMs != null && (it.kind == "track" || it.kind == "video") }
                    .map { Track(it.id, it.title, it.subtitle ?: "Unknown artist", durationMs = it.durationMs ?: 0L, art = artUrlFor(it.id, it.thumb)) }
                val idx = playable.indexOfFirst { it.id == item.id }
                if (idx >= 0) playList(playable, idx) else showToast("No playable tracks on this shelf")
            }
        }
    }

    // --- saved playlists (Core library)
    var openPlaylist by mutableStateOf<PlaylistUi?>(null)
    var playlistEntries by mutableStateOf<List<PlaylistEntryUi>>(emptyList())
    var playlistLoading by mutableStateOf(false)

    fun openSavedPlaylist(p: PlaylistUi) {
        resetTo("playlist-detail")
        openPlaylist = p
        refreshOpenPlaylist()
    }
    fun refreshOpenPlaylist() {
        val p = openPlaylist ?: return
        playlistLoading = true
        scope.launch {
            runCatching { client.call("library_playlist_tracks", mapOf("playlist_id" to p.id)) }
                .onSuccess { res ->
                    val list = res.arr()?.items?.mapNotNull { item ->
                        val o = item.obj() ?: return@mapNotNull null
                        val t = o["track"]?.obj()?.let(::parseTrack) ?: return@mapNotNull null
                        PlaylistEntryUi(o["position"].long() ?: 0L, o["added_at"].long() ?: 0L, t)
                    } ?: emptyList()
                    SwingUtilities.invokeLater { playlistEntries = list; playlistLoading = false }
                }
                .onFailure { e -> SwingUtilities.invokeLater { playlistLoading = false; showToast("Playlist: ${e.message}") } }
        }
    }
    fun createPlaylist(title: String, description: String? = null, openAfter: Boolean = false) {
        val t = title.trim().ifBlank { "New Playlist" }
        scope.launch {
            runCatching {
                client.call("library_create_playlist", mapOf("title" to t, "description" to description?.takeIf { it.isNotBlank() }))
            }.onSuccess { res ->
                refreshLibrary()
                val p = res.obj()?.let {
                    PlaylistUi(it["id"].long() ?: 0L, it["title"].str() ?: t, it["description"].str(), it["is_liked"].bool() ?: false, it["source"].str() ?: "local")
                }
                showToast("Playlist created: $t")
                if (openAfter && p != null) SwingUtilities.invokeLater { openSavedPlaylist(p) }
            }.onFailure { showToast("Create playlist failed: ${it.message}") }
        }
    }
    fun updatePlaylist(id: Long, title: String, description: String?) {
        scope.launch {
            runCatching { client.call("library_update_playlist", mapOf("playlist_id" to id, "title" to title, "description" to description)) }
                .onSuccess {
                    showToast("Playlist updated")
                    refreshLibrary(); refreshOpenPlaylist()
                    SwingUtilities.invokeLater { openPlaylist = openPlaylist?.takeIf { it.id == id }?.copy(title = title, description = description) }
                }.onFailure { showToast("Rename failed: ${it.message}") }
        }
    }
    fun deletePlaylist(id: Long) {
        scope.launch {
            runCatching { client.call("library_delete_playlist", mapOf("playlist_id" to id)) }
                .onSuccess {
                    showToast("Playlist deleted")
                    SwingUtilities.invokeLater { if (openPlaylist?.id == id) { openPlaylist = null; goBack() } }
                    refreshLibrary()
                }.onFailure { showToast("Delete failed: ${it.message}") }
        }
    }
    fun addToPlaylist(playlistId: Long, track: Track) {
        registerKnown(track)
        scope.launch {
            runCatching {
                client.call("library_upsert_track", mapOf("track" to libraryTrackJson(track)))
                client.call("library_add_to_playlist", mapOf("playlist_id" to playlistId, "track_id" to track.id))
            }.onSuccess {
                showToast("Added to playlist: ${track.title}")
                if (openPlaylist?.id == playlistId) refreshOpenPlaylist()
            }.onFailure { showToast("Add to playlist failed: ${it.message}") }
        }
    }
    fun removeFromPlaylist(playlistId: Long, position: Long) {
        scope.launch {
            runCatching { client.call("library_remove_from_playlist", mapOf("playlist_id" to playlistId, "position" to position)) }
                .onSuccess { refreshOpenPlaylist() }
                .onFailure { showToast("Remove failed: ${it.message}") }
        }
    }
    fun playPlaylistEntries(entries: List<PlaylistEntryUi>, start: Int) = playList(entries.map { it.track }, start)

    fun exportPlaylistJson(title: String, description: String?, tracks: List<Track>) {
        val dialog = java.awt.FileDialog(null as java.awt.Frame?, "Export playlist as JSON", java.awt.FileDialog.SAVE)
        dialog.file = (title.replace(Regex("[^A-Za-z0-9 _-]"), "").trim().ifBlank { "playlist" }) + ".json"
        dialog.isVisible = true
        val file = dialog.file ?: return
        val dir = dialog.directory ?: return
        runCatching {
            File(dir, file).writeText(
                toJson(mapOf(
                    "title" to title, "description" to description,
                    "tracks" to tracks.map { mapOf("id" to it.id, "title" to it.title, "artist" to it.artist, "album" to it.album, "duration_ms" to it.durationMs) },
                )),
            )
            showToast("Exported: $file")
        }.onFailure { showToast("Export failed: ${it.message}") }
    }
    fun importPlaylistJson() {
        val dialog = java.awt.FileDialog(null as java.awt.Frame?, "Import playlist JSON", java.awt.FileDialog.LOAD)
        dialog.isVisible = true
        val file = dialog.file ?: return
        val dir = dialog.directory ?: return
        val o = runCatching { parseJson(File(dir, file).readText()).obj() }.getOrNull()
        if (o == null) { showToast("Invalid playlist JSON"); return }
        val title = o["title"].str() ?: "Imported playlist"
        val desc = o["description"].str()
        val tracks = o["tracks"].arr()?.items?.mapNotNull { item ->
            val t = item.obj() ?: return@mapNotNull null
            val id = t["id"].str() ?: return@mapNotNull null
            Track(id, t["title"].str() ?: "Unknown title", t["artist"].str() ?: "Unknown artist", t["album"].str(), t["duration_ms"].long() ?: 0L, art = artUrlFor(id, null))
        } ?: emptyList()
        scope.launch {
            runCatching {
                val created = client.call("library_create_playlist", mapOf("title" to title, "description" to desc))
                val pid = created.obj()?.get("id").long() ?: throw CoreCallException("no playlist id")
                for (t in tracks) {
                    client.call("library_upsert_track", mapOf("track" to libraryTrackJson(t)))
                    client.call("library_add_to_playlist", mapOf("playlist_id" to pid, "track_id" to t.id))
                }
                showToast("Imported $title (${tracks.size} tracks)")
                refreshLibrary()
            }.onFailure { showToast("Import failed: ${it.message}") }
        }
    }
    fun addTrackByLink(url: String, playlistId: Long?) {
        val u = url.trim()
        if (u.isBlank()) return
        scope.launch {
            runCatching {
                val tid = if (u.startsWith("yt:")) u else if (u.length == 11 && !u.contains('/')) "yt:$u" else null
                val real = if (tid != null) {
                    val r = runCatching { client.call("resolve_url", mapOf("track_id" to tid)).obj() }.getOrNull()
                    Track(tid, r?.get("title").str() ?: "Track ${tid.takeLast(6)}", r?.get("artist").str() ?: "YouTube",
                        durationMs = r?.get("duration_ms").long() ?: 0L, art = artUrlFor(tid, r?.get("thumbnail").str()))
                } else {
                    val r = client.call("resolve_url", mapOf("track_id" to "url:$u")).obj()
                        ?: throw CoreCallException("unsupported link")
                    Track(r["id"].str() ?: u, r["title"].str() ?: u.take(60), r["artist"].str() ?: "Unknown artist",
                        durationMs = r["duration_ms"].long() ?: 0L, art = r["thumbnail"].str())
                }
                registerKnown(real)
                client.call("library_upsert_track", mapOf("track" to libraryTrackJson(real)))
                if (playlistId != null) client.call("library_add_to_playlist", mapOf("playlist_id" to playlistId, "track_id" to real.id))
                showToast("Added: ${real.title}")
                if (playlistId != null && openPlaylist?.id == playlistId) refreshOpenPlaylist()
            }.onFailure { showToast("Add by link failed: ${it.message}") }
        }
    }

    // --- local files (My files)
    var localTracks by mutableStateOf<List<Track>>(emptyList())
    var localAudioInfo by mutableStateOf<Map<String, LocalAudioInfo>>(emptyMap())

    private fun cleanLocalTitle(file: File): Pair<String, String> {
        var stem = file.nameWithoutExtension.trim()
        val prefix = Regex("^\\d{1,3}\\s*[-._)]\\s*").find(stem)
        if (prefix != null && prefix.value.isNotBlank() && prefix.range.last + 1 <= stem.length) {
            stem = stem.substring(prefix.range.last + 1).trim()
        }
        if (stem.contains(" - ")) {
            val left = stem.substringBefore(" - ").trim()
            val right = stem.substringAfter(" - ").trim()
            if (left.isNotEmpty() && right.isNotEmpty() && !left.all { it.isDigit() }) return right to left
        }
        return stem.ifBlank { "Local file" } to "Local file"
    }

    /** Load persisted local files and re-read their tags so old filename-only
     *  rows are repaired in place. */
    fun refreshLocalTracks() {
        scope.launch {
            val stored = runCatching { client.call("library_local_tracks") }.getOrNull()
                ?.arr()?.items?.mapNotNull { it.obj()?.let(::parseTrack) } ?: emptyList()
            val infoMap = mutableMapOf<String, LocalAudioInfo>()
            val merged = stored.map { t ->
                val path = t.id.removePrefix("local:")
                val file = File(path)
                if (!file.isFile) return@map t
                val (fbTitle, fbArtist) = cleanLocalTitle(file)
                val info = inspectLocalBlocking(path)
                if (info != null) infoMap[path] = info
                val next = if (info != null) {
                    t.copy(
                        title = info.title?.takeIf { it.isNotBlank() } ?: fbTitle,
                        artist = info.artist?.takeIf { it.isNotBlank() } ?: fbArtist,
                        album = info.album?.takeIf { it.isNotBlank() } ?: t.album,
                        durationMs = if (info.durationMs > 0) info.durationMs else t.durationMs,
                    )
                } else {
                    // Unreadable container: still repair filename-only fields.
                    t.copy(title = fbTitle, artist = fbArtist)
                }
                registerKnown(next)
                if (next != t) {
                    runCatching { client.call("library_upsert_track", mapOf("track" to libraryTrackJson(next))) }
                }
                next
            }
            SwingUtilities.invokeLater {
                localTracks = merged
                localAudioInfo = localAudioInfo + infoMap
                val byId = merged.associateBy { it.id }
                current?.let { cur -> byId[cur.id]?.let { fixed -> current = fixed } }
                for (i in queue.indices) {
                    val fixed = byId[queue[i].id] ?: continue
                    queue[i] = queue[i].copy(
                        title = fixed.title, artist = fixed.artist,
                        durationMs = if (fixed.durationMs > 0) fixed.durationMs else queue[i].durationMs,
                    )
                }
            }
        }
    }

    fun addLocalFiles() {
        val dialog = java.awt.FileDialog(null as java.awt.Frame?, "Add audio files", java.awt.FileDialog.LOAD)
        dialog.isMultipleMode = true
        dialog.isVisible = true
        val files = dialog.files?.toList() ?: return
        if (files.isEmpty()) return
        scope.launch {
            var added = 0
            for (f in files) {
                val info = inspectLocalBlocking(f.absolutePath)
                val (fbTitle, fbArtist) = cleanLocalTitle(f)
                val t = Track(
                    id = "local:" + f.absolutePath,
                    title = info?.title?.takeIf { it.isNotBlank() } ?: fbTitle,
                    artist = info?.artist?.takeIf { it.isNotBlank() } ?: fbArtist,
                    album = info?.album?.takeIf { it.isNotBlank() },
                    durationMs = info?.durationMs ?: 0L,
                )
                runCatching {
                    client.call("library_upsert_track", mapOf("track" to libraryTrackJson(t)))
                    registerKnown(t)
                    added++
                }
                if (info != null) {
                    SwingUtilities.invokeLater { localAudioInfo = localAudioInfo + (f.absolutePath to info) }
                }
            }
            refreshLocalTracks()
            if (added > 0) refreshLibrary()
            showToast("Added $added local file(s)")
        }
    }
    fun searchLocalFiles(query: String) {
        val q = query.trim()
        if (q.isEmpty()) return
        scope.launch {
            runCatching { client.call("search_local", mapOf("query" to q)) }.onSuccess { res ->
                val found = res.arr()?.items?.mapNotNull { it.obj()?.let(::parseTrack) } ?: emptyList()
                if (found.isNotEmpty()) SwingUtilities.invokeLater { localTracks = (localTracks + found).distinctBy { it.id } }
            }
        }
    }

    // --- queue editing through queue_replace
    fun removeFromQueue(index: Int) {
        if (index !in queue.indices) return
        val next = queue.toList().toMutableList().also { it.removeAt(index) }
        if (next.isEmpty()) clearQueue() else reorderQueue(next)
    }
    fun clearQueue() {
        scope.launch {
            runCatching { client.call("queue_clear") }
            refreshQueueBlocking()
            SwingUtilities.invokeLater { current = null; currentId = null; playing = false; playbackState = "idle"; positionMs = 0; durationMs = 0 }
        }
    }

    // --- saved albums (UI-local, persisted in ui-settings.json)
    var savedAlbums by mutableStateOf<List<AlbumUi>>(emptyList())
    fun loadSavedAlbums() {
        val raw = readUiSettings()["saved_albums"] ?: return
        runCatching {
            val list = parseJson(raw).arr()?.items?.mapNotNull { it.obj()?.let(::parseAlbumHitObj) } ?: emptyList()
            SwingUtilities.invokeLater { savedAlbums = list }
        }
    }
    private fun parseAlbumHitObj(o: J.Obj) = AlbumUi(
        o["browse_id"].str() ?: "", o["title"].str() ?: "", o["artist"].str(), o["year"].str(), o["thumb"].str(), o["track_count"].long(),
    )
    fun toggleSavedAlbum(a: AlbumUi) {
        val exists = savedAlbums.any { it.browseId == a.browseId }
        val next = if (exists) savedAlbums.filter { it.browseId != a.browseId } else savedAlbums + a
        savedAlbums = next
        val map = readUiSettings().toMutableMap()
        map["saved_albums"] = toJson(next.map { mapOf("browse_id" to it.browseId, "title" to it.title, "artist" to it.artist, "year" to it.year, "thumb" to it.thumb, "track_count" to it.trackCount) })
        writeUiSettings(map)
        showToast(if (exists) "Removed from albums" else "Saved to albums")
    }

}

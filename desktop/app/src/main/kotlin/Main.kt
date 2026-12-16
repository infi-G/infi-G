// infi-G desktop shell — U1 spike → M7 foundation.
//
// Mock-state UI proving the shell, spacing scale (borrowed from Riff:
// 248dp rail, 24dp page padding, 16dp gaps, 168dp shelf art, 16dp card
// radius, 84dp mini-player), surface ladder (Spotify/Raycast tokens:
// #121212 canvas, #181818 surface, #252525 cards, hairlines), and the
// animation set (screen crossfade/slide, spring nav pill, animated
// tint, sheet slide — all cheap tweens/springs, no backdrop blur).
// Backend wiring (frozen facade) lands behind this same state model.

import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.application
import androidx.compose.ui.window.rememberWindowState
import com.sun.jna.Library
import com.sun.jna.Native
import com.sun.jna.Pointer
import kotlinx.coroutines.delay

// ---------------------------------------------------------------- tokens

object Tokens {
    val Canvas = Color(0xFF121212)
    val Surface = Color(0xFF181818)
    val Card = Color(0xFF252525)
    val CardAlt = Color(0xFF272727)
    val Hairline = Color(0xFF242728)
    val TextPrimary = Color(0xFFFFFFFF)
    val TextSecondary = Color(0xFFB3B3B3)
    val TextMuted = Color(0xFF8A8A8A)
    val Negative = Color(0xFFF3727F)
    val Warning = Color(0xFFFFA42B)
    val Info = Color(0xFF539DF5)
    // Default accent until artwork extraction drives it (Riff primary).
    val AccentDefault = Color(0xFF6750A4)

    val PagePad = 24.dp
    val RailWidth = 248.dp
    val RailCollapsed = 76.dp
    val ShelfArt = 168.dp
    val Gap = 16.dp
    val CardRadius = 16.dp
    val MiniPlayerHeight = 84.dp
    val TitleBarHeight = 52.dp
}

// ------------------------------------------------------------- backend

/**
 * JNA binding spike: the Rust cdylib's DECISION #32 JSON C-ABI
 * (open / call / free_string / close). The spike-era
 * `infi_g_version` export was removed with the ABI landing.
 */
interface NativeCore : Library {
    fun infi_g_open(configJson: String): Pointer?
    fun infi_g_call(handle: Pointer, requestJson: String): Pointer?
    fun infi_g_free_string(ptr: Pointer)
    fun infi_g_close(handle: Pointer)
}

object Backend {
    /**
     * Opens the real core (spike dirs under ~/.infi-g-spike) and reads
     * `core_version` through the ABI; closes it again. Falls back to
     * an honest mock label when the cdylib is not loadable.
     */
    val version: String by lazy {
        try {
            val lib = Native.load("infi_g_core", NativeCore::class.java)
            val base = java.io.File(System.getProperty("user.home"), ".infi-g-spike")
            val dataDir = java.io.File(base, "data").apply { mkdirs() }
            val logDir = java.io.File(base, "logs").apply { mkdirs() }
            fun esc(f: java.io.File) =
                f.absolutePath.replace("\\", "\\\\").replace("\"", "\\\"")
            val config = """{"data_dir":"${esc(dataDir)}","log_dir":"${esc(logDir)}"}"""
            val handle = lib.infi_g_open(config)
                ?: return@lazy "core (mock — open returned null)"
            try {
                val ptr = lib.infi_g_call(handle, """{"cmd":"core_version"}""")
                    ?: return@lazy "core (mock — call returned null)"
                val text = ptr.getString(0)
                lib.infi_g_free_string(ptr)
                val v = Regex(""""result"\s*:\s*"([^"]+)"""").find(text)?.groupValues?.get(1)
                if (v != null) "infi-G core $v (via ABI)" else "core (mock — bad reply)"
            } finally {
                lib.infi_g_close(handle)
            }
        } catch (t: Throwable) {
            "core (mock — infi_g_core not loaded)"
        }
    }
}

// ------------------------------------------------------------------- data

data class Track(
    val id: String,
    val title: String,
    val artist: String,
    val album: String,
    val duration: String,
    val explicit: Boolean = false,
)

val fakeTracks = listOf(
    Track("yt:1", "Never Gonna Give You Up", "Rick Astley", "Whenever You Need Somebody", "3:33"),
    Track("yt:2", "Bohemian Rhapsody", "Queen", "A Night at the Opera", "5:55"),
    Track("yt:3", "Billie Jean", "Michael Jackson", "Thriller", "4:54"),
    Track("yt:4", "Hello", "Adele", "25", "4:55", explicit = true),
    Track("yt:5", "Explorer", "Justice", "Hyperdrama", "4:09"),
    Track("yt:6", "Despacito", "Luis Fonsi", "VIDA", "4:42"),
    Track("yt:7", "Gangnam Style", "PSY", "PSY 6", "3:39"),
    Track("yt:8", "See You Again", "Wiz Khalifa", "Furious 7", "3:57"),
)

val lyricLines = listOf(
    "We're no strangers to love",
    "You know the rules and so do I",
    "A full commitment's what I'm thinking of",
    "You wouldn't get this from any other guy",
    "I just wanna tell you how I'm feeling",
    "Gotta make you understand",
)

enum class Screen(val label: String) { Home("Home"), Search("Search"), Library("Library"), Downloads("Downloads") }

enum class Preset(val label: String, val detail: String) {
    Default("Default", "No effects"),
    SpeedUpOrigPitch("Speed up (orig pitch)", "1.35× stretch, pitch kept"),
    SpeedUp("Speed up", "1.30× pitch-coupled"),
    SlowedReverb("Slowed + reverb", "0.82× · reverb 65 · echo 15"),
    Nightcore("Nightcore", "1.25× · reverb 20"),
    Distortion("Distortion", "amount 75 · volume 1.25"),
}

// -------------------------------------------------------------------- app

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun App() {
    var screen by remember { mutableStateOf(Screen.Home) }
    var playing by remember { mutableStateOf(false) }
    var current by remember { mutableStateOf(fakeTracks.first()) }
    var accent by remember { mutableStateOf(Tokens.AccentDefault) }
    var showPresets by remember { mutableStateOf(false) }
    var preset by remember { mutableStateOf(Preset.Default) }
    var showLyrics by remember { mutableStateOf(false) }
    var expanded by remember { mutableStateOf(false) }

    val animatedAccent by animateColorAsState(accent, tween(400), label = "accent")

    MaterialTheme(
        colorScheme = darkColorScheme(
            primary = animatedAccent,
            background = Tokens.Canvas,
            surface = Tokens.Surface,
            onBackground = Tokens.TextPrimary,
            onSurface = Tokens.TextPrimary,
        ),
    ) {
        Surface(color = Tokens.Canvas, modifier = Modifier.fillMaxSize()) {
            Box(Modifier.fillMaxSize()) {
                Column(Modifier.fillMaxSize()) {
                    TitleBar(
                        onSearch = { screen = Screen.Search },
                        onPreset = { showPresets = true },
                        preset = preset,
                    )
                    Row(Modifier.weight(1f).fillMaxWidth()) {
                        NavRail(screen) { screen = it }
                        Box(Modifier.weight(1f).fillMaxHeight().padding(start = 0.dp)) {
                            AnimatedContent(
                                targetState = screen,
                                transitionSpec = {
                                    fadeIn(tween(180)) + slideInHorizontally(tween(220)) { it / 12 } togetherWith
                                        fadeOut(tween(120)) + slideOutHorizontally(tween(180)) { -it / 12 }
                                },
                                label = "screen",
                            ) { target ->
                                when (target) {
                                    Screen.Home -> HomeScreen(
                                        onPlay = { track ->
                                            current = track
                                            playing = true
                                            accent = Tokens.AccentDefault
                                        },
                                    )
                                    Screen.Search -> SearchScreen(
                                        onPlay = { track -> current = track; playing = true },
                                    )
                                    Screen.Library -> LibraryScreen()
                                    Screen.Downloads -> DownloadsScreen()
                                }
                            }
                        }
                    }
                    MiniPlayer(
                        track = current,
                        playing = playing,
                        onToggle = { playing = !playing },
                        onExpand = { expanded = true },
                        onPresets = { showPresets = true },
                    )
                }

                if (expanded) {
                    NowPlaying(
                        track = current,
                        playing = playing,
                        accent = animatedAccent,
                        preset = preset,
                        showLyrics = showLyrics,
                        onToggleLyrics = { showLyrics = !showLyrics },
                        onToggle = { playing = !playing },
                        onPresets = { showPresets = true },
                        onClose = { expanded = false },
                    )
                }

                PresetSheet(
                    visible = showPresets,
                    selected = preset,
                    onSelect = { preset = it },
                    onDismiss = { showPresets = false },
                )
            }
        }
    }
}

@Composable
fun TitleBar(onSearch: () -> Unit, onPreset: () -> Unit, preset: Preset) {
    Row(
        Modifier.fillMaxWidth().height(Tokens.TitleBarHeight)
            .background(Tokens.Surface)
            .padding(horizontal = Tokens.PagePad),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text("infi-G", fontSize = 18.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
        Spacer(Modifier.weight(1f))
        Box(
            Modifier.width(360.dp).height(36.dp).clip(RoundedCornerShape(18.dp))
                .background(Tokens.Card).clickable { onSearch() }
                .padding(horizontal = 16.dp),
            contentAlignment = Alignment.CenterStart,
        ) {
            Text("Search songs, artists, albums…  (Ctrl+K)", color = Tokens.TextMuted, fontSize = 14.sp)
        }
        Spacer(Modifier.width(12.dp))
        Text(Backend.version, color = Tokens.TextMuted, fontSize = 11.sp)
        Spacer(Modifier.width(8.dp))
        TextButton(onClick = onPreset) {
            Text("Preset: ${preset.label}", color = Tokens.TextSecondary, fontSize = 13.sp)
        }
    }
    HorizontalDivider(color = Tokens.Hairline)
}

@Composable
fun NavRail(screen: Screen, onSelect: (Screen) -> Unit) {
    Column(
        Modifier.width(Tokens.RailWidth).fillMaxHeight().background(Tokens.Surface)
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Screen.entries.forEach { item ->
            val selected = item == screen
            val pill by animateColorAsState(
                if (selected) Tokens.Card else Color.Transparent, tween(200), label = "navpill",
            )
            Row(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(pill)
                    .clickable { onSelect(item) }.padding(horizontal = 16.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                // Glyph disc keeps the spike dependency-free (icons land with M7 assets).
                Box(
                    Modifier.size(22.dp).clip(CircleShape)
                        .background(if (selected) MaterialTheme.colorScheme.primary else Tokens.Card),
                )
                Spacer(Modifier.width(14.dp))
                Text(
                    item.label,
                    color = if (selected) Tokens.TextPrimary else Tokens.TextSecondary,
                    fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                    fontSize = 15.sp,
                )
            }
        }
        Spacer(Modifier.weight(1f))
        Text(
            "Local library ready\nOffline: cached home",
            color = Tokens.TextMuted, fontSize = 12.sp,
            modifier = Modifier.padding(horizontal = 16.dp),
        )
    }
    Box(Modifier.width(1.dp).fillMaxHeight().background(Tokens.Hairline))
}

// ------------------------------------------------------------------- home

@Composable
fun HomeScreen(onPlay: (Track) -> Unit) {
    var loading by remember { mutableStateOf(true) }
    LaunchedEffect(Unit) { delay(700); loading = false }
    LazyColumn(
        Modifier.fillMaxSize().padding(horizontal = Tokens.PagePad),
        contentPadding = PaddingValues(vertical = 20.dp),
        verticalArrangement = Arrangement.spacedBy(28.dp),
    ) {
        item {
            Column {
                Text("Good evening", fontSize = 28.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
                Text("Made for you — fresh from YouTube Music browse", color = Tokens.TextSecondary, fontSize = 14.sp)
            }
        }
        item { ShelfRow(title = "Listen again", tracks = fakeTracks.take(4), loading = loading, onPlay = onPlay) }
        item { ShelfRow(title = "Jump back in", tracks = fakeTracks.drop(2).take(4), loading = loading, onPlay = onPlay) }
        item { ShelfRow(title = "New releases", tracks = fakeTracks.reversed().take(5), loading = loading, onPlay = onPlay) }
        item { ShelfRow(title = "Made for you", tracks = fakeTracks.take(6), loading = loading, onPlay = onPlay) }
    }
}

@Composable
fun ShelfRow(title: String, tracks: List<Track>, loading: Boolean, onPlay: (Track) -> Unit) {
    Column {
        Text(title, fontSize = 20.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
        Spacer(Modifier.height(12.dp))
        LazyRow(horizontalArrangement = Arrangement.spacedBy(Tokens.Gap)) {
            items(if (loading) List(4) { null } else tracks) { track ->
                if (loading || track == null) {
                    ShimmerCard()
                } else {
                    TrackCard(track) { onPlay(track) }
                }
            }
        }
    }
}

@Composable
fun ShimmerCard() {
    val transition = rememberInfiniteTransition(label = "shimmer")
    val alpha by transition.animateFloat(
        initialValue = 0.35f, targetValue = 0.7f,
        animationSpec = infiniteRepeatable(tween(900, easing = FastOutSlowInEasing), RepeatMode.Reverse),
        label = "shimmerAlpha",
    )
    Column(Modifier.width(Tokens.ShelfArt)) {
        Box(
            Modifier.size(Tokens.ShelfArt).clip(RoundedCornerShape(Tokens.CardRadius))
                .background(Tokens.Card.copy(alpha = alpha)),
        )
        Spacer(Modifier.height(8.dp))
        Box(Modifier.fillMaxWidth(0.7f).height(12.dp).clip(RoundedCornerShape(6.dp)).background(Tokens.Card.copy(alpha = alpha)))
    }
}

@Composable
fun ArtworkBox(track: Track, size: androidx.compose.ui.unit.Dp, accent: Color = Tokens.AccentDefault) {
    Box(
        Modifier.size(size).clip(RoundedCornerShape(Tokens.CardRadius))
            .background(Brush.linearGradient(listOf(accent.copy(alpha = 0.85f), Tokens.CardAlt))),
        contentAlignment = Alignment.BottomStart,
    ) {
        Text(
            track.title.take(1),
            color = Color.White.copy(alpha = 0.9f),
            fontSize = (size.value * 0.45f).sp,
            fontWeight = FontWeight.Bold,
            modifier = Modifier.padding(10.dp),
        )
    }
}

@Composable
fun TrackCard(track: Track, onClick: () -> Unit) {
    Column(Modifier.width(Tokens.ShelfArt).clickable { onClick() }) {
        ArtworkBox(track, Tokens.ShelfArt)
        Spacer(Modifier.height(8.dp))
        Text(track.title, color = Tokens.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(track.artist, color = Tokens.TextSecondary, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

// ----------------------------------------------------------------- search

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SearchScreen(onPlay: (Track) -> Unit) {
    var query by remember { mutableStateOf("") }
    var debounced by remember { mutableStateOf("") }
    var chip by remember { mutableStateOf("All") }
    val history = remember {
        mutableStateListOf("Rick Astley", "Bohemian Rhapsody", "Arijit Singh tamil hits")
    }
    LaunchedEffect(query) {
        delay(300)
        debounced = query.trim()
        if (debounced.isNotEmpty() && !history.contains(debounced)) {
            history.add(0, debounced)
            if (history.size > 12) history.removeAt(history.lastIndex)
        }
    }
    Column(Modifier.fillMaxSize().padding(horizontal = Tokens.PagePad, vertical = 20.dp)) {
        OutlinedTextField(
            value = query,
            onValueChange = { query = it },
            modifier = Modifier.fillMaxWidth(0.72f).height(52.dp),
            placeholder = { Text("Search songs, artists, albums, playlists…") },
            shape = RoundedCornerShape(26.dp),
            singleLine = true,
        )
        Spacer(Modifier.height(14.dp))
        if (debounced.isEmpty()) {
            Text("Recent searches", fontSize = 18.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
            Spacer(Modifier.height(8.dp))
            history.forEach { entry ->
                Text(
                    "◷  $entry", color = Tokens.TextSecondary, fontSize = 15.sp,
                    modifier = Modifier.fillMaxWidth().clickable { query = entry }.padding(vertical = 8.dp),
                )
            }
            Text(
                "Tip: typing never searches instantly — 300 ms debounce, then sectioned results below.",
                color = Tokens.TextMuted, fontSize = 13.sp, modifier = Modifier.padding(top = 12.dp),
            )
        } else {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf("All", "Songs", "Albums", "Artists", "Playlists").forEach { label ->
                    FilterChip(
                        selected = chip == label,
                        onClick = { chip = label },
                        label = { Text(label) },
                    )
                }
            }
            Spacer(Modifier.height(16.dp))
            val results = fakeTracks.filter {
                it.title.contains(debounced, ignoreCase = true) ||
                    it.artist.contains(debounced, ignoreCase = true)
            }
            if (results.isEmpty()) {
                Text("No results for “$debounced” — try the local library spelling.", color = Tokens.TextSecondary)
            } else {
                Text("Songs", fontSize = 18.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
                LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    items(results) { track ->
                        Row(
                            Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp))
                                .clickable { onPlay(track) }.padding(10.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            ArtworkBox(track, 48.dp)
                            Spacer(Modifier.width(14.dp))
                            Column(Modifier.weight(1f)) {
                                Text(track.title, color = Tokens.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Medium, maxLines = 1)
                                Text("${track.artist} • ${track.album}", color = Tokens.TextSecondary, fontSize = 13.sp, maxLines = 1)
                            }
                            if (track.explicit) {
                                Text("E", color = Tokens.Warning, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                                Spacer(Modifier.width(10.dp))
                            }
                            Text(track.duration, color = Tokens.TextMuted, fontSize = 13.sp)
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------- library

@Composable
fun LibraryScreen() {
    LazyColumn(
        Modifier.fillMaxSize().padding(horizontal = Tokens.PagePad),
        contentPadding = PaddingValues(vertical = 20.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item { Text("Library", fontSize = 28.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary) }
        item { ListRow("Liked Songs", "${fakeTracks.size} songs") }
        item { ListRow("Harness Mix", "Playlist • 3 songs") }
        item { ListRow("History", "Recently played") }
        item { ListRow("Downloads", "Offline files") }
    }
}

@Composable
fun DownloadsScreen() {
    LazyColumn(
        Modifier.fillMaxSize().padding(horizontal = Tokens.PagePad),
        contentPadding = PaddingValues(vertical = 20.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        item { Text("Downloads", fontSize = 28.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary) }
        item { DownloadRow("Never Gonna Give You Up — Rick Astley", "M4A • Done", 1f) }
        item { DownloadRow("Bohemian Rhapsody — Queen", "FLAC • Verifying…", 0.82f) }
        item { DownloadRow("Billie Jean — Michael Jackson", "MP3 • Failed (source http 403)", 0f, failed = true) }
    }
}

@Composable
fun DownloadRow(title: String, subtitle: String, progress: Float, failed: Boolean = false) {
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(Tokens.Card)
            .padding(16.dp),
    ) {
        Text(title, color = Tokens.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Medium)
        Text(subtitle, color = if (failed) Tokens.Negative else Tokens.TextSecondary, fontSize = 13.sp)
        if (!failed) {
            Spacer(Modifier.height(10.dp))
            LinearProgressIndicator(
                progress = { progress },
                modifier = Modifier.fillMaxWidth().height(6.dp).clip(RoundedCornerShape(3.dp)),
                color = MaterialTheme.colorScheme.primary,
                trackColor = Tokens.Surface,
            )
        }
    }
}

@Composable
fun ListRow(title: String, subtitle: String) {
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(Tokens.Card)
            .clickable { }.padding(16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(48.dp).clip(RoundedCornerShape(12.dp)).background(Tokens.CardAlt))
        Spacer(Modifier.width(16.dp))
        Column {
            Text(title, color = Tokens.TextPrimary, fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
            Text(subtitle, color = Tokens.TextSecondary, fontSize = 13.sp)
        }
    }
}

// ------------------------------------------------------------- now playing

@Composable
fun NowPlaying(
    track: Track,
    playing: Boolean,
    accent: Color,
    preset: Preset,
    showLyrics: Boolean,
    onToggleLyrics: () -> Unit,
    onToggle: () -> Unit,
    onPresets: () -> Unit,
    onClose: () -> Unit,
) {
    var position by remember { mutableStateOf(0.22f) }
    LaunchedEffect(playing) {
        while (playing) {
            delay(500)
            position = (position + 0.004f).coerceAtMost(1f)
        }
    }
    Box(Modifier.fillMaxSize().background(Tokens.Canvas)) {
        Box(
            Modifier.fillMaxSize().background(
                Brush.verticalGradient(listOf(accent.copy(alpha = 0.35f), Tokens.Canvas)),
            ),
        )
        Column(
            Modifier.fillMaxSize().padding(Tokens.PagePad),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Row(Modifier.fillMaxWidth()) {
                TextButton(onClick = onClose) { Text("⌄  Back", color = Tokens.TextSecondary) }
                Spacer(Modifier.weight(1f))
                TextButton(onClick = onToggleLyrics) {
                    Text(if (showLyrics) "Hide lyrics" else "Lyrics", color = Tokens.TextSecondary)
                }
                TextButton(onClick = onPresets) {
                    Text("Preset: ${preset.label}", color = Tokens.TextSecondary)
                }
            }
            Spacer(Modifier.height(24.dp))
            if (showLyrics) {
                Column(
                    Modifier.width(560.dp).weight(1f),
                    verticalArrangement = Arrangement.Center,
                ) {
                    lyricLines.forEachIndexed { index, line ->
                        val active = index == 2
                        Text(
                            line,
                            color = if (active) Tokens.TextPrimary else Tokens.TextMuted,
                            fontSize = if (active) 26.sp else 20.sp,
                            fontWeight = if (active) FontWeight.Bold else FontWeight.Normal,
                            modifier = Modifier.padding(vertical = 6.dp),
                        )
                    }
                    Spacer(Modifier.height(16.dp))
                    Text("Lyrics from LRCLIB (lrclib.net)", color = Tokens.TextMuted, fontSize = 12.sp)
                }
            } else {
                ArtworkBox(track, 340.dp, accent)
                Spacer(Modifier.height(28.dp))
                Text(track.title, fontSize = 28.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
                Text("${track.artist} • ${track.album}", fontSize = 16.sp, color = Tokens.TextSecondary)
                Spacer(Modifier.height(8.dp))
                Column(Modifier.width(560.dp)) {
                    Slider(value = position, onValueChange = { position = it })
                    Row(Modifier.fillMaxWidth()) {
                        Text("0:47", color = Tokens.TextMuted, fontSize = 12.sp)
                        Spacer(Modifier.weight(1f))
                        Text(track.duration, color = Tokens.TextMuted, fontSize = 12.sp)
                    }
                }
                Spacer(Modifier.height(16.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(20.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("⇄", color = Tokens.TextSecondary, fontSize = 20.sp)
                    Text("⏮", color = Tokens.TextSecondary, fontSize = 24.sp)
                    Box(
                        Modifier.size(72.dp).clip(CircleShape)
                            .background(Color.White).clickable { onToggle() },
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(if (playing) "❚❚" else "▶", color = Color.Black, fontSize = 26.sp)
                    }
                    Text("⏭", color = Tokens.TextSecondary, fontSize = 24.sp)
                    Text("⇄", color = Tokens.TextSecondary, fontSize = 20.sp)
                }
            }
        }
    }
}

// --------------------------------------------------------------- miniplayer

@Composable
fun MiniPlayer(track: Track, playing: Boolean, onToggle: () -> Unit, onExpand: () -> Unit, onPresets: () -> Unit) {
    Column(Modifier.fillMaxWidth().background(Tokens.Surface)) {
        HorizontalDivider(color = Tokens.Hairline)
        Row(
            Modifier.fillMaxWidth().height(Tokens.MiniPlayerHeight).padding(horizontal = Tokens.PagePad),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.clickable { onExpand() }) { ArtworkBox(track, 56.dp) }
            Spacer(Modifier.width(14.dp))
            Column(Modifier.weight(1f).clickable { onExpand() }) {
                Text(track.title, color = Tokens.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.SemiBold, maxLines = 1)
                Text(track.artist, color = Tokens.TextSecondary, fontSize = 13.sp, maxLines = 1)
            }
            TextButton(onClick = onPresets) { Text("Presets", color = Tokens.TextSecondary, fontSize = 13.sp) }
            Spacer(Modifier.width(8.dp))
            Text("⏮", color = Tokens.TextSecondary, fontSize = 20.sp, modifier = Modifier.clickable { }.padding(8.dp))
            Box(
                Modifier.size(48.dp).clip(CircleShape).background(Color.White).clickable { onToggle() },
                contentAlignment = Alignment.Center,
            ) {
                Text(if (playing) "❚❚" else "▶", color = Color.Black, fontSize = 18.sp)
            }
            Text("⏭", color = Tokens.TextSecondary, fontSize = 20.sp, modifier = Modifier.clickable { }.padding(8.dp))
        }
    }
}

// --------------------------------------------------------------- preset sheet

@Composable
fun PresetSheet(visible: Boolean, selected: Preset, onSelect: (Preset) -> Unit, onDismiss: () -> Unit) {
    AnimatedVisibility(
        visible = visible,
        enter = slideInVertically(tween(240)) { it } + fadeIn(tween(180)),
        exit = slideOutVertically(tween(180)) { it } + fadeOut(tween(140)),
        modifier = Modifier.fillMaxSize(),
    ) {
        Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.55f)).clickable { onDismiss() }) {
            Column(
                Modifier.align(Alignment.BottomCenter).fillMaxWidth(0.55f)
                    .clip(RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp))
                    .background(Tokens.Surface).clickable(enabled = false) {}
                    .padding(horizontal = Tokens.PagePad, vertical = 20.dp),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("Presets", fontSize = 22.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
                    Spacer(Modifier.weight(1f))
                    Text("✕", color = Tokens.TextSecondary, fontSize = 18.sp, modifier = Modifier.clickable { onDismiss() }.padding(8.dp))
                }
                Spacer(Modifier.height(12.dp))
                Preset.entries.forEach { preset ->
                    val active = preset == selected
                    Row(
                        Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp))
                            .background(if (active) Tokens.Card else Color.Transparent)
                            .clickable { onSelect(preset) }.padding(horizontal = 16.dp, vertical = 14.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text(
                                preset.label,
                                color = if (active) Tokens.TextPrimary else Tokens.TextSecondary,
                                fontSize = 16.sp,
                                fontWeight = if (active) FontWeight.Bold else FontWeight.Normal,
                            )
                            Text(preset.detail, color = Tokens.TextMuted, fontSize = 12.sp)
                        }
                        if (active) Text("●", color = MaterialTheme.colorScheme.primary, fontSize = 14.sp)
                    }
                }
                Spacer(Modifier.height(8.dp))
                Text(
                    "Applied live — speed/pitch via resampler, reverb/echo/distortion in the engine DSP chain.",
                    color = Tokens.TextMuted, fontSize = 12.sp,
                )
            }
        }
    }
}

// -------------------------------------------------------------------- main

fun main() = application {
    Window(
        onCloseRequest = ::exitApplication,
        title = "infi-G",
        state = rememberWindowState(width = 1280.dp, height = 800.dp),
    ) {
        App()
    }
}

// infi-G desktop shell — Tier A+B Riff UI copy on our Compose stack.
//
// Look, motion, drags and behaviour mirror Riff (Electron/HTML/CSS)
// 1:1 — exact tokens/traces in Tokens.kt, animated mesh background,
// frameless drag titlebar, resizable sidebar, pointer-capture
// scrubber, queue reorder drawer, vinyl takeover, droplet toasts,
// jelly hover springs — while state stays mock until the wiring
// step flips these same screens onto Core over the C-ABI.
// Backend = our Rust Core always; Riff backend code is never used.

import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.application
import androidx.compose.ui.window.rememberWindowState
import com.sun.jna.Library
import com.sun.jna.Native
import com.sun.jna.Pointer
import kotlinx.coroutines.delay
import kotlin.math.roundToInt

// ------------------------------------------------------------- backend

/** JNA binding: DECISION #32 JSON C-ABI on the Rust cdylib. */
interface NativeCore : Library {
    fun infi_g_open(configJson: String): Pointer?
    fun infi_g_call(handle: Pointer, requestJson: String): Pointer?
    fun infi_g_free_string(ptr: Pointer)
    fun infi_g_close(handle: Pointer)
}

object Backend {
    /** Real core version via ABI (opens ~/.infi-g-spike), honest mock fallback. */
    val version: String by lazy {
        try {
            val lib = Native.load("infi_g_core", NativeCore::class.java)
            val base = java.io.File(System.getProperty("user.home"), ".infi-g-spike")
            val dataDir = java.io.File(base, "data").apply { mkdirs() }
            val logDir = java.io.File(base, "logs").apply { mkdirs() }
            fun esc(f: java.io.File) = f.absolutePath.replace("\\", "\\\\").replace("\"", "\\\"")
            val config = """{"data_dir":"${esc(dataDir)}","log_dir":"${esc(logDir)}"}"""
            val handle = lib.infi_g_open(config) ?: return@lazy "core (mock — open returned null)"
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
    val c1: Color = Color(0xFF1DB954),
    val c2: Color = Color(0xFF005321),
)

val fakeTracks = listOf(
    Track("yt:1", "Never Gonna Give You Up", "Rick Astley", "Whenever You Need Somebody", "3:33", c1 = Color(0xFF8D5EF2), c2 = Color(0xFF1DB954)),
    Track("yt:2", "Bohemian Rhapsody", "Queen", "A Night at the Opera", "5:55", c1 = Color(0xFFF2B8B5), c2 = Color(0xFF633B48)),
    Track("yt:3", "Billie Jean", "Michael Jackson", "Thriller", "4:54", c1 = Color(0xFFF08C28), c2 = Color(0xFF8D5EF2)),
    Track("yt:4", "Hello", "Adele", "25", "4:55", explicit = true, c1 = Color(0xFF539DF5), c2 = Color(0xFF4A4458)),
    Track("yt:5", "Explorer", "Justice", "Hyperdrama", "4:09", c1 = Color(0xFF1DB954), c2 = Color(0xFF005321)),
    Track("yt:6", "Despacito", "Luis Fonsi", "VIDA", "4:42", c1 = Color(0xFFE8DEF8), c2 = Color(0xFFF08C28)),
    Track("yt:7", "Gangnam Style", "PSY", "PSY 6", "3:39", c1 = Color(0xFF6FFBBE), c2 = Color(0xFF539DF5)),
    Track("yt:8", "See You Again", "Wiz Khalifa", "Furious 7", "3:57", c1 = Color(0xFFF3727F), c2 = Color(0xFF633B48)),
)

val lyricLines = listOf(
    "We're no strangers to love",
    "You know the rules and so do I",
    "A full commitment's what I'm thinking of",
    "You wouldn't get this from any other guy",
    "I just wanna tell you how I'm feeling",
    "Gotta make you understand",
)

enum class Screen(val label: String) {
    Home("Home"), Search("Search"), Library("Library"), Downloads("Downloads"), Settings("Settings"),
}

enum class Preset(val label: String, val detail: String) {
    Default("Default", "No effects"),
    SpeedUpOrigPitch("Speed up (orig pitch)", "1.35× stretch, pitch kept"),
    SpeedUp("Speed up", "1.30× pitch-coupled"),
    SlowedReverb("Slowed + reverb", "0.82× · reverb 65 · echo 15"),
    Nightcore("Nightcore", "1.25× · reverb 20"),
    Distortion("Distortion", "amount 75 · volume 1.25"),
}

fun accentFor(name: String): Color = when (name) {
    "Purple" -> Color(0xFF8D5EF2)
    "Orange" -> Color(0xFFF08C28)
    "Red" -> Color(0xFFF3727F)
    "Blue" -> Color(0xFF539DF5)
    else -> Color(0xFF1DB954)
}

// -------------------------------------------------------------------- app

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun App(awtWindow: java.awt.Frame, onClose: () -> Unit) {
    var screen by remember { mutableStateOf(Screen.Home) }
    var playing by remember { mutableStateOf(false) }
    var current by remember { mutableStateOf(fakeTracks.first()) }
    var accentName by remember { mutableStateOf("Green") }
    var showPresets by remember { mutableStateOf(false) }
    var preset by remember { mutableStateOf(Preset.Default) }
    var showLyrics by remember { mutableStateOf(false) }
    var expanded by remember { mutableStateOf(false) }
    var showQueue by remember { mutableStateOf(false) }
    var showMeshConfig by remember { mutableStateOf(false) }
    var sidebarWidth by remember { mutableStateOf(Tokens.SidebarDefault) }
    val settings = remember { UiSettings() }
    val mesh = remember { MeshState() }
    val queue = remember { mutableStateListOf<Track>().apply { addAll(fakeTracks) } }
    var toast by remember { mutableStateOf<ToastData?>(null) }

    fun showToast(msg: String) { toast = ToastData(System.nanoTime(), msg) }
    LaunchedEffect(toast?.id) {
        if (toast != null) { delay(2400); toast = null }
    }

    val accent = accentFor(accentName)
    val animatedAccent by animateColorAsState(accent, Motion.emphasized(), label = "accent")
    val meshColors = listOf(current.c1, current.c2, animatedAccent, Tokens.PrimaryContainer)

    MaterialTheme(
        colorScheme = darkColorScheme(
            primary = animatedAccent,
            background = Tokens.BgSolid.copy(alpha = settings.uiAlpha),
            surface = Tokens.Low,
            onBackground = Tokens.TextPrimary,
            onSurface = Tokens.TextPrimary,
        ),
        typography = interTypography(),
    ) {
        ScaleProvider(
            uiScale = settings.uiScale,
            fontScale = settings.fontScale,
            radiusScale = settings.radiusScale,
        ) {
            Box(Modifier.fillMaxSize()) {
                MeshBackground(mesh, meshColors, settings.performanceMode, Modifier.fillMaxSize())
                Column(Modifier.fillMaxSize()) {
                    if (!settings.hideTitlebar) {
                        TitleBar(
                            awtWindow = awtWindow,
                            onClose = onClose,
                            onSearch = { screen = Screen.Search },
                            onPreset = { showPresets = true },
                            preset = preset,
                        )
                    } else {
                        DragStrip(awtWindow)
                    }
                    Row(Modifier.weight(1f).fillMaxWidth()) {
                        NavRail(
                            screen = screen,
                            width = sidebarWidth,
                            collapsed = settings.classicSidebar,
                            onSelect = { screen = it },
                        )
                        SidebarEdgeResize(
                            onResize = { delta ->
                                sidebarWidth = (sidebarWidth + delta).coerceIn(Tokens.SidebarMin, Tokens.SidebarMax)
                            },
                        )
                        Box(Modifier.weight(1f).fillMaxHeight()) {
                            AnimatedContent(
                                targetState = screen,
                                transitionSpec = {
                                    (fadeIn(Motion.emphasized()) + slideInHorizontally(Motion.emphasized()) { it / 10 } +
                                        scaleIn(Motion.emphasized(), initialScale = 0.99f)) togetherWith
                                        (fadeOut(Motion.normal()) + slideOutHorizontally(Motion.normal()) { -it / 10 })
                                },
                                label = "screen",
                            ) { target ->
                                when (target) {
                                    Screen.Home -> HomeScreen(
                                        onPlay = { track -> current = track; playing = true },
                                    )
                                    Screen.Search -> SearchScreen(
                                        onPlay = { track -> current = track; playing = true },
                                    )
                                    Screen.Library -> LibraryScreen(
                                        onOpenDownloads = { screen = Screen.Downloads },
                                    )
                                    Screen.Downloads -> DownloadsScreen()
                                    Screen.Settings -> SettingsScreen(
                                        settings = settings,
                                        mesh = mesh,
                                        onAccent = { accentName = it },
                                        appVersion = Backend.version,
                                        toast = ::showToast,
                                        onConfigureMesh = { showMeshConfig = true },
                                        onBack = { screen = Screen.Home },
                                    )
                                }
                            }
                        }
                    }
                    MiniPlayer(
                        track = current,
                        playing = playing,
                        showVisualizer = settings.showVisualizer && !settings.performanceMode,
                        onToggle = { playing = !playing },
                        onExpand = { expanded = true },
                        onPresets = { showPresets = true },
                        onQueue = { showQueue = true },
                    )
                }

                AnimatedVisibility(
                    visible = expanded,
                    enter = fadeIn(Motion.emphasized()) + scaleIn(Motion.emphasized(), initialScale = 0.97f) +
                        slideInVertically(Motion.emphasized()) { it / 8 },
                    exit = fadeOut(Motion.normal()) + scaleOut(Motion.normal(), targetScale = 0.98f),
                    modifier = Modifier.fillMaxSize(),
                ) {
                    NowPlaying(
                        track = current,
                        playing = playing,
                        accent = animatedAccent,
                        preset = preset,
                        showLyrics = showLyrics,
                        wavy = settings.wavyProgress,
                        showKnob = settings.progressKnob,
                        spin = !settings.performanceMode,
                        onToggleLyrics = { showLyrics = !showLyrics },
                        onToggle = { playing = !playing },
                        onNext = { current = fakeTracks[(fakeTracks.indexOf(current) + 1).mod(fakeTracks.size)]; playing = true },
                        onPrevious = { current = fakeTracks[(fakeTracks.indexOf(current) - 1).mod(fakeTracks.size)]; playing = true },
                        onPresets = { showPresets = true },
                        onQueue = { showQueue = true },
                        onClose = { expanded = false },
                    )
                }

                QueueDrawer(
                    visible = showQueue,
                    queue = queue,
                    currentId = current.id,
                    onDismiss = { showQueue = false },
                    onPlay = { t -> current = t; playing = true },
                )

                PresetSheet(
                    visible = showPresets,
                    selected = preset,
                    smooth = settings.smoothPresetTransitions,
                    onSelect = { p ->
                        preset = p
                        showPresets = false
                        showToast("Preset: ${p.label} applied")
                    },
                    onDismiss = { showPresets = false },
                )

                MeshCustomizerSheet(
                    visible = showMeshConfig,
                    state = mesh,
                    colors = meshColors,
                    onDismiss = { showMeshConfig = false },
                )

                ToastHost(toast)
            }
        }
    }
}

// -------------------------------------------------------------- title bar

@Composable
fun DragStrip(awtWindow: java.awt.Frame) {
    Box(
        Modifier.fillMaxWidth().height(8.dp).windowDrag(awtWindow),
    )
}

fun Modifier.windowDrag(awtWindow: java.awt.Frame): Modifier = pointerInput(awtWindow) {
    detectDragGestures { change, dragAmount ->
        change.consume()
        val loc = awtWindow.location
        awtWindow.location = java.awt.Point(
            loc.x + dragAmount.x.roundToInt(),
            loc.y + dragAmount.y.roundToInt(),
        )
    }
}

@Composable
fun FpsCounter() {
    var fps by remember { mutableIntStateOf(0) }
    LaunchedEffect(Unit) {
        var frames = 0
        var last = withFrameMillis { it }
        while (true) {
            withFrameMillis {
                frames++
                if (it - last >= 1000) { fps = frames; frames = 0; last = it }
            }
        }
    }
    Text("$fps fps", color = Tokens.TextMuted, fontSize = 11.sp)
}

@Composable
fun TitleBar(
    awtWindow: java.awt.Frame,
    onClose: () -> Unit,
    onSearch: () -> Unit,
    onPreset: () -> Unit,
    preset: Preset,
) {
    Column {
        Row(
            Modifier.fillMaxWidth().height(Tokens.TitleBarHeight)
                .background(Tokens.BgSolid.copy(alpha = 0.82f))
                .windowDrag(awtWindow)
                .padding(horizontal = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // Riff centred logo (drag region around it).
            Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
                Text("‹", color = Tokens.TextMuted, fontSize = 20.sp, modifier = Modifier.padding(end = 8.dp))
                Text("›", color = Tokens.TextMuted, fontSize = 20.sp)
            }
            Box(
                Modifier.width(340.dp).height(36.dp).clip(RoundedCornerShape(50))
                    .background(Tokens.Container.copy(alpha = 0.9f))
                    .clickable { onSearch() }
                    .padding(horizontal = 16.dp),
                contentAlignment = Alignment.CenterStart,
            ) {
                Text("Search songs, artists, albums…", color = Tokens.TextMuted, fontSize = 13.sp)
            }
            Spacer(Modifier.width(12.dp))
            Text(Backend.version, color = Tokens.TextMuted, fontSize = 11.sp, maxLines = 1)
            Spacer(Modifier.width(8.dp))
            FpsCounter()
            Spacer(Modifier.width(8.dp))
            TextButton(onClick = onPreset) {
                Text("Preset: ${preset.label}", color = Tokens.TextSecondary, fontSize = 13.sp)
            }
            Spacer(Modifier.width(4.dp))
            WindowControls(awtWindow, onClose)
        }
        HorizontalDivider(color = Tokens.OutlineVariant.copy(alpha = 0.6f))
    }
}

@Composable
fun WindowControls(awtWindow: java.awt.Frame, onClose: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        CaptionButton("–") { awtWindow.setExtendedState(java.awt.Frame.ICONIFIED) }
        CaptionButton("▢") {
            val maximized = awtWindow.getExtendedState() and java.awt.Frame.MAXIMIZED_BOTH != 0
            awtWindow.setExtendedState(if (maximized) 0 else java.awt.Frame.MAXIMIZED_BOTH)
        }
        CaptionButton("✕", danger = true, onClick = onClose)
    }
}

@Composable
fun CaptionButton(label: String, danger: Boolean = false, onClick: () -> Unit) {
    var hovered by remember { mutableStateOf(false) }
    val bg by animateColorAsState(
        if (hovered) (if (danger) Color(0xFFE81123) else Tokens.High) else Color.Transparent,
        Motion.hoverIn(), label = "captionBg",
    )
    Box(
        Modifier.width(46.dp).height(32.dp)
            .background(bg)
            .onHoverChangedCompat { hovered = it }
            .clickable { onClick() },
        contentAlignment = Alignment.Center,
    ) {
        Text(label, color = Color.White, fontSize = 13.sp)
    }
}

fun Modifier.onHoverChangedCompat(onChanged: (Boolean) -> Unit): Modifier =
    pointerInput(Unit) {
        var hovering = false
        awaitPointerEventScope {
            while (true) {
                val ev = awaitPointerEvent(androidx.compose.ui.input.pointer.PointerEventPass.Initial)
                val change = ev.changes.firstOrNull() ?: continue
                val inside = change.position.x in 0f..size.width.toFloat() &&
                    change.position.y in 0f..size.height.toFloat()
                val now = when (ev.type) {
                    androidx.compose.ui.input.pointer.PointerEventType.Enter -> true
                    androidx.compose.ui.input.pointer.PointerEventType.Exit -> false
                    else -> inside
                }
                if (now != hovering) { hovering = now; onChanged(now) }
            }
        }
    }

// ------------------------------------------------------------------- rail

@Composable
fun SidebarEdgeResize(onResize: (androidx.compose.ui.unit.Dp) -> Unit) {
    val density = LocalDensity.current
    Box(
        Modifier
            .width(8.dp)
            .fillMaxHeight()
            .offset(x = (-4).dp)
            .pointerInput(Unit) {
                detectHorizontalDragGestures { change, dragAmount ->
                    change.consume()
                    with(density) { onResize(dragAmount.toDp()) }
                }
            },
    )
}

@Composable
fun NavRail(screen: Screen, width: androidx.compose.ui.unit.Dp, collapsed: Boolean, onSelect: (Screen) -> Unit) {
    val effectiveWidth = if (collapsed) Tokens.RailCollapsed else width
    Column(
        Modifier.width(effectiveWidth).fillMaxHeight().background(Tokens.Lowest.copy(alpha = 0.92f))
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Screen.entries.forEach { item ->
            val selected = item == screen
            val pill by animateColorAsState(
                if (selected) Tokens.Container else Color.Transparent, Motion.normal(), label = "navpill",
            )
            Row(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(R(12.dp))).background(pill)
                    .clickable { onSelect(item) }.padding(horizontal = 14.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(
                    Modifier.size(22.dp).clip(CircleShape)
                        .background(if (selected) Tokens.Primary else Tokens.High),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(item.label.take(1), color = Tokens.OnPrimary, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                }
                if (!collapsed) {
                    Spacer(Modifier.width(14.dp))
                    Text(
                        item.label,
                        color = if (selected) Tokens.TextPrimary else Tokens.TextSecondary,
                        fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                        fontSize = 15.sp,
                        maxLines = 1,
                    )
                }
            }
        }
        Spacer(Modifier.weight(1f))
        if (!collapsed) {
            Text(
                "Local library ready\nOffline: cached home",
                color = Tokens.TextMuted, fontSize = 12.sp,
                modifier = Modifier.padding(horizontal = 14.dp),
            )
        }
    }
    Box(Modifier.width(1.dp).fillMaxHeight().background(Tokens.OutlineVariant.copy(alpha = 0.6f)))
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
                if (loading || track == null) ShimmerCard() else TrackCard(track) { onPlay(track) }
            }
        }
    }
}

@Composable
fun ShimmerCard() {
    val brush = shimmerBrush()
    Column(Modifier.width(Tokens.ShelfArt)) {
        Box(
            Modifier.size(Tokens.ShelfArt).clip(RoundedCornerShape(R(Tokens.CardRadius)))
                .background(brush),
        )
        Spacer(Modifier.height(8.dp))
        Box(Modifier.fillMaxWidth(0.7f).height(12.dp).clip(RoundedCornerShape(R(6.dp))).background(brush))
    }
}

@Composable
fun ArtworkBox(track: Track, size: androidx.compose.ui.unit.Dp, accent: Color = Tokens.AccentDefault) {
    Box(
        Modifier.size(size).clip(RoundedCornerShape(R(Tokens.CardRadius)))
            .background(Brush.linearGradient(listOf(track.c1.copy(alpha = 0.9f), track.c2))),
        contentAlignment = Alignment.BottomStart,
    ) {
        Text(
            track.title.take(1),
            color = Color.White.copy(alpha = 0.92f),
            fontSize = (size.value * 0.45f).sp,
            fontWeight = FontWeight.Bold,
            modifier = Modifier.padding(10.dp),
        )
    }
}

@Composable
fun TrackCard(track: Track, onClick: () -> Unit) {
    var hovered by remember { mutableStateOf(false) }
    val scale by animateFloatAsState(
        if (hovered) 1.03f else 1f,
        spring(dampingRatio = 0.62f, stiffness = 380f), label = "cardJelly",
    )
    val playAlpha by animateFloatAsState(
        if (hovered) 1f else 0f,
        if (hovered) Motion.hoverIn() else Motion.hoverOut(), label = "cardPlay",
    )
    Column(
        Modifier.width(Tokens.ShelfArt).onHoverChangedCompat { hovered = it }.clickable { onClick() },
    ) {
        Box(
            Modifier.graphicsLayer { scaleX = scale; scaleY = scale },
        ) {
            ArtworkBox(track, Tokens.ShelfArt)
            Box(
                Modifier.align(Alignment.BottomEnd).padding(10.dp).size(44.dp)
                    .alpha(playAlpha).clip(CircleShape).background(Tokens.Primary),
                contentAlignment = Alignment.Center,
            ) {
                Text("▶", color = Color.Black, fontSize = 16.sp)
            }
        }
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
    val history = remember { mutableStateListOf("Rick Astley", "Bohemian Rhapsody", "Arijit Singh tamil hits") }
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
                    modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(R(10.dp)))
                        .clickable { query = entry }.padding(vertical = 8.dp, horizontal = 10.dp),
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
                        colors = FilterChipDefaults.filterChipColors(
                            selectedContainerColor = Tokens.PrimaryContainer,
                            selectedLabelColor = Tokens.OnPrimaryContainer,
                        ),
                    )
                }
            }
            Spacer(Modifier.height(16.dp))
            val results = fakeTracks.filter {
                it.title.contains(debounced, ignoreCase = true) || it.artist.contains(debounced, ignoreCase = true)
            }
            if (results.isEmpty()) {
                Text("No results for “$debounced” — try the local library spelling.", color = Tokens.TextSecondary)
            } else {
                Text("Songs", fontSize = 18.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
                LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    items(results) { track ->
                        SearchRow(track) { onPlay(track) }
                    }
                }
            }
        }
    }
}

@Composable
fun SearchRow(track: Track, onClick: () -> Unit) {
    var hovered by remember { mutableStateOf(false) }
    val bg by animateColorAsState(
        if (hovered) Tokens.Container else Color.Transparent,
        if (hovered) Motion.hoverIn() else Motion.hoverOut(), label = "searchRowBg",
    )
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(R(12.dp))).background(bg)
            .onHoverChangedCompat { hovered = it }
            .clickable { onClick() }.padding(10.dp),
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

// ---------------------------------------------------------------- library

@Composable
fun LibraryScreen(onOpenDownloads: () -> Unit) {
    LazyColumn(
        Modifier.fillMaxSize().padding(horizontal = Tokens.PagePad),
        contentPadding = PaddingValues(vertical = 20.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item { Text("Library", fontSize = 28.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary) }
        item { ListRow("Liked Songs", "${fakeTracks.size} songs") }
        item { ListRow("Harness Mix", "Playlist • 3 songs") }
        item { ListRow("History", "Recently played") }
        item { ListRow("Downloads", "Offline files") { onOpenDownloads() } }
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
        Modifier.fillMaxWidth().clip(RoundedCornerShape(R(16.dp))).background(Tokens.Container)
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
                trackColor = Tokens.Low,
            )
        }
    }
}

@Composable
fun ListRow(title: String, subtitle: String, onClick: () -> Unit = {}) {
    var hovered by remember { mutableStateOf(false) }
    val bg by animateColorAsState(
        if (hovered) Tokens.High else Tokens.Container,
        if (hovered) Motion.hoverIn() else Motion.hoverOut(), label = "listRowBg",
    )
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(R(16.dp))).background(bg)
            .onHoverChangedCompat { hovered = it }
            .clickable { onClick() }.padding(16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(48.dp).clip(RoundedCornerShape(R(12.dp))).background(Tokens.Highest))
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
    wavy: Boolean,
    showKnob: Boolean,
    spin: Boolean,
    onToggleLyrics: () -> Unit,
    onToggle: () -> Unit,
    onNext: () -> Unit,
    onPrevious: () -> Unit,
    onPresets: () -> Unit,
    onQueue: () -> Unit,
    onClose: () -> Unit,
) {
    var position by remember(track.id) { mutableFloatStateOf(0.22f) }
    var preview by remember { mutableStateOf<Float?>(null) }
    var lyricsGrabbed by remember { mutableStateOf(false) }
    LaunchedEffect(playing) {
        while (playing) {
            delay(250)
            if (preview == null) position = (position + 0.002f).coerceAtMost(1f)
        }
    }
    Box(Modifier.fillMaxSize().background(Tokens.BgSolid.copy(alpha = 0.94f))) {
        Box(
            Modifier.fillMaxSize().background(
                Brush.verticalGradient(listOf(accent.copy(alpha = 0.30f), Color.Transparent)),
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
                TextButton(onClick = onQueue) { Text("Queue", color = Tokens.TextSecondary) }
                TextButton(onClick = onPresets) {
                    Text("Preset: ${preset.label}", color = Tokens.TextSecondary)
                }
            }
            Spacer(Modifier.height(24.dp))
            if (showLyrics) {
                val activeIndex = if (lyricsGrabbed) -1 else (position * lyricLines.size).toInt().coerceIn(0, lyricLines.lastIndex)
                Column(
                    Modifier.width(560.dp).weight(1f)
                        .pointerInput(Unit) {
                            detectDragGestures { change, _ ->
                                change.consume()
                                lyricsGrabbed = true
                            }
                        },
                    verticalArrangement = Arrangement.Center,
                ) {
                    lyricLines.forEachIndexed { index, line ->
                        val active = index == activeIndex
                        val sizeFactor by animateFloatAsState(
                            if (active) 1.3f else 1f, Motion.emphasized(), label = "lyricSize",
                        )
                        Text(
                            line,
                            color = if (active) Tokens.TextPrimary else Tokens.TextMuted,
                            fontSize = (20f * sizeFactor).sp,
                            fontWeight = if (active) FontWeight.Bold else FontWeight.Normal,
                            modifier = Modifier.padding(vertical = 6.dp),
                        )
                    }
                    Spacer(Modifier.height(16.dp))
                    if (lyricsGrabbed) {
                        Text(
                            "Auto-scroll paused — you grabbed the lyrics",
                            color = Tokens.Primary, fontSize = 12.sp,
                            modifier = Modifier.clickable { lyricsGrabbed = false }.padding(6.dp),
                        )
                    } else {
                        Text("Lyrics from LRCLIB (lrclib.net)", color = Tokens.TextMuted, fontSize = 12.sp)
                    }
                }
            } else {
                if (spin) {
                    VinylDisc(playing = playing, size = 340.dp, base = track.c2, label = track.title)
                } else {
                    ArtworkBox(track, 340.dp, accent)
                }
                Spacer(Modifier.height(28.dp))
                Text(track.title, fontSize = 28.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
                Text("${track.artist} • ${track.album}", fontSize = 16.sp, color = Tokens.TextSecondary)
                Spacer(Modifier.height(8.dp))
                Column(Modifier.width(560.dp)) {
                    Scrubber(
                        progress = position,
                        onScrub = { position = it },
                        wavy = wavy,
                        showKnob = showKnob,
                        onPreview = { preview = it },
                    )
                    Row(Modifier.fillMaxWidth()) {
                        val shownSec = ((preview ?: position) * 213).toInt()
                        Text("${shownSec / 60}:${"%02d".format(shownSec % 60)}", color = Tokens.TextMuted, fontSize = 12.sp)
                        Spacer(Modifier.weight(1f))
                        Text(track.duration, color = Tokens.TextMuted, fontSize = 12.sp)
                    }
                }
                Spacer(Modifier.height(16.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(20.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("⇄", color = Tokens.TextSecondary, fontSize = 20.sp)
                    Text("⏮", color = Tokens.TextSecondary, fontSize = 24.sp, modifier = Modifier.clickable { onPrevious() }.padding(8.dp))
                    Box(
                        Modifier.size(72.dp).clip(CircleShape)
                            .background(Color.White).clickable { onToggle() },
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(if (playing) "❚❚" else "▶", color = Color.Black, fontSize = 26.sp)
                    }
                    Text("⏭", color = Tokens.TextSecondary, fontSize = 24.sp, modifier = Modifier.clickable { onNext() }.padding(8.dp))
                    Text("⇄", color = Tokens.TextSecondary, fontSize = 20.sp)
                }
            }
        }
    }
}

// -------------------------------------------------------------- queue drawer

@Composable
fun QueueDrawer(
    visible: Boolean,
    queue: MutableList<Track>,
    currentId: String,
    onDismiss: () -> Unit,
    onPlay: (Track) -> Unit,
) {
    val density = LocalDensity.current
    val rowHeightPx = with(density) { 64.dp.toPx() }
    var draggingId by remember { mutableStateOf<String?>(null) }
    var dragOffsetPx by remember { mutableFloatStateOf(0f) }
    AnimatedVisibility(
        visible = visible,
        enter = slideInHorizontally(spring(dampingRatio = 0.85f, stiffness = 320f)) { it } + fadeIn(Motion.fast()),
        exit = slideOutHorizontally(Motion.normal()) { it } + fadeOut(Motion.fast()),
        modifier = Modifier.fillMaxSize(),
    ) {
        Box(Modifier.fillMaxSize()) {
            Box(
                Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.45f))
                    .clickable { onDismiss() },
            )
            Column(
                Modifier.align(Alignment.CenterEnd).width(Tokens.EngineWidth).fillMaxHeight()
                    .background(Tokens.Low)
                    .clickable(enabled = false) {}
                    .padding(20.dp),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("Queue", fontSize = 22.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
                    Spacer(Modifier.weight(1f))
                    Text("✕", color = Tokens.TextSecondary, fontSize = 16.sp,
                        modifier = Modifier.clickable { onDismiss() }.padding(8.dp))
                }
                Spacer(Modifier.height(6.dp))
                Text(
                    "Long-press a row and drag to reorder",
                    color = Tokens.TextMuted, fontSize = 12.5.sp,
                )
                Spacer(Modifier.height(12.dp))
                LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    itemsIndexed(queue.toList(), key = { _, t -> t.id }) { index, track ->
                        val isDragging = draggingId == track.id
                        val elevation = if (isDragging) 8.dp else 0.dp
                        Row(
                            Modifier.fillMaxWidth().height(60.dp)
                                .graphicsLayer {
                                    translationY = if (isDragging) dragOffsetPx else 0f
                                    shadowElevation = if (isDragging) 12f else 0f
                                }
                                .clip(RoundedCornerShape(R(12.dp)))
                                .background(if (track.id == currentId) Tokens.Container else Color.Transparent)
                                .pointerInput(track.id) {
                                    detectDragGesturesAfterLongPress(
                                        onDragStart = {
                                            draggingId = track.id
                                            dragOffsetPx = 0f
                                        },
                                        onDragEnd = { draggingId = null; dragOffsetPx = 0f },
                                        onDragCancel = { draggingId = null; dragOffsetPx = 0f },
                                    ) { change, drag ->
                                        change.consume()
                                        if (draggingId == null) {
                                            draggingId = track.id
                                            dragOffsetPx = 0f
                                        }
                                        if (draggingId == track.id) {
                                            dragOffsetPx += drag.y
                                            val steps = (dragOffsetPx / rowHeightPx).roundToInt()
                                            val target = (index + steps).coerceIn(0, queue.lastIndex)
                                            if (target != index) {
                                                val item = queue.removeAt(index)
                                                queue.add(target, item)
                                                dragOffsetPx -= steps * rowHeightPx
                                            }
                                        }
                                    }
                                }
                                .clickable { onPlay(track) }
                                .padding(horizontal = 12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            ArtworkBox(track, 40.dp)
                            Spacer(Modifier.width(12.dp))
                            Column(Modifier.weight(1f)) {
                                Text(
                                    track.title,
                                    color = if (track.id == currentId) Tokens.Primary else Tokens.TextPrimary,
                                    fontSize = 15.sp, fontWeight = FontWeight.Medium, maxLines = 1,
                                )
                                Text(track.artist, color = Tokens.TextSecondary, fontSize = 13.sp, maxLines = 1)
                            }
                            Text(track.duration, color = Tokens.TextMuted, fontSize = 13.sp)
                            Spacer(Modifier.width(6.dp))
                            Text("≡", color = Tokens.TextMuted, fontSize = 18.sp)
                        }
                        if (isDragging) Spacer(Modifier.height(elevation))
                    }
                }
            }
        }
    }
}

// --------------------------------------------------------------- miniplayer

@Composable
fun MiniPlayer(
    track: Track,
    playing: Boolean,
    showVisualizer: Boolean,
    onToggle: () -> Unit,
    onExpand: () -> Unit,
    onPresets: () -> Unit,
    onQueue: () -> Unit,
) {
    var progress by remember { mutableFloatStateOf(0.3f) }
    LaunchedEffect(playing) {
        while (playing) {
            delay(500)
            progress = (progress + 0.002f).coerceAtMost(1f)
        }
    }
    Column(Modifier.fillMaxWidth().background(Tokens.Low.copy(alpha = 0.94f))) {
        HorizontalDivider(color = Tokens.OutlineVariant.copy(alpha = 0.6f))
        Box(Modifier.fillMaxWidth().height(3.dp).background(Tokens.Highest)) {
            Box(Modifier.fillMaxHeight().fillMaxWidth(progress).background(Tokens.Primary))
        }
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
            if (showVisualizer) {
                VisualizerBars(playing)
                Spacer(Modifier.width(14.dp))
            }
            TextButton(onClick = onPresets) { Text("Presets", color = Tokens.TextSecondary, fontSize = 13.sp) }
            TextButton(onClick = onQueue) { Text("Queue", color = Tokens.TextSecondary, fontSize = 13.sp) }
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

@Composable
fun VisualizerBars(playing: Boolean) {
    val transition = rememberInfiniteTransition(label = "viz")
    Row(horizontalArrangement = Arrangement.spacedBy(3.dp), verticalAlignment = Alignment.Bottom) {
        for (i in 0 until 5) {
            val h by transition.animateFloat(
                initialValue = 4f, targetValue = (10 + i * 3).toFloat(),
                animationSpec = infiniteRepeatable(
                    tween(420 + i * 90, easing = Motion.Emphasized), RepeatMode.Reverse,
                ),
                label = "vizBar$i",
            )
            Box(
                Modifier.width(3.dp).height((if (playing) h else 4f).dp)
                    .clip(RoundedCornerShape(2.dp))
                    .background(Tokens.Primary),
            )
        }
    }
}

// --------------------------------------------------------------- preset sheet

@Composable
fun PresetSheet(
    visible: Boolean,
    selected: Preset,
    smooth: Boolean,
    onSelect: (Preset) -> Unit,
    onDismiss: () -> Unit,
) {
    AnimatedVisibility(
        visible = visible,
        enter = slideInVertically(
            if (smooth) spring(dampingRatio = 0.78f, stiffness = 300f) else Motion.emphasized(),
        ) { it } + fadeIn(Motion.normal()),
        exit = slideOutVertically(Motion.normal()) { it } + fadeOut(Motion.fast()),
        modifier = Modifier.fillMaxSize(),
    ) {
        Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.55f)).clickable { onDismiss() }) {
            Column(
                Modifier.align(Alignment.BottomCenter).fillMaxWidth(0.55f)
                    .clip(RoundedCornerShape(topStart = R(28.dp), topEnd = R(28.dp)))
                    .background(Tokens.Container).clickable(enabled = false) {}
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
                    var hovered by remember(preset) { mutableStateOf(false) }
                    val bg by animateColorAsState(
                        if (active) Tokens.High else if (hovered) Tokens.Low else Color.Transparent,
                        if (hovered) Motion.hoverIn() else Motion.hoverOut(), label = "presetRow",
                    )
                    Row(
                        Modifier.fillMaxWidth().clip(RoundedCornerShape(R(14.dp))).background(bg)
                            .onHoverChangedCompat { hovered = it }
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
    val windowState = rememberWindowState(width = 1280.dp, height = 800.dp)
    Window(
        onCloseRequest = ::exitApplication,
        title = "infi-G",
        state = windowState,
        undecorated = true,
    ) {
        LaunchedEffect(Unit) {
            window.minimumSize = java.awt.Dimension(800, 540)
        }
        App(awtWindow = window, onClose = ::exitApplication)
    }
}

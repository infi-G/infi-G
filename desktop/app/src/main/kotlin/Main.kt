// infi-G desktop shell — Riff UI/UX copy on our Compose stack, wired to
// the Rust Core over the #32 JSON C-ABI. Every screen reads AppModel
// (real Core state); there is no mock data path.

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
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.application
import androidx.compose.ui.window.rememberWindowState
import kotlinx.coroutines.delay
import androidx.compose.runtime.snapshotFlow
import kotlinx.coroutines.flow.collectLatest
import kotlin.math.roundToInt

// ------------------------------------------------------------------ enums

enum class Screen(val label: String) {
    Home("Home"), Search("Search"), Library("Library"), Downloads("Downloads"), Settings("Settings"),
}

enum class Preset(val label: String, val detail: String, val wire: String) {
    Default("Default", "No effects", "default"),
    SpeedUpOrigPitch("Speed up (orig pitch)", "1.35× stretch, pitch kept", "speed_up_orig_pitch"),
    SpeedUp("Speed up", "1.30× pitch-coupled", "speed_up"),
    SlowedReverb("Slowed + reverb", "0.82× · reverb 65 · echo 15", "slowed_reverb"),
    Nightcore("Nightcore", "1.25× · reverb 20", "nightcore"),
    Distortion("Distortion", "amount 75 · volume 1.25", "distortion");

    companion object {
        fun fromWire(name: String): Preset = entries.firstOrNull { it.wire == name } ?: Default
    }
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
fun App(model: AppModel, awtWindow: java.awt.Frame, onClose: () -> Unit) {
    LaunchedEffect(Unit) { model.start() }
    DisposableEffect(Unit) { onDispose { model.shutdown() } }

    var screen by remember { mutableStateOf(Screen.Home) }
    var showPresets by remember { mutableStateOf(false) }
    var showLyrics by remember { mutableStateOf(false) }
    var expanded by remember { mutableStateOf(false) }
    var showQueue by remember { mutableStateOf(false) }
    var showMeshConfig by remember { mutableStateOf(false) }
    var sidebarWidth by remember { mutableStateOf(Tokens.SidebarDefault) }
    val settings = remember { UiSettings() }
    val mesh = remember { MeshState() }
    var restored by remember { mutableStateOf(false) }

    // Restore UI-local settings (labels/values only; Core owns all data).
    LaunchedEffect(Unit) {
        val saved = model.readUiSettings()
        settings.restore(saved)
        saved["mesh_brightness"]?.toFloatOrNull()?.let { mesh.brightness = it }
        saved["mesh_softness"]?.toFloatOrNull()?.let { mesh.softness = it }
        saved["banners_enabled"]?.toBooleanStrictOrNull()?.let { mesh.enabled = it }
        saved["volume"]?.toFloatOrNull()?.let { model.volume = it.coerceIn(0f, 1f) }
        saved["search_history"]?.let { raw ->
            runCatching { model.searchHistory = parseJson(raw).strList() }
        }
        restored = true
    }

    // Persist UI-local settings + volume (debounced) whenever they change.
    LaunchedEffect(restored) {
        if (!restored) return@LaunchedEffect
        snapshotFlow {
            val map = settings.snapshotMap().toMutableMap()
            map["mesh_brightness"] = mesh.brightness.toString()
            map["mesh_softness"] = mesh.softness.toString()
            map["banners_enabled"] = mesh.enabled.toString()
            map["volume"] = model.volume.toString()
            if (model.searchHistory.isNotEmpty()) map["search_history"] = toJson(model.searchHistory)
            map.mapValues { it.value.toString() }
        }.collectLatest { map ->
            delay(350)
            model.writeUiSettings(map)
        }
    }

    LaunchedEffect(model.toast?.id) {
        if (model.toast != null) {
            delay(2400)
            model.toast = null
        }
    }

    val accent = accentFor(settings.accentName)
    val animatedAccent by animateColorAsState(accent, Motion.emphasized(), label = "accent")
    val cur = model.current
    val pal = model.palette ?: cur?.let { fallbackPalette(it.id) } ?: (Tokens.Primary to Tokens.PrimaryContainer)
    val meshColors = listOf(pal.first, pal.second, animatedAccent, Tokens.PrimaryContainer)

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
                MeshBackground(mesh, meshColors, settings.performanceMode || !mesh.enabled, Modifier.fillMaxSize())
                Column(Modifier.fillMaxSize()) {
                    if (!settings.hideTitlebar) {
                        TitleBar(
                            model = model,
                            awtWindow = awtWindow,
                            onClose = onClose,
                            onSearch = { screen = Screen.Search },
                            onPreset = { showPresets = true },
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
                                    Screen.Home -> HomeScreen(model)
                                    Screen.Search -> SearchScreen(model) { expanded = false }
                                    Screen.Library -> LibraryScreen(model, onOpenDownloads = { screen = Screen.Downloads })
                                    Screen.Downloads -> DownloadsScreen(model)
                                    Screen.Settings -> SettingsScreen(
                                        model = model,
                                        settings = settings,
                                        mesh = mesh,
                                        onAccent = { settings.accentName = it },
                                        toast = { model.showToast(it) },
                                        onConfigureMesh = { showMeshConfig = true },
                                        onBack = { screen = Screen.Home },
                                    )
                                }
                            }
                        }
                    }
                    MiniPlayer(
                        model = model,
                        showVisualizer = settings.showVisualizer && !settings.performanceMode,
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
                        model = model,
                        accent = animatedAccent,
                        showLyrics = showLyrics,
                        wavy = settings.wavyProgress,
                        showKnob = settings.progressKnob,
                        spin = !settings.performanceMode,
                        onToggleLyrics = { showLyrics = !showLyrics },
                        onPresets = { showPresets = true },
                        onQueue = { showQueue = true },
                        onClose = { expanded = false },
                    )
                }

                QueueDrawer(
                    model = model,
                    visible = showQueue,
                    onDismiss = { showQueue = false },
                )

                PresetSheet(
                    visible = showPresets,
                    selected = model.preset,
                    smooth = settings.smoothPresetTransitions,
                    onSelect = { p ->
                        model.selectPreset(p)
                        showPresets = false
                    },
                    onDismiss = { showPresets = false },
                )

                MeshCustomizerSheet(
                    visible = showMeshConfig,
                    state = mesh,
                    colors = meshColors,
                    onDismiss = { showMeshConfig = false },
                )

                ToastHost(model.toast)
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
    model: AppModel,
    awtWindow: java.awt.Frame,
    onClose: () -> Unit,
    onSearch: () -> Unit,
    onPreset: () -> Unit,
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
            val version = if (model.coreReady) "infi-G core ${model.coreVersion}" else (model.coreError?.let { "core error" } ?: "core…")
            Text(version, color = Tokens.TextMuted, fontSize = 11.sp, maxLines = 1)
            Spacer(Modifier.width(8.dp))
            FpsCounter()
            Spacer(Modifier.width(8.dp))
            TextButton(onClick = onPreset) {
                Text("Preset: ${model.preset.label}", color = Tokens.TextSecondary, fontSize = 13.sp)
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
                val ev = awaitPointerEvent(PointerEventPass.Initial)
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
fun SidebarEdgeResize(onResize: (Dp) -> Unit) {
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
fun NavRail(screen: Screen, width: Dp, collapsed: Boolean, onSelect: (Screen) -> Unit) {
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

// ------------------------------------------------------------------ shared

@Composable
fun ArtworkBox(track: Track, size: Dp, accent: Color = Tokens.AccentDefault) {
    val bitmap = rememberArtwork(track.art)
    val (c1, c2) = fallbackPalette(track.id)
    Box(
        Modifier.size(size).clip(RoundedCornerShape(R(Tokens.CardRadius)))
            .background(Brush.linearGradient(listOf(c1.copy(alpha = 0.9f), c2))),
        contentAlignment = Alignment.BottomStart,
    ) {
        if (bitmap != null) {
            Image(
                bitmap = bitmap,
                contentDescription = track.title,
                contentScale = ContentScale.Crop,
                modifier = Modifier.fillMaxSize(),
            )
        } else {
            Text(
                track.title.take(1),
                color = Color.White.copy(alpha = 0.92f),
                fontSize = (size.value * 0.45f).sp,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.padding(10.dp),
            )
        }
    }
}

@Composable
fun ArtworkThumb(url: String?, fallbackKey: String, size: Dp, round: Boolean = false, label: String = "♪") {
    val bitmap = rememberArtwork(url)
    val (c1, c2) = fallbackPalette(fallbackKey)
    val shape = if (round) CircleShape else RoundedCornerShape(R(Tokens.CardRadius))
    Box(
        Modifier.size(size).clip(shape).background(Brush.linearGradient(listOf(c1, c2))),
        contentAlignment = Alignment.Center,
    ) {
        if (bitmap != null) {
            Image(
                bitmap = bitmap,
                contentDescription = label,
                contentScale = ContentScale.Crop,
                modifier = Modifier.fillMaxSize().clip(shape),
            )
        } else {
            Text(label.take(1), color = Color.White, fontWeight = FontWeight.Bold, fontSize = (size.value * 0.36f).sp)
        }
    }
}

// ------------------------------------------------------------------- home

@Composable
fun HomeScreen(model: AppModel) {
    if (!model.coreReady && model.coreError == null) {
        // Core still opening (first launch migrations etc.).
        LazyColumn(
            Modifier.fillMaxSize().padding(horizontal = Tokens.PagePad),
            contentPadding = PaddingValues(vertical = 20.dp),
            verticalArrangement = Arrangement.spacedBy(28.dp),
        ) {
            item { Text("Home", fontSize = 28.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary) }
            items(3) { ShelfRow(title = null, items = null) }
        }
        return
    }
    val err = model.coreError
    if (err != null) {
        Column(Modifier.fillMaxSize().padding(Tokens.PagePad), verticalArrangement = Arrangement.Center) {
            Text("Core failed to open", fontSize = 22.sp, fontWeight = FontWeight.Bold, color = Tokens.Negative)
            Spacer(Modifier.height(8.dp))
            Text(err, color = Tokens.TextSecondary, fontSize = 14.sp)
            Spacer(Modifier.height(8.dp))
            Text("Check that infi_g_core.dll is on jna.library.path and see ~/.infi-g/logs.", color = Tokens.TextMuted, fontSize = 13.sp)
        }
        return
    }
    LazyColumn(
        Modifier.fillMaxSize().padding(horizontal = Tokens.PagePad),
        contentPadding = PaddingValues(vertical = 20.dp),
        verticalArrangement = Arrangement.spacedBy(28.dp),
    ) {
        item {
            Column {
                Text("Home", fontSize = 28.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
                Text(
                    when {
                        model.homeOffline -> "Offline — showing cached home feed"
                        model.homeStale -> "Refreshing browse feed…"
                        else -> "Fresh from YouTube Music browse"
                    },
                    color = Tokens.TextSecondary, fontSize = 14.sp,
                )
            }
        }
        when {
            model.homeShelves.isNotEmpty() -> {
                items(model.homeShelves) { shelf ->
                    val playable = shelf.items.filter { it.kind == "track" && it.durationMs != null }.map { item ->
                        Track(
                            id = item.id,
                            title = item.title,
                            artist = item.subtitle ?: "Unknown artist",
                            durationMs = item.durationMs ?: 0L,
                            art = artUrlFor(item.id, item.thumb),
                        )
                    }
                    ShelfRow(
                        title = shelf.title,
                        items = shelf.items,
                        onTrackClick = { item ->
                            val t = playable.firstOrNull { it.id == item.id }
                            if (t != null) model.playTrack(t, playable)
                        },
                        onCardClick = { item ->
                            model.showToast("${item.kind.replaceFirstChar { it.uppercase() }} page: ${item.title} — browse-page command not in the #32 ABI yet")
                        },
                    )
                }
            }
            model.homeLoading -> items(4) { ShelfRow(title = null, items = null) }
            else -> item {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        model.homeError?.let { "Couldn't load Home: $it" } ?: "Home feed is empty",
                        color = Tokens.TextSecondary, fontSize = 15.sp,
                    )
                    Button(onClick = { model.loadHome() }) { Text("Retry") }
                }
            }
        }
    }
}

@Composable
fun ShelfRow(
    title: String?,
    items: List<ShelfItemUi>?,
    onTrackClick: (ShelfItemUi) -> Unit = {},
    onCardClick: (ShelfItemUi) -> Unit = {},
) {
    Column {
        if (title == null) {
            Box(Modifier.width(180.dp).height(22.dp).clip(RoundedCornerShape(R(8.dp))).background(shimmerBrush()))
        } else {
            Text(title, fontSize = 20.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
        }
        Spacer(Modifier.height(12.dp))
        LazyRow(horizontalArrangement = Arrangement.spacedBy(Tokens.Gap)) {
            if (items == null) {
                items(4) { ShimmerCard() }
            } else {
                items(items, key = { it.id + it.kind }) { item ->
                    ShelfCard(item) {
                        if (item.kind == "track" && item.durationMs != null) onTrackClick(item) else onCardClick(item)
                    }
                }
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
        Spacer(Modifier.height(6.dp))
        Box(Modifier.fillMaxWidth(0.45f).height(10.dp).clip(RoundedCornerShape(R(6.dp))).background(brush))
    }
}

@Composable
fun ShelfCard(item: ShelfItemUi, onClick: () -> Unit) {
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
        Box(Modifier.graphicsLayer { scaleX = scale; scaleY = scale }) {
            ArtworkThumb(item.thumb, item.id, Tokens.ShelfArt, round = item.round, label = item.title.take(1))
            if (item.kind == "track" && item.durationMs != null) {
                Box(
                    Modifier.align(Alignment.BottomEnd).padding(10.dp).size(44.dp)
                        .alpha(playAlpha).clip(CircleShape).background(Tokens.Primary),
                    contentAlignment = Alignment.Center,
                ) {
                    Text("▶", color = Color.Black, fontSize = 16.sp)
                }
            }
        }
        Spacer(Modifier.height(8.dp))
        Text(item.title, color = Tokens.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(
            item.subtitle ?: "",
            color = Tokens.TextSecondary, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
    }
}

// ----------------------------------------------------------------- search

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SearchScreen(model: AppModel, onPlayFromSearch: () -> Unit) {
    var query by remember { mutableStateOf("") }
    var chip by remember { mutableStateOf("All") }
    val focusRequester = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { focusRequester.requestFocus() } }
    LaunchedEffect(query) {
        delay(300)
        val q = query.trim()
        model.search(q)
        if (q.isNotEmpty()) model.addSearchHistory(q)
    }
    Column(Modifier.fillMaxSize().padding(horizontal = Tokens.PagePad, vertical = 20.dp)) {
        OutlinedTextField(
            value = query,
            onValueChange = { query = it },
            modifier = Modifier.fillMaxWidth(0.72f).height(52.dp).focusRequester(focusRequester),
            placeholder = { Text("Search songs, artists, albums, playlists…") },
            shape = RoundedCornerShape(26.dp),
            singleLine = true,
        )
        Spacer(Modifier.height(14.dp))
        if (query.isBlank()) {
            Text("Recent searches", fontSize = 18.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
            Spacer(Modifier.height(8.dp))
            if (model.searchHistory.isEmpty()) {
                Text("No recent searches yet.", color = Tokens.TextMuted, fontSize = 14.sp)
            }
            model.searchHistory.forEach { entry ->
                Text(
                    "◷  $entry", color = Tokens.TextSecondary, fontSize = 15.sp,
                    modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(R(10.dp)))
                        .clickable { query = entry }.padding(vertical = 8.dp, horizontal = 10.dp),
                )
            }
            Text(
                "Tip: typing searches YouTube Music after a 300 ms debounce.",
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
            val results = model.searchResults
            when {
                model.searchLoading && results == null -> {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        repeat(5) {
                            Box(Modifier.fillMaxWidth().height(64.dp).clip(RoundedCornerShape(R(12.dp))).background(shimmerBrush()))
                        }
                    }
                }
                model.searchError != null -> {
                    Text("Search failed: ${model.searchError}", color = Tokens.Negative, fontSize = 14.sp)
                }
                results == null -> Text("Type to search.", color = Tokens.TextMuted, fontSize = 14.sp)
                results.songs.isEmpty() && results.albums.isEmpty() && results.artists.isEmpty() && results.playlists.isEmpty() -> {
                    Text("No results for “${query.trim()}”.", color = Tokens.TextSecondary)
                }
                else -> {
                    if (results.local || results.fallback) {
                        Text(
                            if (results.local) "Offline — showing local library matches" else "Showing fallback results",
                            color = Tokens.Warning, fontSize = 12.sp,
                        )
                        Spacer(Modifier.height(8.dp))
                    }
                    LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        if ((chip == "All" || chip == "Songs") && results.songs.isNotEmpty()) {
                            item {
                                Text("Songs", fontSize = 18.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
                            }
                            items(results.songs, key = { "s:" + it.id }) { track ->
                                SearchRow(model, track) { model.playTrack(track, results.songs) }
                            }
                        }
                        if ((chip == "All" || chip == "Albums") && results.albums.isNotEmpty()) {
                            item {
                                Spacer(Modifier.height(8.dp))
                                Text("Albums", fontSize = 18.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
                            }
                            item {
                                LazyRow(horizontalArrangement = Arrangement.spacedBy(Tokens.Gap)) {
                                    items(results.albums, key = { "a:" + it.browseId }) { album ->
                                        SearchCard(album.title, album.artist, album.thumb, "a:" + album.browseId) {
                                            model.showToast("Album page: ${album.title} — browse-page command not in the #32 ABI yet")
                                        }
                                    }
                                }
                            }
                        }
                        if ((chip == "All" || chip == "Artists") && results.artists.isNotEmpty()) {
                            item {
                                Spacer(Modifier.height(8.dp))
                                Text("Artists", fontSize = 18.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
                            }
                            item {
                                LazyRow(horizontalArrangement = Arrangement.spacedBy(Tokens.Gap)) {
                                    items(results.artists, key = { "ar:" + it.browseId }) { artist ->
                                        SearchCard(artist.name, artist.subscribers, artist.thumb, "ar:" + artist.browseId, round = true) {
                                            model.showToast("Artist page: ${artist.name} — browse-page command not in the #32 ABI yet")
                                        }
                                    }
                                }
                            }
                        }
                        if ((chip == "All" || chip == "Playlists") && results.playlists.isNotEmpty()) {
                            item {
                                Spacer(Modifier.height(8.dp))
                                Text("Playlists", fontSize = 18.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
                            }
                            item {
                                LazyRow(horizontalArrangement = Arrangement.spacedBy(Tokens.Gap)) {
                                    items(results.playlists, key = { "p:" + it.browseId }) { pl ->
                                        SearchCard(pl.title, pl.author, pl.thumb, "p:" + pl.browseId) {
                                            model.showToast("Playlist page: ${pl.title} — browse-page command not in the #32 ABI yet")
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun SearchCard(
    title: String,
    subtitle: String?,
    thumb: String?,
    key: String,
    round: Boolean = false,
    onClick: () -> Unit,
) {
    var hovered by remember { mutableStateOf(false) }
    val scale by animateFloatAsState(
        if (hovered) 1.03f else 1f,
        spring(dampingRatio = 0.62f, stiffness = 380f), label = "searchCardJelly",
    )
    Column(
        Modifier.width(160.dp).onHoverChangedCompat { hovered = it }.clickable { onClick() },
    ) {
        Box(Modifier.graphicsLayer { scaleX = scale; scaleY = scale }) {
            ArtworkThumb(thumb, key, 160.dp, round = round, label = title.take(1))
        }
        Spacer(Modifier.height(8.dp))
        Text(title, color = Tokens.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (!subtitle.isNullOrBlank()) {
            Text(subtitle, color = Tokens.TextSecondary, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

@Composable
fun SearchRow(model: AppModel, track: Track, onClick: () -> Unit) {
    var hovered by remember { mutableStateOf(false) }
    val bg by animateColorAsState(
        if (hovered) Tokens.Container else Color.Transparent,
        if (hovered) Motion.hoverIn() else Motion.hoverOut(), label = "searchRowBg",
    )
    val liked = track.id in model.likedIds
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(R(12.dp))).background(bg)
            .onHoverChangedCompat { hovered = it }
            .clickable { onClick() }.padding(10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        ArtworkBox(track, 48.dp)
        Spacer(Modifier.width(14.dp))
        Column(Modifier.weight(1f)) {
            Text(track.title, color = Tokens.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                listOfNotNull(track.artist, track.album).joinToString(" • "),
                color = Tokens.TextSecondary, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
        }
        if (track.explicit) {
            Text("E", color = Tokens.Warning, fontSize = 12.sp, fontWeight = FontWeight.Bold)
            Spacer(Modifier.width(10.dp))
        }
        Text(
            if (liked) "♥" else "♡",
            color = if (liked) Tokens.Primary else Tokens.TextMuted,
            fontSize = 16.sp,
            modifier = Modifier.clickable { model.toggleLike(track) }.padding(8.dp),
        )
        Text(
            "＋", color = Tokens.TextMuted, fontSize = 16.sp,
            modifier = Modifier.clickable { model.addToQueue(track) }.padding(8.dp),
        )
        Text(track.duration, color = Tokens.TextMuted, fontSize = 13.sp)
    }
}

// ---------------------------------------------------------------- library

@Composable
fun LibraryScreen(model: AppModel, onOpenDownloads: () -> Unit) {
    LazyColumn(
        Modifier.fillMaxSize().padding(horizontal = Tokens.PagePad),
        contentPadding = PaddingValues(vertical = 20.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item { Text("Library", fontSize = 28.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary) }
        item {
            ListRow(
                title = "Liked Songs",
                subtitle = "${model.liked.size} songs",
                thumbKey = "liked",
                onClick = {
                    if (model.liked.isNotEmpty()) model.playList(model.liked, 0)
                    else model.showToast("No liked songs yet — tap ♡ on any track")
                },
            )
        }
        model.playlists.filter { !it.isLiked }.forEach { pl ->
            item(key = "pl:" + pl.id) {
                ListRow(
                    title = pl.title,
                    subtitle = listOfNotNull("Playlist", pl.description?.takeIf { it.isNotBlank() }).joinToString(" • "),
                    thumbKey = "pl:" + pl.id,
                    onClick = { model.playPlaylist(pl) },
                )
            }
        }
        item {
            ListRow(
                title = "Downloads",
                subtitle = "${model.downloads.size} offline files",
                thumbKey = "downloads",
                onClick = onOpenDownloads,
            )
        }
        if (model.recent.isNotEmpty()) {
            item {
                Spacer(Modifier.height(8.dp))
                Text("Recently played", fontSize = 20.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
            }
            items(model.recent.distinctBy { it.id }, key = { "r:" + it.id }) { track ->
                SearchRow(model, track) { model.playTrack(track, model.recent) }
            }
        } else {
            item {
                Text("Play something and it will show up here.", color = Tokens.TextMuted, fontSize = 13.sp)
            }
        }
    }
}

@Composable
fun DownloadsScreen(model: AppModel) {
    val cur = model.current
    LazyColumn(
        Modifier.fillMaxSize().padding(horizontal = Tokens.PagePad),
        contentPadding = PaddingValues(vertical = 20.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        item {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Downloads", fontSize = 28.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
                Spacer(Modifier.weight(1f))
                if (cur != null) {
                    TextButton(onClick = { model.downloadTrack(cur) }) {
                        Text("Download current (${model.coreSettings.downloadFormat.uppercase()})", color = Tokens.Primary)
                    }
                }
            }
        }
        if (model.downloads.isEmpty()) {
            item {
                Text(
                    "No downloads yet. Play a track and use “Download current” to save it offline.",
                    color = Tokens.TextSecondary, fontSize = 14.sp,
                )
            }
        }
        items(model.downloads, key = { it.trackId + it.updatedAtKey() }) { job ->
            DownloadRow(job)
        }
    }
}

private fun DownloadUi.updatedAtKey(): String = "$path:$status"

@Composable
fun DownloadRow(job: DownloadUi) {
    val failed = job.status == "failed"
    val running = job.status == "running" || job.status == "queued"
    val track = job.trackId
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(R(16.dp))).background(Tokens.Container)
            .padding(16.dp),
    ) {
        Text(track, color = Tokens.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Medium)
        Text(
            buildString {
                append(job.format.uppercase())
                if (job.bitrate != null) append(" • ${job.bitrate} kbps")
                append(" • ${job.status.replaceFirstChar { it.uppercase() }}")
                if (job.size > 0) append(" • ${"%.1f".format(job.size / 1_048_576.0)} MB")
                if (!job.error.isNullOrBlank()) append(" (${job.error})")
            },
            color = if (failed) Tokens.Negative else Tokens.TextSecondary, fontSize = 13.sp,
        )
        if (job.path.isNotBlank()) {
            Text(job.path, color = Tokens.TextMuted, fontSize = 11.5.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (running) {
            Spacer(Modifier.height(10.dp))
            LinearProgressIndicator(
                modifier = Modifier.fillMaxWidth().height(6.dp).clip(RoundedCornerShape(3.dp)),
                color = MaterialTheme.colorScheme.primary,
                trackColor = Tokens.Low,
            )
        }
    }
}

@Composable
fun ListRow(
    title: String,
    subtitle: String,
    thumbKey: String = title,
    art: String? = null,
    onClick: () -> Unit = {},
) {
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
        ArtworkThumb(art, thumbKey, 48.dp, label = title.take(1))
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
    model: AppModel,
    accent: Color,
    showLyrics: Boolean,
    wavy: Boolean,
    showKnob: Boolean,
    spin: Boolean,
    onToggleLyrics: () -> Unit,
    onPresets: () -> Unit,
    onQueue: () -> Unit,
    onClose: () -> Unit,
) {
    val track = model.current
    var lyricsGrabbed by remember(track?.id) { mutableStateOf(false) }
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
                    Text("Preset: ${model.preset.label}", color = Tokens.TextSecondary)
                }
            }
            Spacer(Modifier.height(24.dp))
            if (track == null) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.Center, horizontalAlignment = Alignment.CenterHorizontally) {
                    Text("Nothing playing", fontSize = 24.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary)
                    Spacer(Modifier.height(6.dp))
                    Text("Pick a song from Home, Search or Library.", color = Tokens.TextSecondary, fontSize = 14.sp)
                }
            } else if (showLyrics) {
                LyricsPane(model, track, lyricsGrabbed) { lyricsGrabbed = it }
            } else {
                val dur = if (model.durationMs > 0) model.durationMs else track.durationMs
                val position = if (dur > 0) (model.positionMs.toFloat() / dur).coerceIn(0f, 1f) else 0f
                if (spin) {
                    VinylDisc(
                        playing = model.playing,
                        size = 340.dp,
                        base = model.palette?.second ?: fallbackPalette(track.id).second,
                        label = track.title,
                        art = track.art,
                    )
                } else {
                    ArtworkBox(track, 340.dp, accent)
                }
                Spacer(Modifier.height(28.dp))
                Text(track.title, fontSize = 28.sp, fontWeight = FontWeight.Bold, color = Tokens.TextPrimary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(
                    listOfNotNull(track.artist, track.album).joinToString(" • "),
                    fontSize = 16.sp, color = Tokens.TextSecondary, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                Spacer(Modifier.height(8.dp))
                Column(Modifier.width(560.dp)) {
                    Scrubber(
                        progress = position,
                        onScrub = { frac -> if (dur > 0) model.seekTo((frac * dur).toLong()) },
                        wavy = wavy,
                        showKnob = showKnob,
                    )
                    Row(Modifier.fillMaxWidth()) {
                        Text(fmtTime(model.positionMs), color = Tokens.TextMuted, fontSize = 12.sp)
                        Spacer(Modifier.weight(1f))
                        Text(fmtTime(dur), color = Tokens.TextMuted, fontSize = 12.sp)
                    }
                }
                Spacer(Modifier.height(16.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(20.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        "⇄", color = if (model.shuffle) Tokens.Primary else Tokens.TextSecondary, fontSize = 20.sp,
                        modifier = Modifier.clickable { model.applyShuffle(!model.shuffle) }.padding(6.dp),
                    )
                    Text("⏮", color = Tokens.TextSecondary, fontSize = 24.sp, modifier = Modifier.clickable { model.previous() }.padding(8.dp))
                    Box(
                        Modifier.size(72.dp).clip(CircleShape)
                            .background(Color.White).clickable { model.togglePlay() },
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(if (model.playing) "❚❚" else "▶", color = Color.Black, fontSize = 26.sp)
                    }
                    Text("⏭", color = Tokens.TextSecondary, fontSize = 24.sp, modifier = Modifier.clickable { model.next() }.padding(8.dp))
                    val repeatLabel = when (model.repeat) {
                        "all" -> "↻"
                        "one" -> "↻1"
                        else -> "↻"
                    }
                    Text(
                        repeatLabel,
                        color = if (model.repeat == "off") Tokens.TextSecondary else Tokens.Primary,
                        fontSize = 20.sp,
                        modifier = Modifier.clickable { model.cycleRepeat() }.padding(6.dp),
                    )
                }
            }
        }
    }
}

@Composable
private fun androidx.compose.foundation.layout.ColumnScope.LyricsPane(
    model: AppModel,
    track: Track,
    grabbed: Boolean,
    onGrab: (Boolean) -> Unit,
) {
    val listState = rememberLazyListState()
    val lines = model.lyrics
    val timed = lines.any { it.startMs != null }
    val activeIndex = if (timed && lines.isNotEmpty()) {
        lines.indexOfLast { (it.startMs ?: 0L) <= model.positionMs }.coerceAtLeast(0)
    } else -1
    LaunchedEffect(activeIndex, grabbed, lines) {
        if (!grabbed && activeIndex >= 0 && activeIndex < lines.size) {
            runCatching { listState.animateScrollToItem(activeIndex) }
        }
    }
    Column(Modifier.width(640.dp).weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
        when (model.lyricsState) {
            "loading" -> Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
                Text("Loading lyrics…", color = Tokens.TextMuted, fontSize = 15.sp)
            }
            "missing" -> Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    Text("No lyrics found for this track", color = Tokens.TextSecondary, fontSize = 16.sp)
                    Spacer(Modifier.height(8.dp))
                    TextButton(onClick = { model.retryLyrics() }) { Text("Retry", color = Tokens.Primary) }
                }
            }
            "instrumental" -> Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
                Text("Instrumental track", color = Tokens.TextSecondary, fontSize = 16.sp)
            }
            "error" -> Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    Text("Lyrics lookup failed", color = Tokens.Negative, fontSize = 16.sp)
                    Spacer(Modifier.height(8.dp))
                    TextButton(onClick = { model.retryLyrics() }) { Text("Retry", color = Tokens.Primary) }
                }
            }
            "ok" -> LazyColumn(
                state = listState,
                modifier = Modifier.weight(1f).fillMaxWidth()
                    .pointerInput(track.id) {
                        awaitPointerEventScope {
                            while (true) {
                                val ev = awaitPointerEvent(PointerEventPass.Initial)
                                if (ev.changes.any { it.changedToDown() }) onGrab(true)
                            }
                        }
                    },
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center,
            ) {
                itemsIndexed(lines) { index, line ->
                    val active = index == activeIndex
                    val sizeFactor by animateFloatAsState(
                        if (active) 1.3f else 1f, Motion.emphasized(), label = "lyricSize",
                    )
                    Text(
                        line.text.ifBlank { "♪" },
                        color = if (active) Tokens.TextPrimary else Tokens.TextMuted,
                        fontSize = (20f * sizeFactor).sp,
                        fontWeight = if (active) FontWeight.Bold else FontWeight.Normal,
                        modifier = Modifier.padding(vertical = 6.dp),
                    )
                }
            }
            else -> Spacer(Modifier.weight(1f))
        }
        Spacer(Modifier.height(8.dp))
        if (grabbed) {
            Text(
                "Auto-scroll paused — tap to resume",
                color = Tokens.Primary, fontSize = 12.sp,
                modifier = Modifier.clickable { onGrab(false) }.padding(6.dp),
            )
        } else if (model.lyricsState == "ok") {
            Text(
                model.lyricsSource?.let { "Lyrics via $it" } ?: "Lyrics",
                color = Tokens.TextMuted, fontSize = 12.sp,
            )
        }
    }
}

// -------------------------------------------------------------- queue drawer

@Composable
fun QueueDrawer(
    model: AppModel,
    visible: Boolean,
    onDismiss: () -> Unit,
) {
    val density = LocalDensity.current
    val rowHeightPx = with(density) { 64.dp.toPx() }
    val local = remember { mutableStateListOf<QueueUi>() }
    LaunchedEffect(model.queue.toList()) {
        local.clear()
        local.addAll(model.queue)
    }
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
                    Text(
                        if (model.shuffle) "Shuffle on" else "",
                        color = Tokens.Primary, fontSize = 12.sp,
                    )
                    Spacer(Modifier.width(8.dp))
                    Text("✕", color = Tokens.TextSecondary, fontSize = 16.sp,
                        modifier = Modifier.clickable { onDismiss() }.padding(8.dp))
                }
                Spacer(Modifier.height(6.dp))
                Text(
                    "Long-press a row and drag to reorder · ${local.size} tracks",
                    color = Tokens.TextMuted, fontSize = 12.5.sp,
                )
                Spacer(Modifier.height(12.dp))
                if (local.isEmpty()) {
                    Text("Queue is empty — play something first.", color = Tokens.TextSecondary, fontSize = 14.sp)
                }
                LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    itemsIndexed(local.toList(), key = { _, t -> t.id }) { index, item ->
                        val isDragging = draggingId == item.id
                        val isCurrent = item.id == model.currentId
                        Row(
                            Modifier.fillMaxWidth().height(60.dp)
                                .graphicsLayer {
                                    translationY = if (isDragging) dragOffsetPx else 0f
                                    shadowElevation = if (isDragging) 12f else 0f
                                }
                                .clip(RoundedCornerShape(R(12.dp)))
                                .background(if (isCurrent) Tokens.Container else Color.Transparent)
                                .pointerInput(item.id, local.size) {
                                    detectDragGesturesAfterLongPress(
                                        onDragStart = {
                                            draggingId = item.id
                                            dragOffsetPx = 0f
                                        },
                                        onDragEnd = {
                                            draggingId = null
                                            dragOffsetPx = 0f
                                            if (local.isNotEmpty()) model.reorderQueue(local.toList())
                                        },
                                        onDragCancel = { draggingId = null; dragOffsetPx = 0f },
                                    ) { change, drag ->
                                        change.consume()
                                        if (draggingId == null) {
                                            draggingId = item.id
                                            dragOffsetPx = 0f
                                        }
                                        if (draggingId == item.id) {
                                            dragOffsetPx += drag.y
                                            val steps = (dragOffsetPx / rowHeightPx).roundToInt()
                                            val from = local.indexOfFirst { it.id == item.id }
                                            val target = (from + steps).coerceIn(0, local.lastIndex)
                                            if (from >= 0 && target != from) {
                                                val moved = local.removeAt(from)
                                                local.add(target, moved)
                                                dragOffsetPx -= steps * rowHeightPx
                                            }
                                        }
                                    }
                                }
                                .clickable {
                                    val idx = local.indexOfFirst { it.id == item.id }
                                    if (idx >= 0) model.playQueueIndex(idx)
                                }
                                .padding(horizontal = 12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            ArtworkThumb(artUrlFor(item.id, null), item.id, 40.dp, label = item.title.take(1))
                            Spacer(Modifier.width(12.dp))
                            Column(Modifier.weight(1f)) {
                                Text(
                                    item.title,
                                    color = if (isCurrent) Tokens.Primary else Tokens.TextPrimary,
                                    fontSize = 15.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis,
                                )
                                Text(item.artist, color = Tokens.TextSecondary, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                            Text(item.duration, color = Tokens.TextMuted, fontSize = 13.sp)
                            Spacer(Modifier.width(6.dp))
                            Text("≡", color = Tokens.TextMuted, fontSize = 18.sp)
                        }
                    }
                }
            }
        }
    }
}

// --------------------------------------------------------------- miniplayer

@Composable
fun MiniPlayer(
    model: AppModel,
    showVisualizer: Boolean,
    onExpand: () -> Unit,
    onPresets: () -> Unit,
    onQueue: () -> Unit,
) {
    val track = model.current
    val dur = if (model.durationMs > 0) model.durationMs else (track?.durationMs ?: 0L)
    val progress = if (dur > 0) (model.positionMs.toFloat() / dur).coerceIn(0f, 1f) else 0f
    Column(Modifier.fillMaxWidth().background(Tokens.Low.copy(alpha = 0.94f))) {
        HorizontalDivider(color = Tokens.OutlineVariant.copy(alpha = 0.6f))
        Box(Modifier.fillMaxWidth().height(3.dp).background(Tokens.Highest)) {
            Box(Modifier.fillMaxHeight().fillMaxWidth(progress).background(Tokens.Primary))
        }
        Row(
            Modifier.fillMaxWidth().height(Tokens.MiniPlayerHeight).padding(horizontal = Tokens.PagePad),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (track == null) {
                Box(Modifier.size(56.dp).clip(RoundedCornerShape(R(Tokens.CardRadius))).background(Tokens.Highest))
                Spacer(Modifier.width(14.dp))
                Column(Modifier.weight(1f)) {
                    Text("Nothing playing", color = Tokens.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
                    Text("Pick a song to start", color = Tokens.TextMuted, fontSize = 13.sp)
                }
            } else {
                Box(Modifier.clickable { onExpand() }) { ArtworkBox(track, 56.dp) }
                Spacer(Modifier.width(14.dp))
                Column(Modifier.weight(1f).clickable { onExpand() }) {
                    Text(track.title, color = Tokens.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(track.artist, color = Tokens.TextSecondary, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            if (showVisualizer) {
                VisualizerBars(model.playing)
                Spacer(Modifier.width(14.dp))
            }
            if (track != null) {
                val liked = track.id in model.likedIds
                Text(
                    if (liked) "♥" else "♡",
                    color = if (liked) Tokens.Primary else Tokens.TextSecondary, fontSize = 18.sp,
                    modifier = Modifier.clickable { model.toggleLike(track) }.padding(8.dp),
                )
                Text(
                    "↓",
                    color = Tokens.TextSecondary, fontSize = 18.sp,
                    modifier = Modifier.clickable { model.downloadTrack(track) }.padding(8.dp),
                )
            }
            TextButton(onClick = onPresets) { Text("Presets", color = Tokens.TextSecondary, fontSize = 13.sp) }
            TextButton(onClick = onQueue) { Text("Queue", color = Tokens.TextSecondary, fontSize = 13.sp) }
            Slider(
                value = model.volume,
                onValueChange = { model.changeVolume(it) },
                modifier = Modifier.width(96.dp),
                valueRange = 0f..1f,
            )
            Spacer(Modifier.width(8.dp))
            Text(
                "⏮", color = Tokens.TextSecondary, fontSize = 20.sp,
                modifier = Modifier.clickable(enabled = track != null) { model.previous() }.padding(8.dp),
            )
            Box(
                Modifier.size(48.dp).clip(CircleShape).background(Color.White)
                    .clickable(enabled = track != null) { model.togglePlay() },
                contentAlignment = Alignment.Center,
            ) {
                Text(if (model.playing) "❚❚" else "▶", color = Color.Black, fontSize = 18.sp)
            }
            Text(
                "⏭", color = Tokens.TextSecondary, fontSize = 20.sp,
                modifier = Modifier.clickable(enabled = track != null) { model.next() }.padding(8.dp),
            )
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
                    "Applied live in the Core audio engine — speed/pitch via resampler, reverb/echo/distortion in the DSP chain.",
                    color = Tokens.TextMuted, fontSize = 12.sp,
                )
            }
        }
    }
}

// -------------------------------------------------------------------- main

fun main() = application {
    val windowState = rememberWindowState(width = 1280.dp, height = 800.dp)
    val model = remember { AppModel() }
    Window(
        onCloseRequest = {
            model.shutdown()
            exitApplication()
        },
        title = "infi-G",
        state = windowState,
        undecorated = true,
    ) {
        LaunchedEffect(Unit) {
            window.minimumSize = java.awt.Dimension(800, 540)
        }
        App(model = model, awtWindow = window, onClose = { model.shutdown(); exitApplication() })
    }
}

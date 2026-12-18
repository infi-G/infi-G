// infi-G desktop shell — Riff v44.1.1 layout (titlebar, top nav, expanded
// sidebar, content view, lyrics panel, playbar) over the Rust Core (#32 C-ABI).
// UI state lives in AppModel; shell-only preferences persist in ui-settings.json.

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.application
import androidx.compose.ui.window.rememberWindowState
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import java.awt.Toolkit
import java.awt.datatransfer.StringSelection
import javax.swing.SwingUtilities
import kotlin.math.roundToInt

// -------------------------------------------------------------------- presets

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
    "Green" -> Color(0xFF1DB954)
    "Blue" -> Color(0xFF539DF5)
    "Pink" -> Color(0xFFF48FB1)
    "Red" -> Color(0xFFEF5350)
    "Orange" -> Color(0xFFFF8A3D)
    "Yellow" -> Color(0xFFFFCC00)
    "Teal" -> Color(0xFF26A69A)
    "Purple" -> Color(0xFFB388FF)
    "White" -> Color(0xFFE2E2E9)
    else -> Color(0xFFA49FE0) // Lavender, Riff default primary
}

// ------------------------------------------------------------------------ app

@Composable
fun App(model: AppModel, awtWindow: java.awt.Frame, onClose: () -> Unit) {
    LaunchedEffect(Unit) { model.start() }
    DisposableEffect(Unit) { onDispose { model.shutdown() } }

    val settings = remember { UiSettings() }
    val mesh = remember { MeshState() }
    var restored by remember { mutableStateOf(false) }
    var query by remember { mutableStateOf("") }
    var rightPanelOpen by remember { mutableStateOf(true) }
    var showPresets by remember { mutableStateOf(false) }
    var showMeshConfig by remember { mutableStateOf(false) }
    var showNewPlaylist by remember { mutableStateOf(false) }
    var showLyricsEditor by remember { mutableStateOf(false) }
    var showSyncLyrics by remember { mutableStateOf(false) }
    var showAudio by remember { mutableStateOf(false) }
    var bootDone by remember { mutableStateOf(false) }

    // Restore shell-only settings; Core owns library, queue, lyrics and playback.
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

    LaunchedEffect(restored, model.coreReady) {
        if (restored && model.coreReady) pushAudioSettings(model, settings)
    }

    // Riff 0.8.2 boot skeleton: shown until Core and the first Home feed are
    // ready, then fades out over 160ms (never more than 4s).
    LaunchedEffect(restored, model.coreReady, model.homeLoadedOnce, model.coreError) {
        if (!restored) return@LaunchedEffect
        if (model.coreError != null) { bootDone = true; return@LaunchedEffect }
        if (model.coreReady && model.homeLoadedOnce) {
            delay(60)
            bootDone = true
        }
    }
    LaunchedEffect(Unit) {
        delay(12000)
        bootDone = true
    }

    // Persist shell-only settings + volume + search history (debounced).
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

    // Search box drives Core search; debounce typing without touching blank state.
    LaunchedEffect(query) {
        if (query.isBlank()) {
            if (model.searchResults != null || model.searchLoading || model.searchError != null) model.search("")
            return@LaunchedEffect
        }
        delay(450)
        model.search(query)
    }

    // Core settings that map to Riff options stay in sync with ui-settings.
    LaunchedEffect(model.coreSettings) {
        if (restored) {
            settings.onlineLyrics = model.coreSettings.onlineLyrics
            settings.songQuality = when (model.coreSettings.audioQuality.lowercase()) {
                "low" -> "Low"; "medium" -> "Medium"; "max" -> "Max"; else -> "High"
            }
        }
    }

    val accent = accentFor(settings.accentName)
    val animatedAccent by animateColorAsState(accent, Motion.emphasized(), label = "accent")
    val cur = model.current
    val pal = model.palette ?: cur?.let { fallbackPalette(it.id) } ?: (Tokens.Primary to Tokens.PrimaryContainer)
    val meshColors = listOf(pal.first, pal.second, animatedAccent, Tokens.PrimaryContainer)

    val shareCurrent: () -> Unit = {
        val t = model.current
        if (t == null) model.showToast("Nothing playing")
        else {
            val link = if (t.id.startsWith("yt:")) "https://music.youtube.com/watch?v=${t.id.removePrefix("yt:")}" else t.id
            runCatching { Toolkit.getDefaultToolkit().systemClipboard.setContents(StringSelection(link), null) }
            model.showToast("Link copied to clipboard")
        }
    }

    MaterialTheme(
        colorScheme = darkColorScheme(
            primary = animatedAccent,
            onPrimary = Tokens.OnPrimary,
            background = Tokens.BgSolid,
            surface = Tokens.Low,
            onBackground = Tokens.OnSurface,
            onSurface = Tokens.OnSurface,
        ),
        typography = interTypography(),
    ) {
        ScaleProvider(
            uiScale = settings.uiScale,
            fontScale = settings.fontScale,
            radiusScale = settings.radiusScale,
        ) {
            CompositionLocalProvider(
                LocalRiffSettings provides settings,
                LocalRiffTrackMenu provides { t -> trackMenuItems(model, t) },
            ) {
                Box(Modifier.fillMaxSize().background(Tokens.BgSolid)) {
                    MeshBackground(mesh, meshColors, settings.performanceMode || !mesh.enabled, Modifier.fillMaxSize())
                    Box(Modifier.fillMaxSize().background(Tokens.BgSolid.copy(alpha = 0.93f)))

                    // ---- app frame above the playbar
                    Row(Modifier.fillMaxSize().padding(bottom = 96.dp)) {
                        RiffSidebar(
                            model = model,
                            onDiscover = { model.resetTo("discover") },
                            onOpenSettings = { model.openSettings() },
                            onOpenPresets = { showPresets = true },
                            onNewPlaylist = { showNewPlaylist = true },
                            onOpenPlaylist = { p ->
                                if (p.source == "liked") model.resetTo("favorites") else model.openSavedPlaylist(p)
                            },
                        )
                        Column(Modifier.weight(1f).fillMaxHeight()) {
                            if (!settings.hideTitlebar) {
                                RiffTitleBar(
                                    awtWindow = awtWindow,
                                    onClose = onClose,
                                    onMiniPlayer = {
                                        rightPanelOpen = !rightPanelOpen
                                        if (!rightPanelOpen) model.showToast("Mini player toggled")
                                    },
                                )
                            } else {
                                Box(Modifier.fillMaxWidth().height(40.dp).windowDrag(awtWindow))
                            }
                            RiffTopNav(
                                model = model,
                                settings = settings,
                                query = query,
                                onQueryChange = { query = it },
                                onOpenSettings = { model.openSettings() },
                            )
                            Box(Modifier.weight(1f).fillMaxWidth().padding(end = 8.dp)) {
                                Row(
                                    Modifier
                                        .fillMaxSize()
                                        .clip(androidx.compose.foundation.shape.RoundedCornerShape(28.dp))
                                        .background(Tokens.BgSolid),
                                ) {
                                    Box(
                                        Modifier
                                            .weight(1f)
                                            .fillMaxHeight()
                                            .padding(start = 22.dp, end = 16.dp, top = 18.dp, bottom = 16.dp),
                                    ) {
                                        val viewKey: Any = when (model.view) {
                                            "album" -> "album:" + (model.albumDetail?.browseId ?: "")
                                            "artist" -> "artist:" + (model.artistDetail?.browseId ?: "")
                                            "playlist-detail" -> "playlist-detail:" + (model.openPlaylist?.id ?: "")
                                            else -> model.view
                                        }
                                        // Riff switchView: the new view plays m3ContainerOpen (400 ms).
                                        RiffViewEnter(viewKey) {
                                            when (model.view) {
                                                "discover" -> RiffDiscoverView(model, settings, query) {
                                                    model.openSettings("integrations")
                                                }
                                                "favorites" -> RiffFavoritesView(model)
                                                "albums" -> RiffAlbumsView(model)
                                                "local" -> RiffLocalView(model)
                                                "history" -> RiffHistoryView(model)
                                                "queue" -> RiffQueueView(model)
                                                "playlist-detail" -> RiffSavedPlaylistView(model)
                                                "playlist" -> RiffRemotePlaylistView(model)
                                                "album" -> RiffAlbumView(model)
                                                "artist" -> RiffArtistView(model)
                                                else -> RiffDiscoverView(model, settings, query) {
                                                    model.openSettings("integrations")
                                                }
                                            }
                                        }
                                    }
                                    if (rightPanelOpen) {
                                        Box(Modifier.padding(top = 2.dp, bottom = 58.dp)) {
                                            RiffRightPanel(
                                                model = model,
                                                width = 340.dp,
                                                onClose = { rightPanelOpen = false },
                                                onEditLyrics = {
                                                    if (model.current == null) model.showToast("Nothing playing") else showLyricsEditor = true
                                                },
                                                onSyncLyrics = {
                                                    if (model.current == null) model.showToast("Nothing playing") else showSyncLyrics = true
                                                },
                                                onKaraoke = { model.openKaraoke() },
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // ---- playbar
                    Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth()) {
                        RiffPlaybar(
                            model = model,
                            settings = settings,
                            queueOpen = model.view == "queue",
                            lyricsOpen = rightPanelOpen,
                            onToggleQueue = {
                                if (model.view == "queue") model.goBack() else model.navigate("queue")
                            },
                            onToggleLyrics = { rightPanelOpen = !rightPanelOpen },
                            onOpenSettings = { showAudio = true },
                            onEditTrack = {
                                if (model.current == null) model.showToast("Nothing playing")
                                else model.showToast("Track metadata editing is not available in Core yet")
                            },
                            onShare = shareCurrent,
                        )
                    }

                    // ---- overlays
                    RiffLoadingOverlay(false)
                    RiffSettingsOverlay(
                        visible = model.settingsOpen,
                        model = model,
                        settings = settings,
                        mesh = mesh,
                        category = model.settingsCategory,
                        onCategory = { model.settingsCategory = it },
                        onClose = { model.closeSettings() },
                        onAccent = { model.showToast("Accent: $it") },
                        onConfigureMesh = { showMeshConfig = true },
                    )
                    RiffTvKaraoke(model, settings, model.karaokeOpen) { model.closeKaraoke() }
                    RiffToastHost(model.toast)
                    RiffPresetDialog(model, showPresets) { showPresets = false }
                    RiffAudioDialog(model, settings, showAudio) { showAudio = false }
                    RiffCustomLyricsDialog(model, showLyricsEditor) { showLyricsEditor = false }
                    RiffSyncLyricsDialog(model, showSyncLyrics) { showSyncLyrics = false }
                    RiffLayoutCustomizerDialog(model, settings, model.showLayoutCustomizer) { model.showLayoutCustomizer = false }
                    RiffYoutubeSignInDialog(model, model.showYoutubeSignIn) { model.showYoutubeSignIn = false }
                    RiffAddToPlaylistDialog(model)
                    RiffShortcutsDialog(false) {}
                    RiffNewPlaylistDialog(showNewPlaylist, { showNewPlaylist = false }) { title, desc ->
                        model.createPlaylist(title, desc, openAfter = true)
                        showNewPlaylist = false
                    }
                    if (showMeshConfig) {
                        MeshCustomizerSheet(
                            visible = true,
                            state = mesh,
                            colors = meshColors,
                            onDismiss = { showMeshConfig = false },
                        )
                    }
                    AnimatedVisibility(
                        visible = !bootDone,
                        enter = EnterTransition.None,
                        exit = fadeOut(tween(160)),
                    ) {
                        RiffBootSkeleton()
                    }
                }
            }
        }
    }
}

@Composable
private fun RiffNewPlaylistDialog(
    visible: Boolean,
    onDismiss: () -> Unit,
    onCreate: (String, String?) -> Unit,
) {
    var title by remember(visible) { mutableStateOf("") }
    var desc by remember(visible) { mutableStateOf("") }
    RiffDialog(visible, "New playlist", onDismiss) {
        RiffTextField(title, { title = it }, "Playlist name", Modifier.fillMaxWidth())
        Spacer(Modifier.height(10.dp))
        RiffTextField(desc, { desc = it }, "Description (optional)", Modifier.fillMaxWidth())
        Spacer(Modifier.height(16.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            RiffPrimaryButton("Create", onClick = {
                if (title.isBlank()) {
                    // default name handled by Core/AppModel
                }
                onCreate(title.trim().ifBlank { "New Playlist" }, desc.trim().takeIf { it.isNotBlank() })
            })
            RiffOutlineButton("Cancel", onClick = onDismiss)
        }
    }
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

// ----------------------------------------------------------------------- main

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
        onKeyEvent = { e ->
            if (e.type == KeyEventType.KeyDown) {
                if (e.key == Key.Escape && model.karaokeOpen) {
                    model.closeKaraoke()
                    true
                } else if (e.key == Key.Escape && model.settingsOpen) {
                    model.closeSettings()
                    true
                } else if (e.isCtrlPressed) {
                    when (e.key) {
                        Key.Comma -> { model.openSettings(); true }
                        Key.Q -> { if (model.view == "queue") model.goBack() else model.navigate("queue"); true }
                        Key.DirectionLeft -> { model.previous(); true }
                        Key.DirectionRight -> { model.next(); true }
                        Key.DirectionUp -> { model.changeVolume((model.volume + 0.05f).coerceAtMost(1f)); true }
                        Key.DirectionDown -> { model.changeVolume((model.volume - 0.05f).coerceAtLeast(0f)); true }
                        else -> false
                    }
                } else false
            } else false
        },
    ) {
        LaunchedEffect(Unit) {
            window.minimumSize = java.awt.Dimension(1024, 640)
        }
        App(model = model, awtWindow = window, onClose = { model.shutdown(); exitApplication() })
    }
}

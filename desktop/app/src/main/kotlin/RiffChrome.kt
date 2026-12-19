// Riff chrome — titlebar, top navigation, expanded sidebar, right lyrics
// panel, playbar, toast, dialogs and overlays, transcribed from Riff v44.1.1.

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt

// ------------------------------------------------------------------ titlebar

@Composable
fun RiffTitleBar(awtWindow: java.awt.Frame, onClose: () -> Unit, onMiniPlayer: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .height(40.dp)
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.End,
    ) {
        Spacer(Modifier.weight(1f).height(32.dp).pointerInput(awtWindow) {
            detectDragGestures { change, dragAmount ->
                change.consume()
                val loc = awtWindow.location
                awtWindow.location = java.awt.Point(
                    loc.x + dragAmount.x.roundToInt(),
                    loc.y + dragAmount.y.roundToInt(),
                )
            }
        })
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            RiffIconButton(RiffIcons.pip, onClick = onMiniPlayer, size = 30.dp, iconSize = 14.dp, tint = Tokens.OnSurfaceVariant)
            RiffIconButton(RiffIcons.minus, onClick = { awtWindow.setState(java.awt.Frame.ICONIFIED) }, size = 30.dp, iconSize = 14.dp, tint = Tokens.OnSurfaceVariant)
            RiffIconButton(
                RiffIcons.square,
                onClick = {
                    awtWindow.extendedState =
                        if (awtWindow.extendedState and java.awt.Frame.MAXIMIZED_BOTH == java.awt.Frame.MAXIMIZED_BOTH)
                            java.awt.Frame.NORMAL
                        else java.awt.Frame.MAXIMIZED_BOTH
                },
                size = 30.dp, iconSize = 14.dp, tint = Tokens.OnSurfaceVariant,
            )
            RiffIconButton(RiffIcons.x, onClick = onClose, size = 30.dp, iconSize = 14.dp, tint = Tokens.OnSurfaceVariant)
        }
    }
}

// -------------------------------------------------------------------- top nav

@Composable
fun RiffTopNav(
    model: AppModel,
    settings: UiSettings,
    query: String,
    onQueryChange: (String) -> Unit,
    onOpenSettings: () -> Unit,
) {
    val position = settings.searchbarPosition
    var platform by remember { mutableStateOf(if (settings.searchEngine == "YouTube") "YouTube" else "YouTube Music") }
    val showYt = settings.flag("showYoutube", false)
    val compact = settings.flag("compactEngine", false)
    val hideEngine = settings.flag("hideEngine", false)

    @Composable
    fun SearchSlot() {
        RiffSearchBox(
            value = query,
            onValueChange = onQueryChange,
            placeholder = "Search tracks, artists, or albums...",
            modifier = Modifier.width(382.dp),
            fontSize = 16,
            showClear = true,
        )
    }

    @Composable
    fun PlatformPill() {
        val options = buildList {
            if (showYt) add("YouTube")
            add("YouTube Music")
        }
        Row(
            Modifier
                .height(36.dp)
                .clip(RoundedCornerShape(percent = 50))
                .background(Tokens.Container)
                .padding(4.dp),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            options.forEach { name ->
                val active = name == platform
                val src = remember(name) { MutableInteractionSource() }
                val hovered by src.collectIsHoveredAsState()
                Row(
                    Modifier
                        .height(28.dp)
                        .clip(RoundedCornerShape(percent = 50))
                        .background(
                            when {
                                active -> Tokens.SecondaryContainer
                                hovered -> Tokens.OnSurface.copy(alpha = 0.07f)
                                else -> Color.Transparent
                            },
                        )
                        .hoverable(src)
                        .clickable(interactionSource = src, indication = null) {
                            platform = name
                            settings.searchEngine = name
                        }
                        .padding(horizontal = if (compact) 10.dp else 16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.Center,
                ) {
                    val icon = when (name) {
                        "YouTube" -> RiffIcons.yt
                        "SoundCloud" -> RiffIcons.soundcloud
                        else -> RiffIcons.ytm
                    }
                    Icon(
                        icon, name, Modifier.size(16.dp),
                        tint = if (active) Tokens.OnSecondaryContainer else Tokens.OnSurfaceVariant,
                    )
                    if (!compact) {
                        Spacer(Modifier.width(8.dp))
                        Text(
                            name, color = if (active) Tokens.OnSecondaryContainer else Tokens.OnSurfaceVariant,
                            fontSize = 12.sp, fontWeight = if (active) FontWeight.Bold else FontWeight.Medium, maxLines = 1,
                        )
                    }
                }
            }
        }
    }

    Row(
        Modifier.fillMaxWidth().height(64.dp).padding(horizontal = 24.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        when (position) {
            "Left" -> {
                SearchSlot()
                Spacer(Modifier.weight(1f))
                if (!hideEngine) PlatformPill()
            }
            "Right" -> {
                Spacer(Modifier.weight(1f))
                SearchSlot()
                if (!hideEngine) { Spacer(Modifier.width(16.dp)); PlatformPill() }
            }
            else -> {
                Spacer(Modifier.width(130.dp))
                SearchSlot()
                Spacer(Modifier.weight(1f))
                if (!hideEngine) PlatformPill()
            }
        }
    }
}

// -------------------------------------------------------------------- sidebar

private val BannerBrush = Brush.linearGradient(
    listOf(Color(0xFF6336B5), Color(0xFF834DF2), Color(0xFF9E6BFF), Color(0xFF492E7D)),
)

@Composable
private fun SidebarBanner(onDiscover: () -> Unit, onRadio: () -> Unit) {
    val src = remember { MutableInteractionSource() }
    Row(
        Modifier
            .fillMaxWidth()
            .height(96.dp)
            .clip(RoundedCornerShape(20.dp))
            .background(BannerBrush)
            .hoverable(src)
            .clickable(interactionSource = src, indication = null, onClick = onDiscover)
            .padding(horizontal = 18.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        RiffHomeAppIcon(58.dp)
        Spacer(Modifier.width(14.dp))
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("Riff", color = Color.White, fontSize = 20.sp, fontWeight = FontWeight.ExtraBold, maxLines = 1)
                            val radioSrc = remember { MutableInteractionSource() }
                val radioHover by radioSrc.collectIsHoveredAsState()
                Row(
                    Modifier
                        .height(28.dp)
                        .clip(RoundedCornerShape(percent = 50))
                        .background(Color.White.copy(alpha = if (radioHover) 0.32f else 0.22f))
                        .hoverable(radioSrc)
                        .clickable(interactionSource = radioSrc, indication = null, onClick = onRadio)
                        .padding(horizontal = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Icon(RiffIcons.radio, null, Modifier.size(14.dp), tint = Color.White)
                    Text("Radio", color = Color.White, fontSize = 12.sp, fontWeight = FontWeight.SemiBold, maxLines = 1)
                }
        }
    }
}

@Composable
private fun SidebarRow(
    title: String,
    subtitle: String?,
    onClick: () -> Unit,
    active: Boolean = false,
    index: Int = 0,
    cover: @Composable () -> Unit,
) {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    // Riff .sb-lib-row: sbRowFadeIn 240ms cubic-bezier(0.2, 0, 0, 1) both,
    // from opacity 0, translateY(8px), scale(0.985); delay min(i, 12) * 20ms.
    val perf = LocalRiffSettings.current?.performanceMode == true
    val enter = remember { Animatable(if (perf) 1f else 0f) }
    LaunchedEffect(Unit) {
        if (!perf) {
            val d = minOf(index, 12) * 20
            if (d > 0) kotlinx.coroutines.delay(d.toLong())
            enter.animateTo(1f, tween(240, easing = Motion.Emphasized))
        }
    }
    Row(
        Modifier
            .graphicsLayer {
                val p = enter.value
                alpha = p
                translationY = (1f - p) * 8.dp.toPx()
                val sc = 0.985f + 0.015f * p
                scaleX = sc
                scaleY = sc
            }
            .fillMaxWidth()
            .height(76.dp)
            .clip(RoundedCornerShape(16.dp))
            .background(
                when {
                    active -> Tokens.OnSurface.copy(alpha = 0.10f)
                    hovered -> Tokens.OnSurface.copy(alpha = 0.06f)
                    else -> Color.Transparent
                },
            )
            .hoverable(src)
            .clickable(interactionSource = src, indication = null, onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        cover()
        Spacer(Modifier.width(14.dp))
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(
                title, color = Tokens.OnSurface, fontSize = 15.5.sp, fontWeight = FontWeight.Bold,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            if (subtitle != null) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    Icon(RiffIcons.pin, null, Modifier.size(11.dp), tint = Tokens.OnSurfaceVariant)
                    Text(
                        subtitle, color = Tokens.OnSurfaceVariant, fontSize = 12.5.sp,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
    }
}

@Composable
fun RiffSidebar(
    model: AppModel,
    onDiscover: () -> Unit,
    onOpenSettings: () -> Unit,
    onOpenPresets: () -> Unit,
    onNewPlaylist: () -> Unit,
    onOpenPlaylist: (PlaylistUi) -> Unit,
) {
    val settings = LocalRiffSettings.current
    var tab by remember { mutableStateOf("Playlists") }
    val showAlbums = settings?.showAlbumsTab ?: true

    Box(Modifier.width(288.dp).fillMaxHeight().background(RiffPanelBg)) {
        Column(
            Modifier.fillMaxSize().padding(start = 12.dp, end = 12.dp, top = 12.dp, bottom = 8.dp),
        ) {
            SidebarColumnContent(
                model = model,
                onRadio = { model.playRadio() },
                tab = tab,
                showAlbums = showAlbums,
                onTab = { tab = it },
                onDiscover = onDiscover,
                onOpenPresets = onOpenPresets,
                onNewPlaylist = onNewPlaylist,
                onOpenPlaylist = onOpenPlaylist,
            )
        }
        Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(100.dp))
    }
}

@Composable
private fun ColumnScope.SidebarColumnContent(
    model: AppModel,
    onRadio: () -> Unit,
    tab: String,
    showAlbums: Boolean,
    onTab: (String) -> Unit,
    onDiscover: () -> Unit,
    onOpenPresets: () -> Unit,
    onNewPlaylist: () -> Unit,
    onOpenPlaylist: (PlaylistUi) -> Unit,
) {
    SidebarBanner(onDiscover, onRadio)
    Spacer(Modifier.height(8.dp))

    val libSettings = LocalRiffSettings.current
    val navOrder = libSettings?.value("sidebarOrder", "discover,favorites,albums,local,history,queue")
        ?: "discover,favorites,albums,local,history,queue"
    val navItems = listOf(
        Triple("discover", "Home", RiffIcons.home),
        Triple("favorites", "Favorites", RiffIcons.heart),
        Triple("albums", "Albums", RiffIcons.disc),
        Triple("local", "My files", RiffIcons.folder),
        Triple("history", "History", RiffIcons.clock),
        Triple("queue", "Queue", RiffIcons.queue),
    ).sortedBy { item ->
        navOrder.split(",").map { it.trim() }.indexOf(item.first).let { if (it < 0) 99 else it }
    }
    Column(Modifier.fillMaxWidth().padding(bottom = 6.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        navItems.forEach { (id, label, icon) ->
            val active = model.view == id
            val navSrc = remember { MutableInteractionSource() }
            val navHover by navSrc.collectIsHoveredAsState()
            Row(
                Modifier.fillMaxWidth().height(36.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .background(
                        if (active) Tokens.PrimaryContainer
                        else if (navHover) Tokens.OnSurface.copy(alpha = 0.07f) else Color.Transparent,
                    )
                    .hoverable(navSrc)
                    .clickable(interactionSource = navSrc, indication = null) { model.resetTo(id) }
                    .padding(horizontal = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Icon(icon, null, Modifier.size(18.dp), tint = if (active) Tokens.Primary else Tokens.OnSurfaceVariant)
                Text(
                    label, color = if (active) Tokens.Primary else Tokens.OnSurface,
                    fontSize = 13.sp, fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium,
                )
            }
        }
    }
    Column(Modifier.weight(1f).fillMaxWidth()) {
        // .sb-horiz-tabs
        Row(
            Modifier
                .fillMaxWidth()
                .height(38.dp)
                .padding(start = 4.dp, end = 4.dp, top = 2.dp)
                .border(width = 1.dp, color = Tokens.OutlineVariant.copy(alpha = 0.55f), shape = RoundedCornerShape(0.dp))
                .padding(top = 0.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            val tabs = buildList {
                add("Playlists")
                if (showAlbums) add("Albums")
                add("Queue")
            }
            tabs.forEach { t ->
                val active = t == tab
                Box(
                    Modifier
                        .weight(1f)
                        .fillMaxHeight()
                        .clip(RoundedCornerShape(topStart = 12.dp, topEnd = 12.dp))
                        .background(if (active) Tokens.OnSurface.copy(alpha = 0.10f) else Color.Transparent)
                        .clickable(
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                        ) { onTab(t) },
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        t,
                        color = if (active) Tokens.OnSurface else Tokens.OnSurfaceVariant,
                        fontSize = 12.5.sp,
                        fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium,
                        textAlign = TextAlign.Center,
                        maxLines = 1,
                    )
                    if (active) {
                        Box(
                            Modifier
                                .align(Alignment.BottomCenter)
                                .width(32.dp)
                                .height(3.dp)
                                .clip(RoundedCornerShape(topStart = 3.dp, topEnd = 3.dp))
                                .background(Tokens.OnSurface),
                        )
                    }
                }
            }
        }

        Column(
            Modifier
                .weight(1f)
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(start = 2.dp, end = 2.dp, top = 6.dp, bottom = 14.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            when (tab) {
                "Albums" -> {
                    if (libSettings?.showMyFilesTab != false) {
                        SidebarRow(
                            title = "My files",
                            subtitle = "${model.localTracks.size} files",
                            active = model.view == "local",
                            onClick = { model.resetTo("local") },
                        ) {
                            Box(
                                Modifier.size(60.dp).clip(RoundedCornerShape(14.dp)).background(Tokens.High),
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(RiffIcons.folder, null, Modifier.size(26.dp), tint = Tokens.OnSurfaceVariant)
                            }
                        }
                    }
                    if (model.savedAlbums.isEmpty()) {
                        SidebarSectionLabel("No saved albums yet")
                    }
                    model.savedAlbums.forEachIndexed { i, a ->
                        SidebarRow(
                            index = i + 1,
                            title = a.title,
                            subtitle = a.artist ?: "Album",
                            active = model.view == "album" && model.albumDetail?.browseId == a.browseId,
                            onClick = { model.openAlbum(a.browseId) },
                        ) {
                            RiffArtwork(url = a.thumb, fallbackKey = "album:" + a.browseId, size = 60.dp, radius = 14.dp, iconSize = 24.dp)
                        }
                    }
                }
                "Queue" -> {
                    val curIdx = model.queue.indexOfFirst { it.id == model.currentId }
                    val hasNow = model.current != null
                    val upcoming = if (curIdx >= 0) model.queue.drop(curIdx + 1) else model.queue
                    if (!hasNow && upcoming.isEmpty() && model.recent.isEmpty()) {
                        SidebarSectionLabel("Queue is empty")
                    }
                    if (hasNow) {
                        SidebarSectionLabel("Now playing")
                        model.current?.let { t ->
                            SidebarRow(
                                title = t.title,
                                subtitle = t.artist,
                                active = true,
                                onClick = { model.togglePlay() },
                            ) {
                                RiffArtwork(url = t.art, fallbackKey = t.id, size = 60.dp, radius = 14.dp, iconSize = 22.dp)
                            }
                        }
                    }
                    if (upcoming.isNotEmpty()) {
                        SidebarSectionLabel("Next up")
                        val base = if (curIdx >= 0) curIdx + 1 else 0
                        upcoming.take(40).forEachIndexed { i, q ->
                            SidebarRow(
                                title = q.title,
                                subtitle = q.artist,
                                onClick = { model.playQueueIndex(base + i) },
                            ) {
                                RiffArtwork(url = q.art, fallbackKey = q.id, size = 60.dp, radius = 14.dp, iconSize = 22.dp)
                            }
                        }
                    }
                    if (model.recent.isNotEmpty()) {
                        SidebarSectionLabel("Recently played", onClick = { model.resetTo("history") })
                        model.recent.take(20).forEachIndexed { i, t ->
                            SidebarRow(
                                title = t.title,
                                subtitle = t.artist,
                                onClick = { model.playList(model.recent, i) },
                            ) {
                                RiffArtwork(url = t.art, fallbackKey = t.id, size = 60.dp, radius = 14.dp, iconSize = 22.dp)
                            }
                        }
                    }
                }
                else -> {
                    // Liked songs pinned row
                    SidebarRow(
                        title = "Liked songs",
                        subtitle = "${model.liked.size} songs",
                        active = model.view == "favorites",
                        onClick = { model.resetTo("favorites") },
                    ) {
                        Box(
                            Modifier
                                .size(60.dp)
                                .clip(RoundedCornerShape(14.dp))
                                .background(Tokens.PrimaryContainer),
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(RiffIcons.heartFilled, null, Modifier.size(26.dp), tint = Tokens.OnPrimaryContainer)
                        }
                    }
                    model.playlists.forEachIndexed { i, p ->
                        SidebarRow(
                            index = i + 1,
                            title = p.title,
                            subtitle = when (p.source) {
                                "liked" -> "Liked songs"
                                "local" -> "Local playlist"
                                else -> p.description?.takeIf { it.isNotBlank() } ?: "Playlist"
                            },
                            active = model.view == "playlist-detail" && model.openPlaylist?.id == p.id,
                            onClick = { onOpenPlaylist(p) },
                        ) {
                            RiffArtwork(
                                url = null, fallbackKey = "playlist:" + p.id + ":" + p.title,
                                size = 60.dp, radius = 14.dp, iconSize = 24.dp,
                            )
                        }
                    }
                }
            }
        }

        // .sb-bottom-icon-bar
        Row(
            Modifier
                .fillMaxWidth()
                .height(44.dp)
                .padding(top = 4.dp)
                .border(1.dp, Tokens.OutlineVariant.copy(alpha = 0.35f), RoundedCornerShape(0.dp))
                .padding(horizontal = 0.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            SidebarBottomButton(RiffIcons.gear, "Settings", modifier = Modifier.weight(1f), onClick = { model.openSettings() })
            SidebarBottomButton(RiffIcons.sliders, "Presets", modifier = Modifier.weight(1f), onClick = onOpenPresets)
            SidebarBottomButton(RiffIcons.plusList, "New playlist", modifier = Modifier.weight(1f), onClick = onNewPlaylist)
        }
    }
}

@Composable
private fun SidebarSectionLabel(text: String, onClick: (() -> Unit)? = null) {
    val base = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp)
    Text(
        text,
        color = Tokens.Outline,
        fontSize = 11.sp,
        fontWeight = FontWeight.SemiBold,
        modifier = if (onClick != null) base.clickable(
            interactionSource = remember { MutableInteractionSource() },
            indication = null,
            onClick = onClick,
        ) else base,
    )
}

@Composable
private fun SidebarBottomButton(icon: ImageVector, label: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    Box(
        modifier
            .height(40.dp)
            .clip(RoundedCornerShape(12.dp))
            .background(if (hovered) Tokens.OnSurface.copy(alpha = 0.07f) else Color.Transparent)
            .hoverable(src)
            .clickable(interactionSource = src, indication = null, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, label, Modifier.size(20.dp), tint = Tokens.OnSurfaceVariant)
    }
}

// ----------------------------------------------------------------- right panel

@Composable
fun RiffRightPanel(
    model: AppModel,
    width: Dp,
    onClose: () -> Unit,
    onEditLyrics: () -> Unit,
    onSyncLyrics: () -> Unit,
    onKaraoke: () -> Unit,
) {
    val current = model.current
    val settings = LocalRiffSettings.current
    val perf = settings?.performanceMode == true
    var modeWord by remember { mutableStateOf((settings?.value("lyricsMode", "word") ?: "word") != "line") }
    Box(
        Modifier
            .width(width)
            .fillMaxHeight()
            .clip(RoundedCornerShape(28.dp))
            .background(RiffRightBg),
    ) {
        if (current != null && settings != null) {
            val bannerUrl = bannerUrlFor(current, settings)
            if (bannerUrl != null) RiffBannerBackdrop(bannerUrl, settings, model, Modifier.matchParentSize())
        }
        if (current == null) {
            Column(
                Modifier.fillMaxSize().padding(start = 13.dp, end = 13.dp, top = 14.dp, bottom = 18.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Spacer(Modifier.weight(1.95f))
                Box(
                    Modifier.size(220.dp).clip(RoundedCornerShape(20.dp)).background(Tokens.Container),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(RiffIcons.playCircle, null, Modifier.size(40.dp), tint = Color(0xFF8E9099))
                }
                Spacer(Modifier.height(22.dp))
                Text(
                    "No track playing", color = Tokens.OnSurface, fontSize = 16.sp,
                    fontWeight = FontWeight.Medium, textAlign = TextAlign.Center,
                )
                Spacer(Modifier.height(4.dp))
                Text(
                    "Select a track to listen", color = Tokens.OnSurfaceVariant, fontSize = 12.sp,
                    textAlign = TextAlign.Center,
                )
                Spacer(Modifier.weight(1f))
            }
        } else {
            Column(Modifier.fillMaxSize().padding(start = 16.dp, end = 16.dp, top = 18.dp, bottom = 18.dp)) {
                Row(
                    Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.End,
                ) {
                    MiniActionPill("Edit", onClick = onEditLyrics)
                    Spacer(Modifier.width(6.dp))
                    MiniActionPill("Sync", onClick = onSyncLyrics)
                    Spacer(Modifier.width(6.dp))
                    RiffIconButton(RiffIcons.expand, onClick = onKaraoke, size = 32.dp, iconSize = 16.dp, tint = Tokens.OnSurface)
                    Spacer(Modifier.width(6.dp))
                    val pillSrc = remember { MutableInteractionSource() }
                    val pillHover by pillSrc.collectIsHoveredAsState()
                    Box(
                        Modifier
                            .height(28.dp)
                            .clip(RoundedCornerShape(percent = 50))
                            .background(if (pillHover) Tokens.Highest else Tokens.Container)
                            .hoverable(pillSrc)
                            .clickable(interactionSource = pillSrc, indication = null) {
                                modeWord = !modeWord
                                settings?.setValue("lyricsMode", if (modeWord) "word" else "line")
                            }
                            .padding(horizontal = 12.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            if (modeWord) "Word" else "Line",
                            color = if (pillHover) Tokens.OnSurface else Tokens.OnSurfaceVariant,
                            fontSize = 11.sp, fontWeight = FontWeight.Medium,
                        )
                    }
                    Spacer(Modifier.width(6.dp))
                    RiffIconButton(RiffIcons.x, onClick = onClose, size = 32.dp, iconSize = 16.dp, tint = Tokens.OnSurface)
                }
                Spacer(Modifier.height(14.dp))
                // Riff right-panel-artwork-box: 220px cover-container + meta,
                // centered, gap 16px. vinylSpin turns the cover into a circle
                // (border-radius transition --transition-m3) that rotates once
                // every 3s while playing (.cover-container.spinning).
                val vinyl = settings?.flag("vinylSpin", false) == true
                val coverRadius by animateDpAsState(
                    targetValue = if (vinyl) 110.dp else 20.dp,
                    animationSpec = if (perf) tween(0) else tween(400, easing = Motion.Emphasized),
                    label = "coverRadius",
                )
                val spinTr = rememberInfiniteTransition(label = "vinylSpin")
                val angle by spinTr.animateFloat(
                    initialValue = 0f, targetValue = 360f,
                    animationSpec = infiniteRepeatable(tween(3000, easing = LinearEasing)),
                    label = "vinylAngle",
                )
                val rotation = if (vinyl && model.playing && !perf) angle else 0f
                Column(
                    Modifier.fillMaxWidth(),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Box(Modifier.size(220.dp), contentAlignment = Alignment.Center) {
                        RiffArtwork(
                            url = current.art, fallbackKey = current.id,
                            modifier = Modifier.size(220.dp).graphicsLayer { rotationZ = rotation },
                            radius = coverRadius, iconSize = 48.dp,
                        )
                    }
                    Spacer(Modifier.height(16.dp))
                    Text(
                        current.title, color = Tokens.OnSurface, fontSize = 16.sp, fontWeight = FontWeight.Medium,
                        maxLines = 1, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Spacer(Modifier.height(4.dp))
                    Text(
                        current.artist, color = Tokens.OnSurfaceVariant, fontSize = 12.sp,
                        maxLines = 1, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                Spacer(Modifier.height(14.dp))
                LyricsPane(model)
            }
        }
    }
}

@Composable
private fun MiniActionPill(text: String, onClick: () -> Unit) {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    Box(
        Modifier
            .height(32.dp)
            .clip(RoundedCornerShape(percent = 50))
            .background(if (hovered) Color.White.copy(alpha = 0.20f) else Color.White.copy(alpha = 0.12f))
            .hoverable(src)
            .clickable(interactionSource = src, indication = null, onClick = onClick)
            .padding(horizontal = 12.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(text, color = Tokens.OnSurface, fontSize = 11.sp, fontWeight = FontWeight.Medium, maxLines = 1)
    }
}

@Composable
private fun ColumnScope.LyricsPane(model: AppModel) {
    val lines = model.lyrics
    when (model.lyricsState) {
        "loading" -> RiffLoading()
        "instrumental" -> Box(Modifier.fillMaxWidth().weight(1f), contentAlignment = Alignment.Center) {
            Text("Instrumental", color = Tokens.Outline, fontSize = 15.sp)
        }
        "none", "missing", "error" -> Column(
            Modifier.fillMaxWidth().weight(1f).padding(top = 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(
                if (model.lyricsState == "error") "Lyrics lookup failed" else "No lyrics available",
                color = Tokens.Outline, fontSize = 14.sp,
            )
            Spacer(Modifier.height(10.dp))
            RiffOutlineButton("Retry", onClick = { model.retryLyrics() })
        }
        "ok" -> if (lines.isEmpty()) {
            Box(Modifier.fillMaxWidth().weight(1f))
        } else {
            RiffLyricsLines(model, Modifier.fillMaxWidth().weight(1f))
        }
        else -> Box(Modifier.fillMaxWidth().weight(1f))
    }
}

// --------------------------------------------------------------------- playbar

@Composable
private fun PlaybarArtworkPlaceholder() {
    Box(Modifier.size(72.dp), contentAlignment = Alignment.Center) {
        Canvas(Modifier.size(64.dp)) {
            drawCircle(
                color = Color(0xFF58595D),
                style = Stroke(width = 1.4.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(5f, 5f))),
            )
        }
        Icon(RiffIcons.music, null, Modifier.size(20.dp), tint = Color(0xFF8E9099))
    }
}

@Composable
fun RiffPlaybar(
    model: AppModel,
    settings: UiSettings,
    queueOpen: Boolean,
    lyricsOpen: Boolean,
    onToggleQueue: () -> Unit,
    onToggleLyrics: () -> Unit,
    onOpenSettings: () -> Unit,
    onShare: () -> Unit,
) {
    val current = model.current
    val dur = model.durationMs
    val progress = if (dur > 0) (model.positionMs.toFloat() / dur.toFloat()).coerceIn(0f, 1f) else 0f
    val liked = current != null && model.likedIds.contains(current.id)
    val accent = androidx.compose.material3.MaterialTheme.colorScheme.primary
    val playBg = settings.flag("playButtonBg", true)
    val loading = model.playbackState == "loading"
    var scrubPreview by remember { mutableStateOf<Float?>(null) }

    BoxWithConstraints(Modifier.fillMaxWidth().height(96.dp).background(RiffPanelBg)) {
        PlaybarVisualizer(model, settings, compact = false, modifier = Modifier.matchParentSize())
        val centerW = (maxWidth * 0.40f).coerceIn(340.dp, 580.dp)
        Row(
            Modifier.fillMaxSize().padding(start = 18.dp, end = 18.dp, top = 6.dp, bottom = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // ---- left
            Row(
                Modifier.weight(1f),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Spacer(Modifier.width(10.dp))
                if (current == null) {
                    PlaybarArtworkPlaceholder()
                } else {
                    Box(Modifier.size(72.dp), contentAlignment = Alignment.Center) {
                        RiffArtwork(
                            url = current.art, fallbackKey = current.id, size = 62.dp,
                            radius = 14.dp, iconSize = 24.dp,
                        )
                    }
                }
                Spacer(Modifier.width(15.dp))
                Column(Modifier.width(108.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(
                        current?.title ?: "No track playing",
                        color = Tokens.OnSurface,
                        fontSize = 13.2.sp, fontWeight = FontWeight.SemiBold,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        current?.artist ?: "Select a track to listen",
                        color = Tokens.OnSurfaceVariant,
                        fontSize = 12.5.sp,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                }
                Spacer(Modifier.width(2.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(13.dp), verticalAlignment = Alignment.CenterVertically) {
                    RiffIconButton(
                        if (liked) RiffIcons.heartFilled else RiffIcons.heart,
                        onClick = { current?.let { model.toggleLike(it) } ?: model.showToast("Nothing playing") },
                        size = 36.dp, iconSize = 18.dp,
                        tint = if (liked) accent else Tokens.OnSurfaceVariant,
                    )
                    if (current != null && current.id in model.downloadBusy) {
                        Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) {
                            CircularProgressIndicator(
                                color = accent, strokeWidth = 2.dp,
                                modifier = Modifier.size(18.dp),
                            )
                        }
                    } else {
                        RiffIconButton(
                            RiffIcons.download, onClick = { current?.let { model.downloadTrack(it) } ?: model.showToast("Nothing playing") },
                            size = 36.dp, iconSize = 18.dp,
                        )
                    }
                    RiffIconButton(RiffIcons.share, onClick = onShare, size = 36.dp, iconSize = 18.dp)
                }
            }

            // ---- center
            Column(
                Modifier.width(centerW),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    RiffIconButton(
                        RiffIcons.shuffle,
                        onClick = { model.applyShuffle(!model.shuffle) },
                        size = 36.dp, iconSize = 18.dp,
                        tint = if (model.shuffle) accent else Tokens.OnSurfaceVariant,
                    )
                    RiffIconButton(RiffIcons.prev, onClick = { model.previous() }, size = 36.dp, iconSize = 20.dp)
                    Box(Modifier.width(54.dp), contentAlignment = Alignment.Center) {
                        Box(
                            Modifier
                                .size(48.dp)
                                .clip(CircleShape)
                                .background(if (playBg) accent else Color.Transparent)
                                .clickable(
                                    interactionSource = remember { MutableInteractionSource() },
                                    indication = null,
                                ) { if (!loading) model.togglePlay() },
                            contentAlignment = Alignment.Center,
                        ) {
                            if (loading) {
                                CircularProgressIndicator(
                                    color = if (playBg) Tokens.OnPrimary else accent,
                                    strokeWidth = 2.4.dp,
                                    modifier = Modifier.size(22.dp),
                                )
                            } else {
                                Icon(
                                    if (model.playing) RiffIcons.pause else RiffIcons.play,
                                    if (model.playing) "Pause" else "Play",
                                    Modifier.size(22.dp),
                                    tint = if (playBg) Tokens.OnPrimary else accent,
                                )
                            }
                        }
                    }
                    RiffIconButton(RiffIcons.next, onClick = { model.next() }, size = 36.dp, iconSize = 20.dp)
                    RiffIconButton(
                        RiffIcons.repeat,
                        onClick = { model.cycleRepeat() },
                        size = 36.dp, iconSize = 18.dp,
                        tint = if (model.repeat != "off") accent else Tokens.OnSurfaceVariant,
                    )
                }
                Row(
                    Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    val shownPos = scrubPreview?.let { p -> if (dur > 0) (p * dur).toLong() else model.positionMs } ?: model.positionMs
                    Text(
                        fmtTime(shownPos), color = Tokens.Outline, fontSize = 11.sp,
                        modifier = Modifier.width(36.dp), textAlign = TextAlign.Start, maxLines = 1,
                    )
                    Scrubber(
                        progress = progress,
                        onScrub = { p ->
                            scrubPreview = null
                            if (dur > 0) model.seekTo((p * dur).toLong())
                        },
                        modifier = Modifier.weight(1f),
                        showKnob = settings.progressKnob,
                        onPreview = { p -> scrubPreview = p },
                    )
                    Text(
                        fmtTime(dur), color = Tokens.Outline, fontSize = 11.sp,
                        modifier = Modifier.width(36.dp), textAlign = TextAlign.End, maxLines = 1,
                    )
                }
            }

            // ---- right
            Row(
                Modifier.weight(1f),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.End,
            ) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(2.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    PlaybarVisualizer(model, settings, compact = true, modifier = Modifier.size(60.dp, 24.dp))
                    RiffIconButton(
                        RiffIcons.queue, onClick = onToggleQueue, size = 36.dp, iconSize = 18.dp,
                        tint = if (queueOpen) accent else Tokens.OnSurfaceVariant,
                    )
                    RiffIconButton(
                        RiffIcons.note, onClick = onToggleLyrics, size = 36.dp, iconSize = 18.dp,
                        tint = if (lyricsOpen) accent else Tokens.OnSurfaceVariant,
                    )
                    RiffIconButton(
                        RiffIcons.sliders, onClick = onOpenSettings, size = 36.dp, iconSize = 18.dp,
                        tint = Tokens.OnSurfaceVariant,
                    )
                }
                Spacer(Modifier.width(8.dp))
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    RiffIconButton(
                        if (model.volume <= 0.001f) RiffIcons.volumeMute else RiffIcons.volume,
                        onClick = {
                            model.changeVolume(if (model.volume <= 0.001f) 0.8f else 0f)
                        },
                        size = 36.dp, iconSize = 18.dp,
                    )
                    RiffSlider(
                        value = model.volume,
                        range = 0f..1f,
                        onChange = { model.changeVolume(it) },
                        modifier = Modifier.width(82.dp),
                    )
                }
                Spacer(Modifier.width(22.dp))
            }
        }
    }
}

// ------------------------------------------------------------ overlays/dialogs

// Riff .riff-toast droplet: enter 340ms cubic-bezier(0.22, 1.35, 0.36, 1)
// from opacity 0, translateY(-100%) scaleY(.4) scaleX(.75) through 65%
// overshoot scaleY(1.06) scaleX(.97) to rest; exit 200ms cubic-bezier(0.4,0,1,1)
// back up to -100% scaleY(.5) scaleX(.8) opacity 0.
@Composable
fun RiffToastHost(toast: ToastData?) {
    val perf = LocalRiffSettings.current?.performanceMode == true
    var shown by remember { mutableStateOf<ToastData?>(toast) }
    var boxH by remember { mutableStateOf(0) }
    val enter = remember { Animatable(if (toast != null) 1f else 0f) }
    var closing by remember { mutableStateOf(false) }
    LaunchedEffect(toast?.id) {
        if (toast != null) {
            shown = toast
            closing = false
            if (perf) enter.snapTo(1f)
            else {
                enter.snapTo(0f)
                enter.animateTo(1f, tween(340, easing = LinearEasing))
            }
        } else if (shown != null) {
            closing = true
            if (perf) enter.snapTo(0f)
            else enter.animateTo(0f, tween(200, easing = androidx.compose.animation.core.CubicBezierEasing(0.4f, 0f, 1f, 1f)))
            shown = null
            closing = false
        }
    }
    val current = shown ?: return
    Box(Modifier.fillMaxSize().padding(bottom = 116.dp), contentAlignment = Alignment.BottomCenter) {
        if (closing) {
            val e = 1f - enter.value
            Box(
                Modifier.onSizeChanged { boxH = it.height }.graphicsLayer {
                    alpha = 1f - e
                    translationY = -boxH * e
                    scaleY = 1f - 0.5f * e
                    scaleX = 1f - 0.2f * e
                }.clip(RoundedCornerShape(percent = 50)).background(Color(0xFF202024))
                    .padding(horizontal = 20.dp, vertical = 12.dp),
            ) { ToastText(current) }
        } else {
            val f = enter.value
            val a = (f / 0.65f).coerceAtMost(1f)
            val sY = if (f < 0.65f) 0.4f + 0.66f * (f / 0.65f) else 1.06f - 0.06f * ((f - 0.65f) / 0.35f)
            val sX = if (f < 0.65f) 0.75f + 0.22f * (f / 0.65f) else 0.97f + 0.03f * ((f - 0.65f) / 0.35f)
            Box(
                Modifier.onSizeChanged { boxH = it.height }.graphicsLayer {
                    alpha = a
                    translationY = -boxH * (1f - a)
                    scaleY = sY
                    scaleX = sX
                    transformOrigin = androidx.compose.ui.graphics.TransformOrigin(0.5f, 0f)
                }.clip(RoundedCornerShape(percent = 50)).background(Color(0xFF202024))
                    .padding(horizontal = 20.dp, vertical = 12.dp),
            ) { ToastText(current) }
        }
    }
}

@Composable
private fun ToastText(toast: ToastData) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        if (toast.loading) {
            CircularProgressIndicator(color = Tokens.Primary, strokeWidth = 2.dp, modifier = Modifier.size(16.dp))
        }
        Text(toast.message, color = Tokens.OnSurface, fontSize = 13.sp, fontWeight = FontWeight.Medium)
    }
}

@Composable
fun RiffLoadingOverlay(visible: Boolean) {
    AnimatedVisibility(visible, enter = fadeIn(), exit = fadeOut()) {
        Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.45f)), contentAlignment = Alignment.Center) {
            Box(
                Modifier.size(72.dp).clip(CircleShape).background(Tokens.Container),
                contentAlignment = Alignment.Center,
            ) {
                CircularProgressIndicator(color = Tokens.Primary, strokeWidth = 3.dp, modifier = Modifier.size(30.dp))
            }
        }
    }
}

@Composable
fun RiffDialog(
    visible: Boolean,
    title: String,
    onDismiss: () -> Unit,
    width: Dp = 440.dp,
    content: @Composable ColumnScope.() -> Unit,
) {
    if (!visible) return
    Box(
        Modifier
            .fillMaxSize()
            .background(Color.Black.copy(alpha = 0.55f))
            .clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
                onClick = onDismiss,
            ),
        contentAlignment = Alignment.Center,
    ) {
        Column(
            Modifier
                .width(width)
                .clip(RoundedCornerShape(28.dp))
                .background(Tokens.High)
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null,
                    onClick = {},
                )
                .padding(24.dp),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(title, color = Tokens.OnSurface, fontSize = 18.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
                RiffIconButton(RiffIcons.x, onClick = onDismiss, size = 32.dp, iconSize = 16.dp)
            }
            Spacer(Modifier.height(16.dp))
            content()
        }
    }
}

@Composable
fun RiffPresetDialog(model: AppModel, visible: Boolean, onDismiss: () -> Unit) {
    RiffDialog(visible = visible, title = "Sound presets", onDismiss = onDismiss, width = 460.dp) {
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Preset.entries.forEach { p ->
                val active = p == model.preset
                val src = remember { MutableInteractionSource() }
                val hovered by src.collectIsHoveredAsState()
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(14.dp))
                        .background(
                            when {
                                active -> Tokens.SecondaryContainer
                                hovered -> Tokens.OnSurface.copy(alpha = 0.07f)
                                else -> Color.Transparent
                            },
                        )
                        .hoverable(src)
                        .clickable(interactionSource = src, indication = null) {
                            model.selectPreset(p)
                            onDismiss()
                        }
                        .padding(horizontal = 16.dp, vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text(
                            p.label,
                            color = if (active) Tokens.OnSecondaryContainer else Tokens.OnSurface,
                            fontSize = 15.sp, fontWeight = if (active) FontWeight.Bold else FontWeight.Medium,
                        )
                        Text(p.detail, color = Tokens.OnSurfaceVariant, fontSize = 12.sp)
                    }
                    if (active) Icon(RiffIcons.playCircle, null, Modifier.size(18.dp), tint = Tokens.Primary)
                }
            }
        }
        Spacer(Modifier.height(6.dp))
        Text(
            "Applied live in the infi-G Core audio engine (speed, pitch, reverb, echo, distortion).",
            color = Tokens.Outline, fontSize = 12.sp,
        )
    }
}

@Composable
fun RiffShortcutsDialog(visible: Boolean, onDismiss: () -> Unit) {
    val shortcuts = listOf(
        "Play / Pause" to "Space",
        "Next track" to "Ctrl + Right",
        "Previous track" to "Ctrl + Left",
        "Focus search" to "Ctrl + F",
        "Toggle queue" to "Ctrl + Q",
        "Settings" to "Ctrl + ,",
        "Mute / Unmute" to "M",
        "Volume" to "Ctrl + Up / Down",
        "Close dialog" to "Esc",
    )
    RiffDialog(visible = visible, title = "Keyboard shortcuts", onDismiss = onDismiss, width = 420.dp) {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            shortcuts.forEach { (label, keys) ->
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(label, color = Tokens.OnSurfaceVariant, fontSize = 13.sp, modifier = Modifier.weight(1f))
                    Box(
                        Modifier
                            .clip(RoundedCornerShape(8.dp))
                            .background(Tokens.Highest)
                            .padding(horizontal = 10.dp, vertical = 5.dp),
                    ) {
                        Text(keys, color = Tokens.OnSurface, fontSize = 12.sp, fontWeight = FontWeight.Medium)
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------ boot skeleton
// Riff 0.8.2 #boot-skeleton: black full screen, centered 420px search pill,
// 3-column grid (280 | 1fr | 320), 76px bottom bar; #121212 boxes, 14px
// radius, white 6.5% sweep every 1.35s with staggered delays. Shown until
// the shell's first data is ready, then fades out over 160ms.

@Composable
private fun Modifier.bootShimmer(delayMs: Int, perf: Boolean): Modifier {
    val tr = rememberInfiniteTransition(label = "bootShimmer")
    val phase by tr.animateFloat(
        initialValue = 0f, targetValue = 1f,
        animationSpec = infiniteRepeatable(
            tween(
                1350,
                easing = androidx.compose.animation.core.CubicBezierEasing(0.4f, 0f, 0.2f, 1f),
            ),
            RepeatMode.Restart,
            initialStartOffset = androidx.compose.animation.core.StartOffset(delayMs),
        ),
        label = "bootShimmerPhase",
    )
    return drawWithContent {
        drawContent()
        if (perf) return@drawWithContent
        val w = size.width.coerceAtLeast(1f)
        val x = -w + phase * 2f * w
        drawRect(
            brush = Brush.horizontalGradient(
                colors = listOf(Color.Transparent, Color.White.copy(alpha = 0.065f), Color.Transparent),
                startX = x, endX = x + w,
            ),
        )
    }
}

@Composable
private fun BootBox(modifier: Modifier, delayMs: Int, perf: Boolean) {
    Box(
        modifier
            .clip(RoundedCornerShape(14.dp))
            .background(Color(0xFF121212))
            .bootShimmer(delayMs, perf),
    )
}

@Composable
fun RiffBootSkeleton() {
    val perf = LocalRiffSettings.current?.performanceMode == true
    BoxWithConstraints(Modifier.fillMaxSize().background(Color.Black)) {
        val searchWidth = minOf(420.dp, maxWidth * 0.6f)
        Column(
            Modifier.fillMaxSize().padding(8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(Modifier.fillMaxWidth().height(52.dp), contentAlignment = Alignment.Center) {
                Row(
                    Modifier
                        .width(searchWidth)
                        .height(40.dp)
                        .clip(RoundedCornerShape(10.dp))
                        .background(Color(0xFF181818))
                        .bootShimmer(0, perf)
                        .padding(horizontal = 14.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Icon(RiffIcons.search, null, Modifier.size(16.dp), tint = Color(0xFF8E8E8E))
                    Text(
                        "Search tracks, artists, or albums...",
                        color = Color(0xFF8E8E8E), fontSize = 13.5.sp,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            Row(
                Modifier.fillMaxWidth().weight(1f),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                BootBox(Modifier.width(280.dp).fillMaxHeight(), 0, perf)
                BootBox(Modifier.weight(1f).fillMaxHeight(), 140, perf)
                BootBox(Modifier.width(320.dp).fillMaxHeight(), 280, perf)
            }
            BootBox(Modifier.fillMaxWidth().height(76.dp), 200, perf)
        }
    }
}

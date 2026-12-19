// Riff content views — discover/search, favorites, albums, my files,
// history, queue and playlist/album/artist detail pages.

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

// -------------------------------------------------------------------- discover

@Composable
fun RiffDiscoverView(
    model: AppModel,
    settings: UiSettings,
    query: String,
    onOpenIntegrations: () -> Unit,
) {
    val searching = query.isNotBlank() || model.searchResults != null || model.searchLoading
    if (searching) {
        SearchResultsView(model, settings, query)
        return
    }
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(top = 8.dp, bottom = 32.dp),
    ) {
        val allowed = listOf("made", "quick", "chart", "trend", "artists")
        val homeOrder = settings.value("homeOrder", "quick,chart,trend,artists")
            .split(",").map { it.trim() }
            .filter { it in allowed }
            .let { if (it.isEmpty()) listOf("quick", "chart", "trend", "artists") else it.distinct() }
            .toMutableList()
        if ("chart" !in homeOrder) {
            val quickIdx = homeOrder.indexOf("quick")
            homeOrder.add(if (quickIdx >= 0) quickIdx + 1 else 0, "chart")
        }
        homeOrder.forEach { section ->
            when (section) {
                "made" -> Unit
                "quick" -> {
                    if (!settings.flag("jumpBackIn", true)) return@forEach
                    val recentTracks = model.recent
                        .filter { it.id.isNotBlank() }
                        .distinctBy { it.id }
                        .take(10)
                    val tracks = recentTracks.ifEmpty {
                        model.liked.filter { it.id.isNotBlank() }.distinctBy { it.id }.take(10)
                    }
                    if (tracks.isEmpty()) return@forEach
                    RiffFadeUp(Modifier.fillMaxWidth(), delayMs = 40) {
                        Column {
                            RiffSectionTitle("Jump back in", icon = RiffIcons.home) {
                                RiffIconButton(
                                    RiffIcons.chevronRight, onClick = { model.resetTo("history") },
                                    size = 32.dp, iconSize = 18.dp,
                                    contentDescription = "Open history",
                                )
                            }
                            Spacer(Modifier.height(12.dp))
                            HomeCompactTrackGrid(model, tracks, tracks)
                        }
                    }
                    Spacer(Modifier.height(30.dp))
                }
                "chart" -> {
                    val chart = model.chartTracks.take(10)
                    if (chart.isEmpty()) return@forEach
                    RiffFadeUp(Modifier.fillMaxWidth(), delayMs = 80) {
                        Column {
                            RiffSectionTitle("Top chart", icon = RiffIcons.note) {
                                val chartId = model.chartPlaylistId
                                if (!chartId.isNullOrBlank()) {
                                    RiffIconButton(
                                        RiffIcons.chevronRight, onClick = { model.openPlaylist(chartId) },
                                        size = 32.dp, iconSize = 18.dp,
                                        contentDescription = "Open top chart",
                                    )
                                }
                            }
                            Spacer(Modifier.height(12.dp))
                            HomeCompactTrackGrid(model, chart, chart)
                        }
                    }
                    Spacer(Modifier.height(30.dp))
                }
                "trend", "artists" -> {
                    val artistSection = section == "artists"
                    val shelves = model.homeShelves.filter { sh ->
                        val hasRound = sh.items.any { it.round }
                        if (artistSection) hasRound else !hasRound
                    }
                    if (shelves.isNotEmpty()) {
                        shelves.forEachIndexed { idx, shelf ->
                            RiffFadeUp(Modifier.fillMaxWidth(), delayMs = 80 + minOf(idx, 6) * 40) {
                                ShelfSection(shelf) { item ->
                                    if (item.kind == "playlist" && item.id.isNotBlank()) model.openPlaylist(item.id)
                                    else model.openShelfItem(item, shelf)
                                }
                            }
                            Spacer(Modifier.height(22.dp))
                        }
                    }
                }
            }
        }
        if (model.homeLoading && model.homeShelves.isEmpty()) HomeSkeleton()
        model.homeError?.let { err ->
            Spacer(Modifier.height(12.dp))
            Text(err, color = Tokens.Error, fontSize = 12.sp)
        }
    }
}

/** Riff 0.8.2 `.home-compact-grid`: 2-column grid of compact track rows. */
@Composable
private fun HomeCompactTrackGrid(model: AppModel, tracks: List<Track>, context: List<Track>) {
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(Color.White.copy(alpha = 0.04f))
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        tracks.chunked(2).forEach { pair ->
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                pair.forEach { track ->
                    Box(Modifier.weight(1f)) {
                        HomeCompactRow(model, track, context)
                    }
                }
                if (pair.size == 1) Spacer(Modifier.weight(1f))
            }
        }
    }
}

/** Riff 0.8.2 `.home-compact-row`: 42px cover, title, artist + E badge,
 *  duration and a vertical three-dot menu. */
@Composable
private fun HomeCompactRow(model: AppModel, track: Track, context: List<Track>) {
    val settings = LocalRiffSettings.current
    val showExplicit = settings?.let { it.flag("showExplicitTag", true) } ?: true
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    val playing = model.currentId == track.id
    val menuItems = LocalRiffTrackMenu.current?.invoke(track) ?: emptyList()
    var menuOpen by remember { mutableStateOf(false) }
    Box {
        Row(
            Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(8.dp))
                .background(if (hovered || menuOpen) Color.White.copy(alpha = 0.08f) else Color.Transparent)
                .hoverable(src)
                .riffSecondaryClick { if (menuItems.isNotEmpty()) menuOpen = true }
                .clickable(interactionSource = src, indication = null) {
                    model.playTrack(track, context.ifEmpty { listOf(track) })
                }
                .padding(horizontal = 8.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            RiffArtwork(
                url = track.art, fallbackKey = track.id,
                size = 42.dp, radius = 6.dp, iconSize = 20.dp,
            )
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(
                    track.title,
                    color = if (playing) Tokens.Primary else Tokens.OnSurface,
                    fontSize = 13.5.sp,
                    fontWeight = if (playing) FontWeight.SemiBold else FontWeight.Medium,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                    if (track.explicit && showExplicit) RiffExplicitBadge()
                    Text(
                        track.artist, color = Tokens.OnSurfaceVariant, fontSize = 12.sp,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            if (track.durationMs > 0) {
                Text(
                    track.duration, color = Tokens.OnSurfaceVariant.copy(alpha = 0.8f),
                    fontSize = 12.sp, maxLines = 1,
                )
            }
            if (menuItems.isNotEmpty()) {
                RiffIconButton(
                    RiffIcons.moreVert, onClick = { menuOpen = true },
                    size = 28.dp, iconSize = 16.dp,
                )
            }
        }
        RiffContextMenu(
            menuOpen, { menuOpen = false }, menuItems, IntOffset(0, 36),
            alignment = Alignment.TopEnd,
        )
    }
}

@Composable
private fun PromoCard(onOpenIntegrations: () -> Unit, onClose: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(24.dp))
            .background(Tokens.Container)
            .padding(horizontal = 20.dp, vertical = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(20.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            PromoIcon(Color(0xFF1DB954), RiffIcons.music, Color(0xFF0B1F12))
            PromoIcon(Color(0xFFFA243C), RiffIcons.music, Color.White)
            PromoIcon(Color(0xFFFF5500), RiffIcons.soundcloud, Color.White)
            PromoIcon(Color(0xFFE8402A), RiffIcons.waveform, Color.White)
            PromoIcon(Color(0xFFFFCC00), RiffIcons.music, Color(0xFF1A1400))
        }
        Column(Modifier.width(156.dp)) {
            Text(
                "Import your music from Spotify, YouTube Music, SoundCloud, Apple & Yandex Music!",
                color = Tokens.OnSurface, fontSize = 18.sp, fontWeight = FontWeight.Bold, lineHeight = 21.sp,
            )
            Spacer(Modifier.height(2.dp))
            Text(
                "Transfer your playlists and liked songs in a few clicks in Settings → Integrations",
                color = Tokens.Outline, fontSize = 13.sp, lineHeight = 16.sp,
            )
        }
        RiffPrimaryButton("Open Integrations", onClick = onOpenIntegrations)
        RiffIconButton(RiffIcons.x, onClick = onClose, size = 32.dp, iconSize = 16.dp)
    }
}

@Composable
private fun PromoIcon(bg: Color, icon: ImageVector, tint: Color) {
    Box(Modifier.size(36.dp).clip(CircleShape).background(bg), contentAlignment = Alignment.Center) {
        Icon(icon, null, Modifier.size(17.dp), tint = tint)
    }
}

@Composable
private fun QuickTile(
    title: String,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
    onClick: () -> Unit,
) {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    Row(
        modifier
            .height(64.dp)
            .clip(RoundedCornerShape(12.dp))
            .background(if (hovered) Tokens.Highest else Tokens.High)
            .hoverable(src)
            .clickable(interactionSource = src, indication = null, onClick = onClick),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(64.dp).background(Tokens.PrimaryContainer), contentAlignment = Alignment.Center) {
            Icon(RiffIcons.heartFilled, null, Modifier.size(26.dp), tint = Tokens.OnPrimaryContainer)
        }
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(
                title, color = Tokens.OnSurface, fontSize = 14.5.sp, fontWeight = FontWeight.SemiBold,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            if (subtitle != null) {
                Text(
                    subtitle, color = Tokens.OnSurfaceVariant, fontSize = 12.5.sp,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun HomeTrackTile(model: AppModel, track: Track) {
    var menuOpen by remember { mutableStateOf(false) }
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    val menuBuilder = LocalRiffTrackMenu.current
    val items = menuBuilder?.invoke(track) ?: emptyList()
    Box {
        Row(
            Modifier
                .fillMaxWidth()
                .height(64.dp)
                .clip(RoundedCornerShape(12.dp))
                .background(if (hovered || menuOpen) Tokens.Highest else Tokens.High.copy(alpha = 0.72f))
                .hoverable(src)
                .riffSecondaryClick { if (items.isNotEmpty()) menuOpen = true }
                .clickable(interactionSource = src, indication = null) { model.playTrack(track, model.recent) }
                .padding(end = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            RiffArtwork(url = track.art, fallbackKey = track.id, size = 64.dp, radius = 0.dp, iconSize = 22.dp)
            Spacer(Modifier.width(10.dp))
            Column(Modifier.weight(1f)) {
                Text(
                    track.title, color = if (hovered) Tokens.Primary else Tokens.OnSurface,
                    fontSize = 14.5.sp, fontWeight = FontWeight.SemiBold,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                Text(
                    track.artist, color = Tokens.OnSurfaceVariant, fontSize = 12.5.sp,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
            }
            if (items.isNotEmpty() && (hovered || menuOpen)) {
                RiffIconButton(
                    RiffIcons.more, onClick = { menuOpen = true }, size = 28.dp, iconSize = 14.dp,
                    contentDescription = "Track options",
                )
            }
        }
        RiffContextMenu(menuOpen, { menuOpen = false }, items, IntOffset(0, 40), alignment = Alignment.TopEnd)
    }
}

@Composable
private fun HomePlaylistTile(model: AppModel, playlist: PlaylistUi) {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    Row(
        Modifier
            .fillMaxWidth()
            .height(64.dp)
            .clip(RoundedCornerShape(12.dp))
            .background(if (hovered) Tokens.Highest else Tokens.High.copy(alpha = 0.72f))
            .hoverable(src)
            .clickable(interactionSource = src, indication = null) { model.openSavedPlaylist(playlist) }
            .padding(end = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        RiffArtwork(
            url = null, fallbackKey = "playlist:" + playlist.id, size = 64.dp,
            radius = 0.dp, iconSize = 24.dp,
        )
        Spacer(Modifier.width(10.dp))
        Column(Modifier.weight(1f)) {
            Text(
                playlist.title, color = if (hovered) Tokens.Primary else Tokens.OnSurface,
                fontSize = 14.5.sp, fontWeight = FontWeight.SemiBold,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            Text("Playlist", color = Tokens.OnSurfaceVariant, fontSize = 12.5.sp, maxLines = 1)
        }
    }
}

@Composable
private fun ShelfSection(shelf: ShelfUi, onClick: (ShelfItemUi) -> Unit) {
    Column {
        RiffSectionTitle(shelf.title)
        Spacer(Modifier.height(12.dp))
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            shelf.items.forEach { item ->
                val src = remember { MutableInteractionSource() }
                val hovered by src.collectIsHoveredAsState()
                Column(
                    Modifier
                        .width(148.dp)
                        .hoverable(src)
                        .clickable(interactionSource = src, indication = null) { onClick(item) },
                ) {
                    RiffArtwork(
                        url = item.thumb, fallbackKey = item.id + ":" + item.title,
                        size = 148.dp, round = item.round, radius = 16.dp, iconSize = 34.dp,
                    )
                    Spacer(Modifier.height(8.dp))
                    Text(
                        item.title, color = if (hovered) Tokens.Primary else Tokens.OnSurface,
                        fontSize = 14.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        item.subtitle ?: item.kind, color = Tokens.Outline, fontSize = 12.sp,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
    }
}

// --------------------------------------------------------------- search results

@Composable
private fun SearchChip(label: String, active: Boolean, onClick: () -> Unit) {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    Box(
        Modifier
            .height(32.dp)
            .clip(RoundedCornerShape(16.dp))
            .background(
                when {
                    active -> Tokens.OnSurface
                    hovered -> Tokens.High
                    else -> Tokens.Container
                },
            )
            .hoverable(src)
            .clickable(interactionSource = src, indication = null, onClick = onClick)
            .padding(horizontal = 14.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            label,
            color = if (active) Tokens.Container else Tokens.OnSurface,
            fontSize = 13.sp, fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium, maxLines = 1,
        )
    }
}

@Composable
private fun RiffSearchAlbumCard(album: AlbumUi, onClick: () -> Unit) {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    val sub = when {
        !album.artist.isNullOrBlank() && !album.year.isNullOrBlank() -> "${album.artist} · ${album.year}"
        !album.artist.isNullOrBlank() -> album.artist
        album.trackCount != null -> "${album.trackCount} tracks"
        else -> ""
    }
    Column(
        Modifier
            .width(172.dp)
            .offset(y = if (hovered) (-2).dp else 0.dp)
            .hoverable(src)
            .clickable(interactionSource = src, indication = null, onClick = onClick),
    ) {
        RiffArtwork(
            url = album.thumb, fallbackKey = "album:" + album.browseId,
            size = 172.dp, radius = 18.dp, iconSize = 34.dp,
        )
        Spacer(Modifier.height(10.dp))
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                album.title, color = Tokens.OnSurface, fontSize = 13.sp, fontWeight = FontWeight.SemiBold,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            if (sub.isNotBlank()) {
                Text(
                    sub, color = Tokens.OnSurfaceVariant, fontSize = 12.sp,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun RiffSearchPlaylistCard(
    hit: PlaylistHitUi,
    saved: Boolean,
    onOpen: () -> Unit,
    onAdd: (onDone: (Boolean) -> Unit) -> Unit,
) {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    var saving by remember(hit.browseId) { mutableStateOf(false) }
    val sub = hit.author?.takeIf { it.isNotBlank() }?.let { "By $it" }
        ?: hit.trackCount?.let { "$it songs" }
        ?: "Playlist"
    Column(
        Modifier
            .width(172.dp)
            .offset(y = if (hovered) (-2).dp else 0.dp)
            .hoverable(src)
            .clickable(interactionSource = src, indication = null, onClick = onOpen),
    ) {
        Box(Modifier.size(172.dp)) {
            RiffArtwork(
                url = hit.thumb, fallbackKey = "playlist:" + hit.browseId,
                size = 172.dp, radius = 16.dp, iconSize = 34.dp,
            )
            if (hovered || saved || saving) {
                val addSrc = remember { MutableInteractionSource() }
                Box(
                    Modifier
                        .align(Alignment.BottomEnd)
                        .padding(10.dp)
                        .size(38.dp)
                        .clip(CircleShape)
                        .background(if (saved) Color(0xD91E1E1E) else Tokens.Primary)
                        .clickable(
                            interactionSource = addSrc, indication = null,
                            enabled = !saved && !saving,
                        ) {
                            saving = true
                            onAdd { saving = false }
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    when {
                        saving -> CircularProgressIndicator(
                            color = Tokens.OnPrimary, strokeWidth = 2.dp, modifier = Modifier.size(18.dp),
                        )
                        saved -> Icon(
                            RiffIcons.check, "Added to library", Modifier.size(18.dp),
                            tint = Color(0xFF4CAF50),
                        )
                        else -> Icon(
                            RiffIcons.plus, "Add to library", Modifier.size(18.dp),
                            tint = Tokens.OnPrimary,
                        )
                    }
                }
            }
        }
        Spacer(Modifier.height(10.dp))
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                hit.title, color = Tokens.OnSurface, fontSize = 13.sp, fontWeight = FontWeight.SemiBold,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            Text(
                sub, color = Tokens.OnSurfaceVariant, fontSize = 12.sp,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun SearchResultsView(model: AppModel, settings: UiSettings, query: String) {
    var filter by remember { mutableStateOf("all") }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(top = 8.dp, bottom = 32.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            SearchChip("All", filter == "all") { filter = "all" }
            SearchChip("Songs", filter == "songs") { filter = "songs" }
            SearchChip("Artists", filter == "artists") { filter = "artists" }
            SearchChip("Albums", filter == "albums") { filter = "albums" }
            SearchChip("Playlists", filter == "playlists") { filter = "playlists" }
        }
        Spacer(Modifier.height(14.dp))

        val res = model.searchResults
        if (model.searchLoading && res == null) {
            DetailSkeleton()
            return@Column
        }
        model.searchError?.let {
            Text("Search failed: $it", color = Tokens.Error, fontSize = 13.sp, modifier = Modifier.padding(vertical = 12.dp))
        }
        if (res == null) {
            if (!model.searchLoading && query.isNotBlank()) {
                RiffEmpty("Search for tracks, artists, or albums")
            }
            return@Column
        }

        val showArtists = (filter == "all" || filter == "artists")
        val showAlbums = (filter == "all" || filter == "albums") && settings.flag("albums", true)
        val showPlaylists = (filter == "all" || filter == "playlists")
        val showSongs = (filter == "all" || filter == "songs")

        // Top result: artist card, Riff's max-width 420 card with 20px padding.
        if (showArtists && settings.showArtistsInSearch && res.artists.isNotEmpty()) {
            val artist = res.artists.first()
            val src = remember { MutableInteractionSource() }
            val hovered by src.collectIsHoveredAsState()
            Text("Top result", color = Tokens.OnSurface, fontSize = 20.sp, fontWeight = FontWeight.Bold)
            Spacer(Modifier.height(12.dp))
            Row(
                Modifier
                    .fillMaxWidth()
                    .widthIn(max = 420.dp)
                    .clip(RoundedCornerShape(20.dp))
                    .background(if (hovered) Tokens.High else Tokens.Container)
                    .hoverable(src)
                    .clickable(interactionSource = src, indication = null) { model.openArtist(artist.browseId) }
                    .padding(20.dp),
                horizontalArrangement = Arrangement.spacedBy(18.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                RiffArtwork(url = artist.thumb, fallbackKey = "artist:" + artist.browseId, size = 64.dp, round = true, iconSize = 26.dp)
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(artist.name, color = Tokens.OnSurface, fontSize = 16.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(
                        "Artist" + (artist.subscribers?.let { " • $it" } ?: ""),
                        color = Tokens.OnSurfaceVariant, fontSize = 12.sp, fontWeight = FontWeight.Medium,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            Spacer(Modifier.height(24.dp))
        }

        if (showAlbums && res.albums.isNotEmpty()) {
            Text("Albums", color = Tokens.OnSurface, fontSize = 20.sp, fontWeight = FontWeight.Bold)
            Spacer(Modifier.height(12.dp))
            Row(
                Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState())
                    .padding(top = 4.dp, bottom = 12.dp),
                horizontalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                res.albums.forEach { album ->
                    RiffSearchAlbumCard(album, onClick = { model.openAlbum(album.browseId) })
                }
            }
            Spacer(Modifier.height(24.dp))
        }

        if (showPlaylists && res.playlists.isNotEmpty()) {
            Text("Playlists", color = Tokens.OnSurface, fontSize = 20.sp, fontWeight = FontWeight.Bold)
            Spacer(Modifier.height(12.dp))
            Row(
                Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState())
                    .padding(top = 4.dp, bottom = 12.dp),
                horizontalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                res.playlists.forEach { hit ->
                    val saved = model.playlists.any { it.title.equals(hit.title, ignoreCase = true) }
                    RiffSearchPlaylistCard(
                        hit = hit,
                        saved = saved,
                        onOpen = { model.openPlaylist(hit.browseId) },
                        onAdd = { done -> model.saveSearchPlaylist(hit, done) },
                    )
                }
            }
            Spacer(Modifier.height(24.dp))
        }

        if (showSongs && res.songs.isNotEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                res.songs.forEachIndexed { i, track ->
                    RiffTrackRow(
                        track = track,
                        onClick = { model.playList(res.songs, i) },
                        playing = model.currentId == track.id,
                        liked = model.likedIds.contains(track.id),
                        onLike = { model.toggleLike(track) },
                    )
                }
            }
        }

        if (!model.searchLoading && res.songs.isEmpty() && res.albums.isEmpty() && res.artists.isEmpty() && res.playlists.isEmpty()) {
            RiffEmpty("No results for \"$query\"")
        }
    }
}

// ------------------------------------------------------------------- favorites

@Composable
fun RiffFavoritesView(model: AppModel) {
    var sort by remember { mutableStateOf("Manual order") }
    var filter by remember { mutableStateOf("") }
    var list by remember { mutableStateOf(listOf<Track>()) }
    list = when (sort) {
        "Date added (newest)" -> model.liked.reversed()
        "Date added (oldest)" -> model.liked
        else -> model.liked
    }
    val shown = if (filter.isBlank()) list else list.filter {
        it.title.contains(filter, true) || it.artist.contains(filter, true)
    }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 32.dp)) {
        Row(Modifier.fillMaxWidth().padding(bottom = 24.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("Favorites", color = Tokens.OnSurface, fontSize = 26.sp, fontWeight = FontWeight.Normal)
                Text("${model.liked.size} tracks saved", color = Tokens.Outline, fontSize = 14.sp)
            }
            RiffDropdown(
                options = listOf("Manual order", "Date added (newest)", "Date added (oldest)"),
                selected = sort, onSelect = { sort = it }, width = 210.dp,
            )
        }
        RiffSearchBox(
            value = filter, onValueChange = { filter = it }, placeholder = "Search favorites...",
            modifier = Modifier.fillMaxWidth(), height = 40.dp, fontSize = 15,
            bg = Tokens.Container,
        )
        Spacer(Modifier.height(16.dp))
        if (shown.isEmpty()) {
            RiffEmpty(
                if (model.liked.isEmpty()) "No favorite tracks yet. Click the heart icon on any song to save it."
                else "No favorites match \"$filter\"",
            )
        } else {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                shown.forEachIndexed { i, track ->
                    RiffTrackRow(
                        track = track,
                        onClick = { model.playList(shown, i) },
                        playing = model.currentId == track.id,
                        liked = true,
                        onLike = { model.toggleLike(track) },
                    )
                }
            }
        }
    }
}

// ---------------------------------------------------------------------- albums

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun RiffAlbumsView(model: AppModel) {
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(top = 8.dp, bottom = 32.dp)) {
        if (model.savedAlbums.isEmpty()) {
            RiffEmpty("No saved albums yet.")
        } else {
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(16.dp),
                verticalArrangement = Arrangement.spacedBy(18.dp),
                maxItemsInEachRow = 4,
            ) {
                model.savedAlbums.forEach { album ->
                    RiffAlbumCard(album, onClick = { model.openAlbum(album.browseId) }, width = 146.dp)
                }
            }
        }
    }
}

// -------------------------------------------------------------------- my files

@Composable
fun RiffLocalView(model: AppModel) {
    var filter by remember { mutableStateOf("") }
    val shown = if (filter.isBlank()) model.localTracks else model.localTracks.filter {
        it.title.contains(filter, true) || it.artist.contains(filter, true)
    }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 32.dp)) {
        Row(Modifier.fillMaxWidth().padding(bottom = 24.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("My files", color = Tokens.OnSurface, fontSize = 26.sp, fontWeight = FontWeight.Normal)
                Text("${model.localTracks.size} tracks in library", color = Tokens.Outline, fontSize = 14.sp)
            }
            RiffPrimaryButton("Add files", onClick = { model.addLocalFiles() }, icon = RiffIcons.plus)
            Spacer(Modifier.width(8.dp))
            RiffOutlineButton("Add folder", onClick = { model.showToast("Folder import is not available in Core yet — use Add files") }, icon = RiffIcons.folder)
        }
        RiffSearchBox(
            value = filter, onValueChange = { filter = it }, placeholder = "Search my files...",
            modifier = Modifier.fillMaxWidth(), height = 40.dp, fontSize = 15, bg = Tokens.Container,
        )
        Spacer(Modifier.height(16.dp))
        if (shown.isEmpty()) {
            if (model.localTracks.isEmpty()) {
                RiffEmpty("No local tracks in library yet.") {
                    RiffPrimaryButton("Add files", onClick = { model.addLocalFiles() }, icon = RiffIcons.plus)
                }
            } else {
                RiffEmpty("No local files match \"$filter\"")
            }
        } else {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                shown.forEachIndexed { i, track ->
                    RiffTrackRow(
                        track = track,
                        onClick = { model.playList(shown, i) },
                        playing = model.currentId == track.id,
                        liked = model.likedIds.contains(track.id),
                        onLike = { model.toggleLike(track) },
                    )
                }
            }
        }
    }
}

// --------------------------------------------------------------------- history

@Composable
fun RiffHistoryView(model: AppModel) {
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 32.dp)) {
        Row(Modifier.fillMaxWidth().padding(bottom = 24.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("History", color = Tokens.OnSurface, fontSize = 26.sp, fontWeight = FontWeight.Normal, modifier = Modifier.weight(1f))
            RiffOutlineButton("Clear history", onClick = { model.showToast("Clear history is not available in Core yet") })
        }
        if (model.recent.isEmpty()) {
            RiffEmpty("No recently played tracks.")
        } else {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                model.recent.forEachIndexed { i, track ->
                    RiffTrackRow(
                        track = track,
                        onClick = { model.playList(model.recent, i) },
                        playing = model.currentId == track.id,
                        liked = model.likedIds.contains(track.id),
                        onLike = { model.toggleLike(track) },
                    )
                }
            }
        }
    }
}

// ----------------------------------------------------------------------- queue

@Composable
fun RiffQueueView(model: AppModel) {
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 32.dp)) {
        Row(Modifier.fillMaxWidth().padding(bottom = 24.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("Playback queue", color = Tokens.OnSurface, fontSize = 26.sp, fontWeight = FontWeight.Normal, modifier = Modifier.weight(1f))
            RiffOutlineButton("Clear queue", onClick = { model.clearQueue() })
        }
        if (model.queue.isEmpty()) {
            RiffEmpty("Queue is empty. Play a track to start.")
        } else {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                model.queue.forEachIndexed { i, q ->
                    RiffTrackRow(
                        track = Track(q.id, q.title, q.artist, durationMs = q.durationMs, art = q.art),
                        onClick = { model.playQueueIndex(i) },
                        index = i + 1,
                        playing = model.currentId == q.id,
                        liked = model.likedIds.contains(q.id),
                        onLike = { model.toggleLike(Track(q.id, q.title, q.artist, durationMs = q.durationMs, art = q.art)) },
                        onRemove = { model.removeFromQueue(i) },
                    )
                }
            }
        }
    }
}

// ------------------------------------------------------------ playlist detail

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun RiffSavedPlaylistView(model: AppModel) {
    val p = model.openPlaylist ?: run { RiffEmpty("Playlist not found"); return }
    var sort by remember(p.id) { mutableStateOf("Manual order") }
    var filter by remember(p.id) { mutableStateOf("") }
    var showAddLink by remember { mutableStateOf(false) }
    var showDelete by remember { mutableStateOf(false) }
    var editDesc by remember { mutableStateOf(false) }
    var linkText by remember { mutableStateOf("") }
    var descText by remember(p.id) { mutableStateOf(p.description ?: "") }

    val entries = model.playlistEntries.let { list ->
        when (sort) {
            "Date added (newest)" -> list.sortedByDescending { it.addedAt }
            "Date added (oldest)" -> list.sortedBy { it.addedAt }
            else -> list
        }
    }
    val shown = if (filter.isBlank()) entries else entries.filter {
        it.track.title.contains(filter, true) || it.track.artist.contains(filter, true)
    }
    val coverUrl = entries.firstOrNull()?.track?.art

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 32.dp)) {
        RiffIconButton(RiffIcons.back, onClick = { model.goBack() }, size = 36.dp, iconSize = 18.dp, bg = Tokens.Container)
        Spacer(Modifier.height(12.dp))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(22.dp)) {
            RiffArtwork(
                url = coverUrl, fallbackKey = "playlist:" + p.id + ":" + p.title,
                size = 170.dp, radius = 18.dp, iconSize = 44.dp,
            )
            Column(Modifier.weight(1f)) {
                Box(
                    Modifier.height(22.dp).clip(RoundedCornerShape(percent = 50)).background(Tokens.High).padding(horizontal = 10.dp),
                    contentAlignment = Alignment.Center,
                ) { Text("Playlist", color = Tokens.OnSurfaceVariant, fontSize = 11.sp, fontWeight = FontWeight.Medium) }
                Spacer(Modifier.height(6.dp))
                Text(p.title, color = Tokens.OnSurface, fontSize = 28.sp, fontWeight = FontWeight.Bold, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Spacer(Modifier.height(4.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        p.description?.takeIf { it.isNotBlank() } ?: "Add description...",
                        color = Tokens.Outline, fontSize = 13.sp, maxLines = 2, overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f, fill = false).clickable(
                            interactionSource = remember { MutableInteractionSource() }, indication = null,
                        ) { descText = p.description ?: ""; editDesc = true },
                    )
                }
                Spacer(Modifier.height(4.dp))
                Text("${entries.size} tracks", color = Tokens.Outline, fontSize = 12.sp)
                Spacer(Modifier.height(14.dp))
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    RiffDropdown(
                        options = listOf("Manual order", "Date added (newest)", "Date added (oldest)"),
                        selected = sort, onSelect = { sort = it }, width = 190.dp,
                    )
                    RiffPrimaryButton("Play", onClick = {
                        if (shown.isNotEmpty()) model.playPlaylistEntries(shown, 0)
                    }, icon = RiffIcons.play)
                    RiffOutlineButton("Download all", onClick = {
                        if (entries.isEmpty()) model.showToast("Playlist is empty")
                        else { entries.forEach { model.downloadTrack(it.track) }; model.showToast("Queued ${entries.size} download(s)") }
                    }, icon = RiffIcons.download)
                    RiffOutlineButton("Export as JSON", onClick = {
                        model.exportPlaylistJson(p.title, p.description, entries.map { it.track })
                    }, icon = RiffIcons.upload)
                    RiffOutlineButton("Add by link", onClick = { linkText = ""; showAddLink = true }, icon = RiffIcons.link)
                    RiffIconButton(RiffIcons.trash, onClick = { showDelete = true }, size = 36.dp, iconSize = 16.dp, tint = Tokens.Error, bg = Tokens.High)
                }
            }
        }
        Spacer(Modifier.height(20.dp))
        RiffSearchBox(
            value = filter, onValueChange = { filter = it }, placeholder = "Search in playlist...",
            modifier = Modifier.fillMaxWidth(), height = 40.dp, fontSize = 15, bg = Tokens.Container,
        )
        Spacer(Modifier.height(14.dp))
        if (model.playlistLoading && model.playlistEntries.isEmpty()) {
            DetailSkeleton()
        } else if (shown.isEmpty()) {
            RiffEmpty(if (model.playlistEntries.isEmpty()) "This playlist is empty. Add tracks by link or from any song's options." else "No matches in playlist")
        } else {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                shown.forEachIndexed { i, entry ->
                    val t = entry.track
                    RiffTrackRow(
                        track = t,
                        onClick = { model.playPlaylistEntries(shown, i) },
                        index = i + 1,
                        playing = model.currentId == t.id,
                        liked = model.likedIds.contains(t.id),
                        onLike = { model.toggleLike(t) },
                        onRemove = { model.removeFromPlaylist(p.id, entry.position) },
                    )
                }
            }
        }
    }

    RiffDialog(showAddLink, "Add track by link", { showAddLink = false }) {
        Text("Paste a YouTube / YouTube Music link or a video id.", color = Tokens.OnSurfaceVariant, fontSize = 13.sp)
        Spacer(Modifier.height(12.dp))
        RiffTextField(linkText, { linkText = it }, "https://music.youtube.com/watch?v=...", Modifier.fillMaxWidth())
        Spacer(Modifier.height(16.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            RiffPrimaryButton("Add", onClick = {
                if (linkText.isBlank()) { model.showToast("Paste a link first"); return@RiffPrimaryButton }
                model.addTrackByLink(linkText, p.id)
                showAddLink = false
            })
            RiffOutlineButton("Cancel", onClick = { showAddLink = false })
        }
    }

    RiffDialog(editDesc, "Playlist description", { editDesc = false }) {
        RiffTextField(descText, { descText = it }, "Add description...", Modifier.fillMaxWidth(), singleLine = false, minHeight = 90.dp)
        Spacer(Modifier.height(16.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            RiffPrimaryButton("Save", onClick = {
                model.updatePlaylist(p.id, p.title, descText.takeIf { it.isNotBlank() })
                model.openPlaylist = p.copy(description = descText.takeIf { it.isNotBlank() })
                editDesc = false
            })
            RiffOutlineButton("Cancel", onClick = { editDesc = false })
        }
    }

    RiffDialog(showDelete, "Delete playlist", { showDelete = false }) {
        Text("Delete \"${p.title}\"? This cannot be undone.", color = Tokens.OnSurfaceVariant, fontSize = 14.sp)
        Spacer(Modifier.height(16.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            RiffPrimaryButton("Delete", onClick = {
                model.deletePlaylist(p.id)
                showDelete = false
                model.resetTo("discover")
            })
            RiffOutlineButton("Cancel", onClick = { showDelete = false })
        }
    }
}

@Composable
fun RiffRemotePlaylistView(model: AppModel) {
    val detail = model.remotePlaylistDetail
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 32.dp)) {
        RiffIconButton(RiffIcons.back, onClick = { model.goBack() }, size = 36.dp, iconSize = 18.dp, bg = Tokens.Container)
        Spacer(Modifier.height(12.dp))
        if (model.detailLoading) {
            DetailSkeleton()
            return@Column
        }
        if (detail == null) {
            RiffEmpty(model.detailError ?: "Could not load playlist")
            return@Column
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(22.dp)) {
            RiffArtwork(url = detail.thumbnail, fallbackKey = "pl:" + detail.browseId, size = 170.dp, radius = 18.dp, iconSize = 44.dp)
            Column(Modifier.weight(1f)) {
                Box(
                    Modifier.height(22.dp).clip(RoundedCornerShape(percent = 50)).background(Tokens.High).padding(horizontal = 10.dp),
                    contentAlignment = Alignment.Center,
                ) { Text("Playlist", color = Tokens.OnSurfaceVariant, fontSize = 11.sp, fontWeight = FontWeight.Medium) }
                Spacer(Modifier.height(6.dp))
                Text(detail.title, color = Tokens.OnSurface, fontSize = 28.sp, fontWeight = FontWeight.Bold, maxLines = 2, overflow = TextOverflow.Ellipsis)
                detail.author?.let { Text(it, color = Tokens.OnSurfaceVariant, fontSize = 13.sp) }
                detail.description?.takeIf { it.isNotBlank() }?.let {
                    Spacer(Modifier.height(4.dp))
                    Text(it, color = Tokens.Outline, fontSize = 13.sp, maxLines = 3, overflow = TextOverflow.Ellipsis)
                }
                Spacer(Modifier.height(4.dp))
                Text("${detail.trackCount ?: detail.tracks.size} tracks", color = Tokens.Outline, fontSize = 12.sp)
                Spacer(Modifier.height(14.dp))
                RiffPrimaryButton("Play", onClick = {
                    if (detail.tracks.isNotEmpty()) model.playList(detail.tracks, 0)
                }, icon = RiffIcons.play)
            }
        }
        Spacer(Modifier.height(20.dp))
        if (detail.tracks.isEmpty()) {
            RiffEmpty("No tracks in this playlist")
        } else {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                detail.tracks.forEachIndexed { i, t ->
                    RiffTrackRow(
                        track = t,
                        onClick = { model.playList(detail.tracks, i) },
                        index = i + 1,
                        playing = model.currentId == t.id,
                        liked = model.likedIds.contains(t.id),
                        onLike = { model.toggleLike(t) },
                    )
                }
            }
        }
    }
}

// ----------------------------------------------------------------- album detail

@Composable
fun RiffAlbumView(model: AppModel) {
    val detail = model.albumDetail
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 32.dp)) {
        RiffIconButton(RiffIcons.back, onClick = { model.goBack() }, size = 36.dp, iconSize = 18.dp, bg = Tokens.Container)
        Spacer(Modifier.height(12.dp))
        if (model.detailLoading) {
            DetailSkeleton()
            return@Column
        }
        if (detail == null) {
            RiffEmpty(model.detailError ?: "Could not load album")
            return@Column
        }
        val settings = LocalRiffSettings.current
        val saved = model.savedAlbums.any { it.browseId == detail.browseId }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(24.dp)) {
            Column(Modifier.width(230.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                RiffArtwork(url = detail.thumbnail, fallbackKey = "album:" + detail.browseId, size = 230.dp, radius = 20.dp, iconSize = 48.dp)
                Spacer(Modifier.height(16.dp))
                Text(detail.title, color = Tokens.OnSurface, fontSize = 24.sp, fontWeight = FontWeight.Bold, textAlign = TextAlign.Center, maxLines = 3, overflow = TextOverflow.Ellipsis)
                Spacer(Modifier.height(6.dp))
                detail.artist?.let { artist ->
                    Text(
                        artist, color = Tokens.Primary, fontSize = 14.sp, fontWeight = FontWeight.Medium,
                        textAlign = TextAlign.Center, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.clickable(
                            interactionSource = remember { MutableInteractionSource() }, indication = null,
                        ) {
                            // No artist browse id on album detail; search the artist page name
                            model.showToast("Open the artist from Search to browse $artist")
                        },
                    )
                }
                Spacer(Modifier.height(6.dp))
                Text(
                    listOfNotNull(detail.albumType ?: "Album", detail.year, detail.trackCount?.let { "$it tracks" }).joinToString(" • "),
                    color = Tokens.Outline, fontSize = 12.sp, textAlign = TextAlign.Center,
                )
                Spacer(Modifier.height(12.dp))
                RiffIconButton(
                    icon = if (saved) RiffIcons.heartFilled else RiffIcons.heart,
                    onClick = {
                        val a = AlbumUi(detail.browseId, detail.title, detail.artist, detail.year, detail.thumbnail, detail.trackCount)
                        model.toggleSavedAlbum(a)
                        if (!saved && settings?.flag("likeAllAlbum", false) == true) {
                            detail.tracks.forEach { t -> if (!model.likedIds.contains(t.id)) model.toggleLike(t) }
                        }
                    },
                    size = 40.dp, iconSize = 20.dp,
                    tint = if (saved) Tokens.Primary else Tokens.OnSurfaceVariant,
                    bg = Tokens.Container,
                )
            }
            Column(Modifier.weight(1f)) {
                if (detail.tracks.isEmpty()) {
                    RiffEmpty("No tracks in this album")
                } else {
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        detail.tracks.forEachIndexed { i, t ->
                            RiffTrackRow(
                                track = t,
                                onClick = { model.playList(detail.tracks, i) },
                                index = i + 1,
                                playing = model.currentId == t.id,
                                liked = model.likedIds.contains(t.id),
                                onLike = { model.toggleLike(t) },
                            )
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------- artist detail

@Composable
fun RiffArtistView(model: AppModel) {
    val detail = model.artistDetail
    var tab by remember { mutableStateOf("tracks") }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 32.dp)) {
        if (model.detailLoading) {
            DetailSkeleton()
            return@Column
        }
        if (detail == null) {
            RiffEmpty(model.detailError ?: "Could not load artist")
            return@Column
        }
        Box(
            Modifier.fillMaxWidth().height(230.dp).clip(RoundedCornerShape(20.dp)),
        ) {
            RiffArtwork(
                url = detail.thumbnail, fallbackKey = "artist:" + detail.browseId,
                modifier = Modifier.fillMaxSize(), radius = 20.dp, iconSize = 56.dp,
            )
            Box(
                Modifier.matchParentSize().background(
                    Brush.verticalGradient(listOf(Color.Transparent, Color(0xCC0A0A0A), Color(0xF20A0A0A))),
                ),
            )
            RiffIconButton(
                RiffIcons.back, onClick = { model.goBack() },
                modifier = Modifier.align(Alignment.TopStart).padding(12.dp),
                size = 36.dp, iconSize = 18.dp, bg = Color.Black.copy(alpha = 0.35f),
            )
            Column(Modifier.align(Alignment.BottomStart).padding(20.dp)) {
                Text(detail.name, color = Color.White, fontSize = 32.sp, fontWeight = FontWeight.Bold, maxLines = 2, overflow = TextOverflow.Ellipsis)
                val fans = listOfNotNull(detail.monthlyListeners, detail.subscribers).joinToString(" • ")
                if (fans.isNotBlank()) {
                    Spacer(Modifier.height(4.dp))
                    Text(fans, color = Tokens.OnSurfaceVariant, fontSize = 13.sp)
                }
            }
            Row(
                Modifier.align(Alignment.BottomEnd).padding(16.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                RiffPrimaryButton("Follow", onClick = { model.showToast("Follow is not available in Core yet") })
                RiffOutlineButton("Block", onClick = { model.showToast("Block is not available in Core yet") })
            }
        }
        Spacer(Modifier.height(16.dp))
        detail.description?.takeIf { it.isNotBlank() }?.let {
            Text(it, color = Tokens.OnSurfaceVariant, fontSize = 13.sp, maxLines = 3, overflow = TextOverflow.Ellipsis)
            Spacer(Modifier.height(12.dp))
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            ArtistTab("Tracks", tab == "tracks", RiffIcons.musicList) { tab = "tracks" }
            ArtistTab("Albums", tab == "albums", RiffIcons.disc) { tab = "albums" }
        }
        Spacer(Modifier.height(16.dp))
        RiffPaneEnter(tab) {
        if (tab == "tracks") {
            Text("Popular Songs", color = Tokens.OnSurface, fontSize = 20.sp, fontWeight = FontWeight.Bold)
            Spacer(Modifier.height(10.dp))
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                detail.topSongs.forEachIndexed { i, t ->
                    RiffTrackRow(
                        track = t,
                        onClick = { model.playList(detail.topSongs, i) },
                        index = i + 1,
                        playing = model.currentId == t.id,
                        liked = model.likedIds.contains(t.id),
                        onLike = { model.toggleLike(t) },
                    )
                }
            }
        } else {
            Text("Albums", color = Tokens.OnSurface, fontSize = 20.sp, fontWeight = FontWeight.Bold)
            Spacer(Modifier.height(10.dp))
            @OptIn(ExperimentalLayoutApi::class)
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(16.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
                maxItemsInEachRow = 4,
            ) {
                (detail.albums + detail.singles).forEach { album ->
                    RiffAlbumCard(album, onClick = { model.openAlbum(album.browseId) }, width = 142.dp)
                }
            }
            if (detail.albums.isEmpty() && detail.singles.isEmpty()) {
                RiffEmpty("No albums")
            }
        }
        }
    }
}

@Composable
private fun ArtistTab(label: String, active: Boolean, icon: ImageVector, onClick: () -> Unit) {
    Row(
        Modifier
            .height(40.dp)
            .clip(RoundedCornerShape(percent = 50))
            .background(if (active) Tokens.SecondaryContainer else Color.Transparent)
            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, onClick = onClick)
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(icon, null, Modifier.size(16.dp), tint = if (active) Tokens.OnSecondaryContainer else Tokens.OnSurfaceVariant)
        Text(label, color = if (active) Tokens.OnSecondaryContainer else Tokens.OnSurfaceVariant, fontSize = 14.sp, fontWeight = if (active) FontWeight.Bold else FontWeight.Medium)
    }
}

@Composable
private fun HomeSkeleton() {
    Column(Modifier.fillMaxWidth()) {
        repeat(2) {
            RiffSkeleton(Modifier.width(180.dp).height(26.dp), RoundedCornerShape(8.dp))
            Spacer(Modifier.height(16.dp))
            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                repeat(6) {
                    Column(Modifier.width(148.dp)) {
                        RiffSkeleton(Modifier.size(148.dp), RoundedCornerShape(16.dp))
                        Spacer(Modifier.height(10.dp))
                        RiffSkeleton(Modifier.width(112.dp).height(14.dp), RoundedCornerShape(6.dp))
                        Spacer(Modifier.height(6.dp))
                        RiffSkeleton(Modifier.width(80.dp).height(12.dp), RoundedCornerShape(6.dp))
                    }
                }
            }
            Spacer(Modifier.height(28.dp))
        }
    }
}

@Composable
private fun DetailSkeleton() {
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(22.dp)) {
            RiffSkeleton(Modifier.size(180.dp), RoundedCornerShape(18.dp))
            Column(Modifier.weight(1f)) {
                RiffSkeleton(Modifier.width(84.dp).height(22.dp), RoundedCornerShape(11.dp))
                Spacer(Modifier.height(12.dp))
                RiffSkeleton(Modifier.width(280.dp).height(30.dp), RoundedCornerShape(8.dp))
                Spacer(Modifier.height(12.dp))
                RiffSkeleton(Modifier.width(160.dp).height(14.dp), RoundedCornerShape(6.dp))
                Spacer(Modifier.height(18.dp))
                RiffSkeleton(Modifier.width(120.dp).height(40.dp), RoundedCornerShape(28.dp))
            }
        }
        Spacer(Modifier.height(24.dp))
        repeat(7) {
            RiffSkeleton(Modifier.fillMaxWidth().height(58.dp), RoundedCornerShape(10.dp))
            Spacer(Modifier.height(8.dp))
        }
    }
}

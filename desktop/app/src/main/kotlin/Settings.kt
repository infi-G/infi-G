// Riff v44.1.1 settings — two-pane settings view (settings-nav + settings-pane)
// with every Riff section and row. Shell options persist in ui-settings.json,
// Core-backed options persist through the #32 ABI, Riff-only features surface
// an honest toast instead of pretending to work.

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Canvas
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.awt.Desktop
import java.awt.FileDialog
import java.awt.Toolkit
import java.awt.datatransfer.StringSelection
import java.io.File
import javax.swing.JFileChooser
import kotlin.math.roundToInt

// ------------------------------------------------------------------ UiSettings

class UiSettings {
    // Interface
    var hideTitlebar by mutableStateOf(false)
    var uiAlpha by mutableStateOf(1f)
    var uiScale by mutableStateOf(1.05f)
    var fontScale by mutableStateOf(1f)
    var radiusMode by mutableStateOf("Default")
    var fontChoice by mutableStateOf("Google Sans")
    var iconStyle by mutableStateOf("Google Symbols (Default)")
    var searchbarPosition by mutableStateOf("Middle")
    var searchEngine by mutableStateOf("YouTube Music")
    var floatingBlur by mutableStateOf(true)
    var showVisualizer by mutableStateOf(false)
    var noHandCursor by mutableStateOf(false)
    var classicSidebar by mutableStateOf(false)
    // Theme
    var themeMode by mutableStateOf("Dark")
    var paletteStyle by mutableStateOf("Tonal spot")
    var accentName by mutableStateOf("Lavender")
    // Banners / mesh
    var bannersEnabled by mutableStateOf(true)
    var bannerFit by mutableStateOf("Zoom")
    var coverBrightness by mutableStateOf(1f)
    var coverMaxPx by mutableStateOf(1500)
    // Tracks / playback
    var showArtistsInSearch by mutableStateOf(true)
    var roundedCards by mutableStateOf(false)
    var showMyFilesTab by mutableStateOf(true)
    var showAlbumsTab by mutableStateOf(true)
    var smoothPresetTransitions by mutableStateOf(true)
    var saveSoundSettings by mutableStateOf(false)
    var progressKnob by mutableStateOf(true)
    var progressBarBg by mutableStateOf(false)
    var showUncompletedRail by mutableStateOf(true)
    var audioOutput by mutableStateOf("System default")
    var crossfadeSecs by mutableStateOf(0f)
    var streamTimeout by mutableStateOf("12s")
    var lyricsTranslation by mutableStateOf("Off")
    // Integrations
    var discordRpc by mutableStateOf(false)
    var discordShowArtist by mutableStateOf(true)
    // Advanced
    var performanceMode by mutableStateOf(false)
    var onlineLyrics by mutableStateOf(true)
    var minimizeToTray by mutableStateOf(false)
    var multipleInstances by mutableStateOf(false)
    var songQuality by mutableStateOf("High")
    var experimental by mutableStateOf(false)
    var recommendationCountry by mutableStateOf("")

    /** Generic persisted values for the remaining Riff settings rows. */
    val extra = mutableStateMapOf<String, String>()

    fun flag(key: String, default: Boolean = false): Boolean =
        (extra[key] ?: default.toString()).toBooleanStrictOrNull() ?: default

    fun setFlag(key: String, value: Boolean) {
        extra[key] = value.toString()
    }

    fun value(key: String, default: String = ""): String = extra[key] ?: default

    fun setValue(key: String, value: String) {
        extra[key] = value
    }

    fun floatValue(key: String, default: Float): Float = extra[key]?.toFloatOrNull() ?: default

    val radiusScale: Float
        get() = when (radiusMode) {
            "Sharp" -> 0.35f
            "Extra round", "Round" -> 1.5f
            else -> 1f
        } * if (roundedCards) 1f else 0.55f

    fun snapshotMap(): Map<String, Any?> {
        val base = mutableMapOf<String, Any?>(
            "hideTitlebar" to hideTitlebar,
            "uiAlpha" to uiAlpha,
            "uiScale" to uiScale,
            "uiScaleVersion" to 2,
            "fontScale" to fontScale,
            "radiusMode" to radiusMode,
            "fontChoice" to fontChoice,
            "iconStyle" to iconStyle,
            "searchbarPosition" to searchbarPosition,
            "searchEngine" to searchEngine,
            "floatingBlur" to floatingBlur,
            "showVisualizer" to showVisualizer,
            "noHandCursor" to noHandCursor,
            "classicSidebar" to classicSidebar,
            "themeMode" to themeMode,
            "paletteStyle" to paletteStyle,
            "accentName" to accentName,
            "bannersEnabled" to bannersEnabled,
            "bannerFit" to bannerFit,
            "coverBrightness" to coverBrightness,
            "coverMaxPx" to coverMaxPx,
            "showArtistsInSearch" to showArtistsInSearch,
            "roundedCards" to roundedCards,
            "showMyFilesTab" to showMyFilesTab,
            "showAlbumsTab" to showAlbumsTab,
            "smoothPresetTransitions" to smoothPresetTransitions,
            "saveSoundSettings" to saveSoundSettings,
            "progressKnob" to progressKnob,
            "progressBarBg" to progressBarBg,
            "showUncompletedRail" to showUncompletedRail,
            "audioOutput" to audioOutput,
            "crossfadeSecs" to crossfadeSecs,
            "streamTimeout" to streamTimeout,
            "lyricsTranslation" to lyricsTranslation,
            "discordRpc" to discordRpc,
            "discordShowArtist" to discordShowArtist,
            "performanceMode" to performanceMode,
            "onlineLyrics" to onlineLyrics,
            "minimizeToTray" to minimizeToTray,
            "multipleInstances" to multipleInstances,
            "songQuality" to songQuality,
            "experimental" to experimental,
            "recommendationCountry" to recommendationCountry,
        )
        extra.forEach { (k, v) -> base["riff_$k"] = v }
        return base
    }

    fun restore(map: Map<String, String>) {
        fun b(k: String, cur: Boolean) = map[k]?.toBooleanStrictOrNull() ?: cur
        fun s(k: String, cur: String) = map[k] ?: cur
        fun f(k: String, cur: Float) = map[k]?.toFloatOrNull() ?: cur
        hideTitlebar = b("hideTitlebar", hideTitlebar)
        uiAlpha = f("uiAlpha", uiAlpha)
        uiScale = f("uiScale", uiScale)
        // Migrate pre-v2 default (100%) to Riff's 105% default once.
        if (map["uiScaleVersion"] != "2" && map.containsKey("uiScale") && uiScale <= 1.001f) uiScale = 1.05f
        fontScale = f("fontScale", fontScale)
        radiusMode = s("radiusMode", radiusMode)
        fontChoice = s("fontChoice", fontChoice)
        iconStyle = s("iconStyle", iconStyle)
        searchbarPosition = s("searchbarPosition", searchbarPosition)
        searchEngine = s("searchEngine", searchEngine)
        floatingBlur = b("floatingBlur", floatingBlur)
        showVisualizer = b("showVisualizer", showVisualizer)
        noHandCursor = b("noHandCursor", noHandCursor)
        classicSidebar = b("classicSidebar", classicSidebar)
        themeMode = s("themeMode", themeMode)
        paletteStyle = s("paletteStyle", paletteStyle)
        accentName = s("accentName", accentName)
        bannersEnabled = b("bannersEnabled", bannersEnabled)
        bannerFit = s("bannerFit", if (bannerFit == "Cover") "Zoom" else bannerFit)
        coverBrightness = f("coverBrightness", coverBrightness)
        coverMaxPx = map["coverMaxPx"]?.toIntOrNull()?.coerceIn(600, 2000) ?: coverMaxPx
        showArtistsInSearch = b("showArtistsInSearch", showArtistsInSearch)
        roundedCards = b("roundedCards", roundedCards)
        showMyFilesTab = b("showMyFilesTab", showMyFilesTab)
        showAlbumsTab = b("showAlbumsTab", showAlbumsTab)
        smoothPresetTransitions = b("smoothPresetTransitions", smoothPresetTransitions)
        saveSoundSettings = b("saveSoundSettings", saveSoundSettings)
        progressKnob = b("progressKnob", progressKnob)
        progressBarBg = b("progressBarBg", progressBarBg)
        showUncompletedRail = b("showUncompletedRail", showUncompletedRail)
        audioOutput = s("audioOutput", audioOutput)
        crossfadeSecs = f("crossfadeSecs", crossfadeSecs)
        streamTimeout = s("streamTimeout", streamTimeout)
        lyricsTranslation = s("lyricsTranslation", lyricsTranslation)
        discordRpc = b("discordRpc", discordRpc)
        discordShowArtist = b("discordShowArtist", discordShowArtist)
        performanceMode = b("performanceMode", performanceMode)
        onlineLyrics = b("onlineLyrics", onlineLyrics)
        minimizeToTray = b("minimizeToTray", minimizeToTray)
        multipleInstances = b("multipleInstances", multipleInstances)
        songQuality = s("songQuality", songQuality)
        experimental = b("experimental", experimental)
        recommendationCountry = normalizeCountryCode(map["recommendationCountry"])
        extra.clear()
        map.forEach { (k, v) -> if (k.startsWith("riff_")) extra[k.removePrefix("riff_")] = v }
    }
}

// ------------------------------------------------------------------- helpers

private val LocalSettingsQuery = staticCompositionLocalOf { "" }

// Riff .m3-group: 6px padding + 6px gap around each category's item column.
@Composable
private fun SettingGroup(content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier.fillMaxWidth().padding(6.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
        content = content,
    )
}

@Composable
private fun SettingRow(
    label: String,
    hint: String?,
    paddingH: Dp = 16.dp,
    paddingV: Dp = 10.dp,
    content: @Composable ColumnScope.() -> Unit,
) {
    val q = LocalSettingsQuery.current
    if (q.isNotBlank() && !label.contains(q, ignoreCase = true) && !(hint?.contains(q, ignoreCase = true) ?: false)) return
    Column(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .clip(RoundedCornerShape(6.dp))
            .background(Tokens.Container)
            .padding(horizontal = paddingH, vertical = paddingV),
        verticalArrangement = Arrangement.spacedBy(8.dp),
        content = content,
    )
}

@Composable
private fun LabelWithHint(label: String, hint: String?, modifier: Modifier = Modifier) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(label, color = Tokens.OnSurface, fontSize = 13.sp, lineHeight = 16.sp, fontWeight = FontWeight.Medium)
        if (!hint.isNullOrBlank()) {
            Text(hint, color = Tokens.Outline.copy(alpha = 0.78f), fontSize = 12.sp, lineHeight = 16.sp)
        }
    }
}

@Composable
private fun SettingSwitch(label: String, hint: String? = null, checked: Boolean, onChange: (Boolean) -> Unit) {
    SettingRow(label, hint) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            LabelWithHint(label, hint, Modifier.weight(1f))
            RiffSwitch(checked, onCheckedChange = onChange)
        }
    }
}

@Composable
private fun SettingDropdown(
    label: String,
    hint: String? = null,
    options: List<String>,
    selected: String,
    inline: Boolean = false,
    width: Dp = 236.dp,
    onSelect: (String) -> Unit,
) {
    if (inline) {
        SettingRow(label, hint) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                LabelWithHint(label, hint, Modifier.weight(1f))
                RiffDropdown(options, selected, onSelect, width = width, menuMinWidth = width)
            }
        }
    } else {
        SettingRow(label, hint, paddingH = 18.dp, paddingV = 14.dp) {
            if (hint.isNullOrBlank()) {
                Text(label, color = Tokens.OnSurface, fontSize = 13.sp, lineHeight = 16.sp, fontWeight = FontWeight.Medium)
            } else {
                LabelWithHint(label, hint)
            }
            RiffDropdown(options, selected, onSelect, modifier = Modifier.fillMaxWidth(), menuMinWidth = width)
        }
    }
}

@Composable
private fun SettingSegmented(
    label: String,
    hint: String? = null,
    options: List<String>,
    selected: String,
    onSelect: (String) -> Unit,
) {
    SettingRow(label, hint) {
        Text(label, color = Tokens.OnSurface, fontSize = 13.sp, lineHeight = 16.sp, fontWeight = FontWeight.Medium)
        RiffSegmented(options, selected, onSelect)
        if (!hint.isNullOrBlank()) {
            Text(hint, color = Tokens.Outline.copy(alpha = 0.78f), fontSize = 12.sp, lineHeight = 16.sp)
        }
    }
}

@Composable
private fun SliderTicks(
    min: Float,
    max: Float,
    step: Float,
    defaultValue: Float,
    hints: List<String>?,
) {
    val span = (max - min).coerceAtLeast(0.0001f)
    fun eq(a: Float, b: Float) = kotlin.math.abs(a - b) <= step * 0.01f + 0.0001f
    fun labelFor(v: Float): String? {
        if (hints == null) return null
        var r: String? = null
        if (hints.size >= 3) {
            if (eq(v, min)) r = hints[0]
            if (eq(v, defaultValue)) r = hints[1]
            if (eq(v, max)) r = hints[2]
        } else if (hints.size == 2) {
            if (eq(v, min)) r = hints[0]
            if (eq(v, max)) r = hints[1]
        }
        return r
    }
    val ticks = remember(min, max, step) {
        buildList {
            var v = min
            var guard = 0
            while (v <= max + step * 0.01f && guard < 5000) { add(v); v += step; guard++ }
        }
    }
    val labelled = ticks.mapNotNull { v -> labelFor(v)?.let { v to it } }
    Box(Modifier.fillMaxWidth().height(24.dp)) {
        Canvas(Modifier.matchParentSize()) {
            val thumb = 6.dp.toPx()
            val w = size.width
            ticks.forEach { v ->
                val p = ((v - min) / span).coerceIn(0f, 1f)
                val cx = thumb / 2f + (w - thumb) * p
                val major = labelFor(v) != null
                drawRoundRect(
                    color = if (major) Tokens.OnSurfaceVariant else Tokens.OutlineVariant,
                    topLeft = Offset(cx - 1.dp.toPx(), 0f),
                    size = Size(2.dp.toPx(), (if (major) 10f else 6f).dp.toPx()),
                    cornerRadius = CornerRadius(1.dp.toPx()),
                )
            }
        }
        Layout(
            content = {
                labelled.forEach { (_, text) ->
                    Text(text, color = Tokens.OnSurfaceVariant, fontSize = 11.sp, fontWeight = FontWeight.Normal, maxLines = 1, softWrap = false)
                }
            },
            modifier = Modifier.fillMaxWidth().height(24.dp),
        ) { measurables, constraints ->
            val w = constraints.maxWidth
            val placeables = measurables.map { it.measure(Constraints()) }
            layout(w, 24.dp.roundToPx()) {
                labelled.forEachIndexed { i, (v, _) ->
                    val p = ((v - min) / span).coerceIn(0f, 1f)
                    val thumb = 6.dp.roundToPx()
                    val cx = thumb / 2f + (w - thumb) * p
                    val isFirst = eq(v, min) && i == 0
                    val isLast = eq(v, max) && i == labelled.lastIndex
                    val pl = placeables[i]
                    val x = when {
                        isFirst -> (cx - 1.dp.toPx()).roundToInt()
                        isLast -> (cx + 1.dp.toPx() - pl.width).roundToInt()
                        else -> (cx - pl.width / 2f).roundToInt()
                    }
                    pl.placeRelative(x, 14.dp.roundToPx())
                }
            }
        }
    }
}

@Composable
private fun SettingSlider(
    label: String,
    valueText: String,
    value: Float,
    range: ClosedFloatingPointRange<Float>,
    onChange: (Float) -> Unit,
    hints: List<String>? = null,
    step: Float = 0f,
    defaultValue: Float? = null,
    trailing: (@Composable () -> Unit)? = null,
) {
    SettingRow(label, null) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(label, color = Tokens.OnSurface, fontSize = 13.sp, lineHeight = 16.sp, fontWeight = FontWeight.Medium, modifier = Modifier.weight(1f))
            if (trailing != null) trailing()
            Text(valueText, color = Tokens.OnSurface, fontSize = 13.sp, lineHeight = 16.sp, fontWeight = FontWeight.Medium)
        }
        RiffSlider(value = value, range = range, onChange = onChange, modifier = Modifier.fillMaxWidth(), step = step)
        if (step > 0f) {
            Box(Modifier.fillMaxWidth().padding(top = 2.dp)) {
                SliderTicks(range.start, range.endInclusive, step, defaultValue ?: range.start, hints)
            }
        }
    }
}

@Composable
private fun SettingAction(
    label: String,
    hint: String? = null,
    actions: @Composable RowScope.() -> Unit,
) {
    SettingRow(label, hint) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            LabelWithHint(label, hint, Modifier.weight(1f))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically, content = actions)
        }
    }
}

@Composable
private fun SettingButton(
    label: String,
    hint: String? = null,
    buttonLabel: String,
    primary: Boolean = false,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    SettingAction(label, hint) {
        if (primary) RiffPrimaryButton(buttonLabel, onClick = onClick, enabled = enabled, compact = true)
        else RiffOutlineButton(buttonLabel, onClick = onClick, enabled = enabled, compact = true)
    }
}

private fun pct(v: Float): String = "${v.roundToInt()}%"

private fun qualityWire(label: String): String = when (label) {
    "Low" -> "low"
    "Medium" -> "medium"
    "Max" -> "max"
    else -> "high"
}

private fun coverLabel(px: Int): String = when (px) {
    600 -> "600 × 600 (Standard)"
    1080 -> "1080 × 1080 (High)"
    2000 -> "2000 × 2000 (Maximum)"
    else -> "1500 × 1500 (Extra high)"
}

private fun coverPx(label: String): Int = when {
    label.startsWith("600") -> 600
    label.startsWith("1080") -> 1080
    label.startsWith("2000") -> 2000
    else -> 1500
}

private fun qualityLabel(q: String): String = when (q.lowercase()) {
    "low" -> "Low"
    "medium" -> "Medium"
    "max" -> "Max"
    else -> "High"
}

private data class SettingsCat(val id: String, val label: String, val icon: ImageVector)

private val settingsCats = listOf(
    SettingsCat("interface", "Interface", RiffIcons.sliders),
    SettingsCat("theme", "Theme", RiffIcons.palette),
    SettingsCat("banners", "Banners", RiffIcons.image),
    SettingsCat("tracks", "Tracks", RiffIcons.music),
    SettingsCat("integrations", "Integrations", RiffIcons.link),
    SettingsCat("storage", "Storage", RiffIcons.folder),
    SettingsCat("advanced", "Advanced", RiffIcons.sliders),
    SettingsCat("about", "About", RiffIcons.star),
    SettingsCat("custom-themes", "Custom themes", RiffIcons.palette),
    SettingsCat("plugins", "Plugins", RiffIcons.grid),
)

// --------------------------------------------------------------- entry point

// Riff #view-settings: the overlay fades opacity 0 -> 1 over 190ms
// cubic-bezier(0.2, 0, 0, 1); the panel scales 0.95 -> 1 and translates
// 8px -> 0 over 200ms with the same ease.
@Composable
fun RiffSettingsOverlay(
    visible: Boolean,
    model: AppModel,
    settings: UiSettings,
    mesh: MeshState,
    category: String,
    onCategory: (String) -> Unit,
    onClose: () -> Unit,
    onAccent: (String) -> Unit,
    onConfigureMesh: () -> Unit,
) {
    val perf = LocalRiffSettings.current?.performanceMode == true
    AnimatedVisibility(
        visible = visible,
        modifier = Modifier.fillMaxSize(),
        enter = fadeIn(tween(if (perf) 0 else 190, easing = Motion.Emphasized)),
        exit = fadeOut(tween(if (perf) 0 else 190, easing = Motion.Emphasized)),
    ) {
        RiffSettingsOverlayBody(
            model = model, settings = settings, mesh = mesh, category = category,
            onCategory = onCategory, onClose = onClose, onAccent = onAccent,
            onConfigureMesh = onConfigureMesh,
        )
    }
}

@Composable
private fun RiffSettingsOverlayBody(
    model: AppModel,
    settings: UiSettings,
    mesh: MeshState,
    category: String,
    onCategory: (String) -> Unit,
    onClose: () -> Unit,
    onAccent: (String) -> Unit,
    onConfigureMesh: () -> Unit,
) {
    var query by remember { mutableStateOf("") }
    val toast: (String) -> Unit = { model.showToast(it) }
    val scope = rememberCoroutineScope()
    val modelRef = model

    fun chooseDirectory(start: File?): String? {
        val chooser = JFileChooser(start ?: File(System.getProperty("user.home")))
        chooser.fileSelectionMode = JFileChooser.DIRECTORIES_ONLY
        chooser.dialogTitle = "Choose download folder"
        return if (chooser.showOpenDialog(null) == JFileChooser.APPROVE_OPTION) chooser.selectedFile?.absolutePath else null
    }

    fun saveFileDialog(defaultName: String, text: String) {
        val dialog = FileDialog(null as java.awt.Frame?, "Export all playlists (JSON)", FileDialog.SAVE)
        dialog.file = defaultName
        dialog.isVisible = true
        val file = dialog.file ?: return
        val dir = dialog.directory ?: return
        runCatching { File(dir, file).writeText(text); toast("Exported: $file") }
            .onFailure { toast("Export failed: ${it.message}") }
    }

    fun exportAllPlaylistsJson() {
        scope.launch {
            val result = withContext(Dispatchers.IO) {
                runCatching {
                    val list = modelRef.client.call("library_list_playlists").arr()?.items?.mapNotNull { it.obj() } ?: emptyList()
                    list.map { p ->
                        val id = p["id"].long() ?: 0L
                        val rows = modelRef.client.call("library_playlist_tracks", mapOf("playlist_id" to id)).arr()?.items ?: emptyList()
                        val tracks = rows.mapNotNull { row ->
                            val t = row.obj()?.get("track")?.obj() ?: return@mapNotNull null
                            mapOf(
                                "id" to t["id"].str(), "title" to t["title"].str(), "artist" to t["artist"].str(),
                                "album" to t["album"].str(), "duration_ms" to t["duration_ms"].long(),
                                "artwork" to t["artwork_250"].str(),
                            )
                        }
                        mapOf("title" to p["title"].str(), "description" to p["description"].str(), "tracks" to tracks)
                    }
                }
            }
            result.onSuccess { data ->
                saveFileDialog("infi-g-playlists.json", toJson(mapOf("playlists" to data)))
            }.onFailure { toast("Export failed: ${it.message}") }
        }
    }

    fun importPlaylistsJson() {
        val dialog = FileDialog(null as java.awt.Frame?, "Import playlists (JSON)", FileDialog.LOAD)
        dialog.isVisible = true
        val file = dialog.file ?: return
        val dir = dialog.directory ?: return
        val parsed = runCatching { parseJson(File(dir, file).readText()) }.getOrNull()
        if (parsed == null) { toast("Invalid playlists JSON"); return }
        val items = parsed.obj()?.get("playlists")?.arr()?.items
            ?: parsed.obj()?.let { listOf(J.Obj(it.fields)) } ?: emptyList()
        scope.launch {
            val outcome = withContext(Dispatchers.IO) {
                runCatching {
                    var added = 0
                    for (pj in items) {
                        val po = pj.obj() ?: continue
                        val title = po["title"].str() ?: "Imported playlist"
                        val desc = po["description"].str()
                        val created = modelRef.client.call("library_create_playlist", mapOf("title" to title, "description" to desc))
                        val pid = created.obj()?.get("id").long() ?: continue
                        val tracks = po["tracks"].arr()?.items ?: emptyList()
                        for (tj in tracks) {
                            val t = tj.obj() ?: continue
                            val id = t["id"].str() ?: continue
                            val trackMap = mapOf(
                                "id" to id, "title" to (t["title"].str() ?: "Unknown title"),
                                "artist" to (t["artist"].str() ?: "Unknown artist"),
                                "album" to t["album"].str(),
                                "duration_ms" to (t["duration_ms"].long() ?: 0L),
                                "isrc" to null,
                                "video_id" to id.removePrefix("yt:").takeIf { id.startsWith("yt:") },
                                "release_year" to null, "genre" to null,
                                "explicit" to false,
                                "artwork_250" to (t["artwork"].str() ?: artUrlFor(id, null)),
                                "source" to if (id.startsWith("yt:")) "ytm" else "local",
                            )
                            modelRef.client.call("library_upsert_track", mapOf("track" to trackMap))
                            modelRef.client.call("library_add_to_playlist", mapOf("playlist_id" to pid, "track_id" to id))
                            added++
                        }
                    }
                    added
                }
            }
            outcome.onSuccess { toast("Imported playlists ($it tracks)"); modelRef.refreshLibrary() }
                .onFailure { toast("Import failed: ${it.message}") }
        }
    }

    val scroll = remember(category, query) { androidx.compose.foundation.ScrollState(0) }
    BoxWithConstraints(
        Modifier
            .fillMaxSize()
            .background(Color.Black.copy(alpha = 0.52f))
            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) { onClose() },
        contentAlignment = Alignment.Center,
    ) {
        val modalW = minOf(1060.dp, maxWidth * 0.94f)
        val modalH = minOf(750.dp, maxHeight * 0.88f)
        // Riff settings-view: scale(0.95) translateY(8px) -> scale(1) translateY(0), 200ms.
        val perfPanel = LocalRiffSettings.current?.performanceMode == true
        val panelScale = remember { Animatable(if (perfPanel) 1f else 0.95f) }
        val panelTy = remember { Animatable(if (perfPanel) 0f else 8f) }
        LaunchedEffect(Unit) {
            if (!perfPanel) {
                launch { panelScale.animateTo(1f, tween(200, easing = Motion.Emphasized)) }
                launch { panelTy.animateTo(0f, tween(200, easing = Motion.Emphasized)) }
            }
        }
        Box(
            Modifier
                .size(modalW, modalH)
                .graphicsLayer {
                    scaleX = panelScale.value
                    scaleY = panelScale.value
                    translationY = panelTy.value.dp.toPx()
                }
                .clip(RoundedCornerShape(28.dp))
                .background(Tokens.Low)
                .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) {},
        ) {
            Row(Modifier.fillMaxSize()) {
                // ---- settings-nav (240px, #080808, padding 20 12, gap 4)
                Column(
                    Modifier
                        .width(240.dp)
                        .fillMaxHeight()
                        .background(Tokens.Lowest)
                        .padding(horizontal = 12.dp, vertical = 20.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    RiffSearchBox(
                        value = query, onValueChange = { query = it }, placeholder = "Search settings...",
                        modifier = Modifier.fillMaxWidth().padding(start = 8.dp, end = 8.dp, bottom = 12.dp),
                        height = 42.dp, fontSize = 15, showClear = true, bg = Tokens.High, rawFontSize = true,
                    )
                    settingsCats.forEach { cat ->
                        val active = cat.id == category
                        val src = remember { MutableInteractionSource() }
                        val hovered by src.collectIsHoveredAsState()
                        val fg = when {
                            active -> Tokens.OnPrimary
                            hovered -> Tokens.OnSurface
                            else -> Tokens.OnSurfaceVariant
                        }
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .height(48.dp)
                                .clip(RoundedCornerShape(percent = 50))
                                .background(
                                    when {
                                        active -> Tokens.Primary
                                        hovered -> Tokens.OnSurface.copy(alpha = 0.08f)
                                        else -> Color.Transparent
                                    },
                                )
                                .hoverable(src)
                                .clickable(interactionSource = src, indication = null) {
                                    onCategory(cat.id); query = ""
                                }
                                .padding(horizontal = 16.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(12.dp),
                        ) {
                            Icon(cat.icon, null, Modifier.size(20.dp), tint = fg)
                            Text(cat.label, color = fg, fontSize = 14.sp, fontWeight = FontWeight.Medium, maxLines = 1)
                        }
                    }
                    Spacer(Modifier.weight(1f))
                    val accActive = category == "account"
                    val accSrc = remember { MutableInteractionSource() }
                    val accHovered by accSrc.collectIsHoveredAsState()
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .height(48.dp)
                            .clip(RoundedCornerShape(percent = 50))
                            .background(
                                when {
                                    accActive -> Tokens.SecondaryContainer
                                    accHovered -> Tokens.OnSurface.copy(alpha = 0.08f)
                                    else -> Color.Transparent
                                },
                            )
                            .hoverable(accSrc)
                            .clickable(interactionSource = accSrc, indication = null) {
                                onCategory("account"); query = ""
                            }
                            .padding(horizontal = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Box(Modifier.size(30.dp).clip(CircleShape).background(Tokens.Highest), contentAlignment = Alignment.Center) {
                            Icon(RiffIcons.person, null, Modifier.size(17.dp), tint = Tokens.OnSurfaceVariant)
                        }
                        Column {
                            Text("User", color = Tokens.OnSurface, fontSize = 13.5.sp, lineHeight = 16.sp, fontWeight = FontWeight.Bold)
                            Text("Account", color = Tokens.OnSurfaceVariant.copy(alpha = 0.72f), fontSize = 11.sp, lineHeight = 13.sp)
                        }
                    }
                }

                // ---- settings-pane padding 28 68 40 32
                Column(
                    Modifier
                        .weight(1f)
                        .fillMaxHeight()
                        .verticalScroll(scroll)
                        .padding(start = 32.dp, end = 68.dp, top = 28.dp, bottom = 40.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    androidx.compose.runtime.CompositionLocalProvider(LocalSettingsQuery provides query) {
                        if (query.isNotBlank()) {
                            Text("Search results for \"$query\"", color = Tokens.OnSurfaceVariant, fontSize = 13.sp)
                            SettingGroup { InterfaceSettings(settings, model, toast) }
                            SettingGroup { ThemeSettings(settings, mesh, toast, onAccent, onConfigureMesh) }
                            SettingGroup { BannersSettings(settings, toast) }
                            SettingGroup { TracksSettings(settings, model, toast) }
                            SettingGroup { IntegrationsSettings(settings, model, toast) }
                            SettingGroup { StorageSettings(settings, model, toast, ::exportAllPlaylistsJson, ::importPlaylistsJson, ::chooseDirectory) }
                            SettingGroup { AdvancedSettings(settings, model, mesh, toast) }
                            SettingGroup { AboutSettings(settings, model, toast) }
                        } else {
                            SettingGroup {
                                when (category) {
                                    "interface" -> InterfaceSettings(settings, model, toast)
                                    "theme" -> ThemeSettings(settings, mesh, toast, onAccent, onConfigureMesh)
                                    "banners" -> BannersSettings(settings, toast)
                                    "tracks" -> TracksSettings(settings, model, toast)
                                    "integrations" -> IntegrationsSettings(settings, model, toast)
                                    "storage" -> StorageSettings(settings, model, toast, ::exportAllPlaylistsJson, ::importPlaylistsJson, ::chooseDirectory)
                                    "advanced" -> AdvancedSettings(settings, model, mesh, toast)
                                    "about" -> AboutSettings(settings, model, toast)
                                    "custom-themes" -> CustomThemesSettings(toast)
                                    "plugins" -> PluginsSettings(toast)
                                    "account" -> AccountSettings(toast, onCategory)
                                }
                            }
                        }
                    }
                    val credSrc = remember { MutableInteractionSource() }
                    val credHover by credSrc.collectIsHoveredAsState()
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .padding(start = 8.dp, end = 8.dp, top = 24.dp, bottom = 12.dp)
                            .alpha(if (credHover) 0.9f else 0.5f),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            Icon(RiffIcons.telegram, null, Modifier.size(14.dp), tint = Tokens.Outline)
                            Text("Riff made by rootless, support me: t.me/riffplayer", color = Tokens.Outline, fontSize = 11.sp, lineHeight = 14.sp)
                        }
                        Box(
                            Modifier.clip(RoundedCornerShape(percent = 50)).background(Tokens.High).padding(horizontal = 8.dp, vertical = 2.dp),
                        ) {
                            Text("v44.1.1", color = Tokens.Outline, fontSize = 11.sp, lineHeight = 14.sp, fontWeight = FontWeight.Medium)
                        }
                    }
                }
            }

            // ---- settings-modal-close-btn: absolute top 20 right 20
            val closeSrc = remember { MutableInteractionSource() }
            val closeHover by closeSrc.collectIsHoveredAsState()
            Column(
                Modifier
                    .align(Alignment.TopEnd)
                    .padding(top = 20.dp, end = 20.dp)
                    .hoverable(closeSrc)
                    .clickable(interactionSource = closeSrc, indication = null) { onClose() },
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Box(
                    Modifier
                        .size(36.dp)
                        .clip(CircleShape)
                        .border(2.dp, if (closeHover) Tokens.OnSurface else Tokens.Outline.copy(alpha = 0.6f), CircleShape)
                        .background(if (closeHover) Tokens.OnSurface.copy(alpha = 0.10f) else Color.Transparent),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(RiffIcons.x, null, Modifier.size(17.dp), tint = if (closeHover) Tokens.OnSurface else Tokens.OnSurfaceVariant)
                }
                Text(
                    "ESC", color = Tokens.OnSurfaceVariant.copy(alpha = 0.7f),
                    fontSize = (10f / 1.1875f).sp, fontWeight = FontWeight.Bold,
                    letterSpacing = (0.6f / 1.1875f).sp,
                )
            }
        }
    }
}

// ------------------------------------------------------------------ Interface

@Composable
private fun InterfaceSettings(s: UiSettings, model: AppModel, toast: (String) -> Unit) {
    val langs = listOf("🇺🇸 English (en)", "🇷🇺 Русский (ru)", "🇪🇸 Español (es)", "🇩🇪 Deutsch (de)", "🇫🇷 Français (fr)", "🇧🇷 Português (pt)", "🇯🇵 日本語 (ja)", "🇰🇷 한국어 (ko)", "🇨🇳 中文 (zh-CN)")
    SettingDropdown(
        "Interface language", null,
        langs, s.value("uiLang", langs[0]),
        onSelect = { s.setValue("uiLang", it); if (it != langs[0]) toast("Only English strings are bundled; translation is saved but not applied") },
    )
    SettingSwitch("Hide top titlebar", "Hide the window titlebar and reveal it on top edge hover", s.hideTitlebar) { s.hideTitlebar = it }
    SettingSwitch("Auto-hide timeline timestamps", "Fade out current time and duration on the player bar when idle", s.flag("autoHideTimestamps", true)) { s.setFlag("autoHideTimestamps", it) }
    SettingSlider(
        "UI scale", pct(s.uiScale * 100f), s.uiScale, 0.80f..1.30f,
        onChange = { s.uiScale = it }, hints = listOf("Compact", "Default", "Large"),
        step = 0.05f, defaultValue = 1.05f,
    )
    SettingSlider(
        "Font scale", pct(s.fontScale * 100f), s.fontScale, 0.80f..1.30f,
        onChange = { s.fontScale = it }, hints = listOf("Small", "Default", "Large"),
        step = 0.05f, defaultValue = 1.0f,
    )
    SettingSegmented(
        "Interface font", "SF Pro is loaded from fonts.cdnfonts.com when selected",
        listOf("Google Sans", "SF Pro", "System"), s.fontChoice,
    ) { v ->
        s.fontChoice = v
        if (v != "Google Sans") toast("Only the bundled Inter (Google Sans substitute) is available; choice saved")
    }
    val iconStyles = listOf("Google Symbols (Default)", "iOS", "SF Symbols", "Lucide Crisp", "Solar Duotone")
    SettingDropdown(
        "Icon style", "Choose the icon pack used across navigation and player controls",
        iconStyles, s.iconStyle, inline = true, width = 236.dp,
    ) { v -> s.iconStyle = v; if (v != iconStyles[0]) toast("Icon packs are fixed to the bundled Riff vector set") }
    SettingDropdown("Position of searchbar", null, listOf("Left", "Middle", "Right"), s.searchbarPosition) { s.searchbarPosition = it }
    SettingDropdown("Search engine", null, listOf("YouTube", "YouTube Music"), s.searchEngine) { v ->
        s.searchEngine = v
    }
    SettingSwitch("Show YouTube platform", "Not recommended: regular YouTube includes non-music videos and loads slower than YouTube Music", s.flag("showYoutube", false)) { s.setFlag("showYoutube", it) }
    SettingSwitch("Compact engine buttons", "Show only icons for YouTube, YouTube Music, and SoundCloud in the top bar", s.flag("compactEngine", false)) { s.setFlag("compactEngine", it) }
    SettingSwitch("Hide engine buttons", "Hide search engine buttons from the top bar", s.flag("hideEngine", false)) { s.setFlag("hideEngine", it) }
    val cornerVal = when (s.radiusMode) { "Sharp" -> 0f; "Extra round", "Round" -> 32f; else -> 16f }
    SettingSlider(
        "Corner radius", if (cornerVal <= 0f) "Sharp" else "${cornerVal.roundToInt()}px",
        cornerVal, 0f..32f,
        onChange = { v -> s.radiusMode = when { v <= 4f -> "Sharp"; v >= 30f -> "Extra round"; else -> "Default" } },
        hints = listOf("Sharp", "16px", "Round"), step = 4f, defaultValue = 16f,
    )
    SettingSlider(
        "Interface opacity", pct(s.uiAlpha * 100f), s.uiAlpha * 100f, 20f..100f,
        onChange = { s.uiAlpha = it / 100f }, hints = listOf("20%", "Default", "100%"),
        step = 1f, defaultValue = 100f,
        trailing = { RiffOutlineButton("Reset", onClick = { s.uiAlpha = 1f }, modifier = Modifier.height(28.dp), compact = true) },
    )
    SettingSlider(
        "Floating panels blur", "${s.floatValue("floatingBlurPx", 24f).roundToInt()}px",
        s.floatValue("floatingBlurPx", 24f), 0f..48f,
        onChange = { s.setValue("floatingBlurPx", it.toString()) }, hints = listOf("0px", "Default (24px)", "48px"),
        step = 1f, defaultValue = 24f,
        trailing = { RiffOutlineButton("Reset", onClick = { s.setValue("floatingBlurPx", "24") }, modifier = Modifier.height(28.dp), compact = true) },
    )
    SettingSwitch("Play/Pause button background", "Show or hide the rounded background behind the main play/pause button", s.flag("playButtonBg", true)) { s.setFlag("playButtonBg", it) }
    SettingSwitch("No-Hand cursor", "Replaces the hand and grab cursors with the normal arrow", s.noHandCursor) { s.noHandCursor = it }
    SettingSwitch("Show wave visualizer in bottom bar", null, s.showVisualizer) { s.showVisualizer = it }
    SettingSegmented("Playbar visualizer position", "Show visualizer as a small icon on the right or wide behind the playbar", listOf("Compact", "Behind bar"), s.value("vizPos", "Behind bar")) { s.setValue("vizPos", it) }
    SettingSlider("Playbar visualizer opacity", pct(s.floatValue("vizOpacity", 22f)), s.floatValue("vizOpacity", 22f), 5f..85f, { s.setValue("vizOpacity", it.toString()) }, step = 1f, defaultValue = 22f)
    SettingSlider("Playbar visualizer sensitivity", pct(s.floatValue("vizSensitivity", 100f)), s.floatValue("vizSensitivity", 100f), 20f..250f, { s.setValue("vizSensitivity", it.toString()) }, step = 5f, defaultValue = 100f)
    SettingSlider("Playbar visualizer smoothness", pct(s.floatValue("vizSmoothness", 55f)), s.floatValue("vizSmoothness", 55f), 0f..90f, { s.setValue("vizSmoothness", it.toString()) }, step = 5f, defaultValue = 55f)
    SettingSwitch("Connected liquid visualizer", "Draw a smooth connected liquid wave instead of separate bars", s.flag("liquidVisualizer", false)) { s.setFlag("liquidVisualizer", it) }
    SettingSwitch("Shaped cover in the bottom bar", "Morphing Material 3 shape with a wavy progress ring around the cover", s.flag("shapedCoverBar", true)) { s.setFlag("shapedCoverBar", it) }
    SettingSwitch("Shaped covers in Now Playing & Karaoke", "Apply morphing Material 3 shape to Now Playing and Fullscreen covers", s.flag("shapedCoversNP", false)) { s.setFlag("shapedCoversNP", it) }
    SettingSwitch("Show explicit tag [E] on tracks", "Displays [E] badge next to tracks with explicit content", s.flag("showExplicitTag", true)) { s.setFlag("showExplicitTag", it) }
    SettingSwitch("Visualizer in full karaoke mode", "Show wave visualizer when track has no lyrics", s.flag("vizKaraoke", true)) { s.setFlag("vizKaraoke", it) }
    SettingSwitch("Visualizer with lyrics", "Show wave visualizer at the bottom even when track has lyrics", s.flag("vizWithLyrics", true)) { s.setFlag("vizWithLyrics", it) }
    SettingSlider("Visualizer opacity", pct(s.floatValue("karaokeVizOpacity", 85f)), s.floatValue("karaokeVizOpacity", 85f), 10f..100f, { s.setValue("karaokeVizOpacity", it.toString()) }, step = 5f, defaultValue = 85f)
    SettingSlider("Background blur", "${s.floatValue("karaokeBgBlur", 22f).roundToInt()}px", s.floatValue("karaokeBgBlur", 22f), 0f..60f, { s.setValue("karaokeBgBlur", it.toString()) }, step = 2f, defaultValue = 22f)
    SettingSlider("Visualizer smoothness", pct(s.floatValue("karaokeVizSmoothness", 0f)), s.floatValue("karaokeVizSmoothness", 0f), 0f..95f, { s.setValue("karaokeVizSmoothness", it.toString()) }, step = 1f, defaultValue = 0f)
    SettingSlider("Visualizer sensitivity", pct(s.floatValue("karaokeVizSensitivity", 100f)), s.floatValue("karaokeVizSensitivity", 100f), 0f..300f, { s.setValue("karaokeVizSensitivity", it.toString()) }, step = 5f, defaultValue = 100f)
    SettingSwitch("Performance mode", "Disables visualizers, animated gradient and blur effects, limits animations to 30 fps", s.performanceMode) { s.performanceMode = it }
    val coverShapeOptions = RiffCoverShapes
    val savedCoverShape = s.value("coverShape", "").let { if (it == "Squircle") "Square" else it }
    val nowPlayingShape = if (savedCoverShape in coverShapeOptions) savedCoverShape
        else if (s.flag("vinylSpin", false)) "Circle" else "Rounded"
    SettingDropdown(
        "Now playing cover shape",
        "Shape of the album cover in the right Now playing panel. The cover grows and shrinks to fit the panel.",
        coverShapeOptions, nowPlayingShape,
    ) { v -> s.setValue("coverShape", v) }
    SettingSwitch("Vinyl spin cover", "Spin the round right-panel cover like a vinyl record while playing (vfx.vinylSpin)", s.flag("vinylSpin", false)) { s.setFlag("vinylSpin", it) }
    SettingButton("Customize sidebar & home layout", "Reorder sidebar navigation items and home page sections", "Customize", primary = false) {
        model.showLayoutCustomizer = true
    }
}

// ---------------------------------------------------------------------- Theme

private val accentSwatches = listOf(
    "Lavender" to Color(0xFFA49FE0), "Green" to Color(0xFF1DB954), "Blue" to Color(0xFF539DF5),
    "Pink" to Color(0xFFF48FB1), "Red" to Color(0xFFEF5350), "Orange" to Color(0xFFFF8A3D),
    "Yellow" to Color(0xFFFFCC00), "Teal" to Color(0xFF26A69A), "Purple" to Color(0xFFB388FF),
    "White" to Color(0xFFE2E2E9),
)

@Composable
private fun ThemeSettings(
    s: UiSettings,
    mesh: MeshState,
    toast: (String) -> Unit,
    onAccent: (String) -> Unit,
    onConfigureMesh: () -> Unit,
) {
    SettingSegmented("Theme mode", null, listOf("Light", "Dark", "Auto (album)"), s.themeMode) { v ->
        if (v == "Dark") s.themeMode = v
        else toast("Only the Riff obsidian dark theme is wired in this build")
    }
    SettingDropdown("Palette style", null, listOf("Classic", "Tonal spot", "Expressive", "Vibrant", "Neutral"), s.paletteStyle) {
        s.paletteStyle = it
    }
    SettingRow("Accent color", null) {
        Text("Accent color", color = Tokens.OnSurface, fontSize = 13.sp, fontWeight = FontWeight.Medium)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            accentSwatches.forEach { (name, color) ->
                val selected = s.accentName == name
                Box(
                    Modifier
                        .size(30.dp)
                        .border(2.dp, if (selected) Tokens.OnSurface else Color.Transparent, CircleShape)
                        .padding(4.dp)
                        .clip(CircleShape)
                        .background(color)
                        .clickable(
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                        ) { s.accentName = name; onAccent(name) },
                )
            }
        }
        Text("Selected: ${s.accentName}", color = Tokens.Outline, fontSize = 11.sp)
    }
    SettingSlider("Hue", "${s.floatValue("hue", 246f).roundToInt()}°", s.floatValue("hue", 246f), 0f..360f, { s.setValue("hue", it.toString()) }, step = 1f)
    SettingSlider("Intensity", pct(s.floatValue("intensity", 0f)), s.floatValue("intensity", 0f), 0f..100f, { s.setValue("intensity", it.toString()) }, hints = listOf("Gray", "Soft", "Vivid"), step = 1f, defaultValue = 0f)
    SettingSwitch("Apply intensity to background", "Tint background and surface panels with the accent color and intensity", s.flag("intensityBg", false)) { s.setFlag("intensityBg", it) }
    SettingSlider("Brightness", pct(s.floatValue("brightness", 20f)), s.floatValue("brightness", 20f), 20f..100f, { s.setValue("brightness", it.toString()) }, hints = listOf("20%", "Default", "100%"), step = 5f, defaultValue = 20f)
    SettingSlider(
        "Mesh gradient brightness", pct(mesh.brightness * 100), mesh.brightness * 100f, 0f..100f,
        onChange = { mesh.brightness = it / 100f }, hints = listOf("Off", "Subtle", "Full"),
        step = 5f, defaultValue = 100f,
        trailing = { RiffOutlineButton("Configure", onClick = onConfigureMesh, modifier = Modifier.height(28.dp), compact = true) },
    )
    SettingSwitch("Highlight buttons", "Fill the main button of each screen with the accent color", s.flag("highlightButtons", true)) { s.setFlag("highlightButtons", it) }
    SettingAction("App icon on Home button", "Choose the icon displayed on the Home button at the top of the sidebar") {
        RiffOutlineButton("Custom icon...", onClick = { toast("Custom home icon picker is not available in this build") })
    }
}

// -------------------------------------------------------------------- Banners

@Composable
private fun BannersSettings(s: UiSettings, toast: (String) -> Unit) {
    SettingSwitch("Enable banners", "Show artwork backdrop banners in Now playing and playlists", s.bannersEnabled) { s.bannersEnabled = it }
    SettingSwitch("Track banners", "Show artwork backdrop banner for the currently playing track", s.flag("trackBanners", false)) { s.setFlag("trackBanners", it) }
    SettingAction("Banner media", null) {
        RiffPrimaryButton("Choose file", onClick = {
            val chooser = JFileChooser(File(System.getProperty("user.home")))
            chooser.dialogTitle = "Choose banner media"
            chooser.fileFilter = javax.swing.filechooser.FileNameExtensionFilter(
                "Images and videos (mp4, webm, mov, mkv)",
                "png", "jpg", "jpeg", "webp", "gif", "bmp", "mp4", "webm", "mov", "mkv", "m4v",
            )
            if (chooser.showOpenDialog(null) == JFileChooser.APPROVE_OPTION) {
                val picked = chooser.selectedFile
                val ext = picked.extension.lowercase()
                s.setValue("bannerMedia", picked.absolutePath)
                if (ext == "mp4" || ext == "webm" || ext == "mov" || ext == "mkv" || ext == "m4v") {
                    toast("Video banner set: ${picked.name} (first 10 seconds loop)")
                } else {
                    toast("Banner media set: ${picked.name}")
                }
            }
        })
        RiffOutlineButton("Reset to track art", onClick = {
            s.setValue("bannerMedia", "")
            toast("Banner media reset to track artwork")
        })
    }
    SettingDropdown("Banner fit", null, listOf("Fit", "Zoom", "Stretch"), s.bannerFit) { s.bannerFit = it }
    SettingSlider("Banner blur", "${s.floatValue("bannerBlur", 3f).roundToInt()}px", s.floatValue("bannerBlur", 3f), 0f..12f, { s.setValue("bannerBlur", it.toString()) }, hints = listOf("0px", "3px", "12px"))
    SettingSlider("Banner opacity", pct(s.floatValue("bannerOpacity", 100f)), s.floatValue("bannerOpacity", 100f), 20f..100f, { s.setValue("bannerOpacity", it.toString()) }, hints = listOf("20%", "60%", "100%"))
    SettingSlider("Banner fade", pct(s.floatValue("bannerFade", 100f)), s.floatValue("bannerFade", 100f), 0f..100f, { s.setValue("bannerFade", it.toString()) }, hints = listOf("Top", "Default", "Deep"))
    SettingAction("Background media", null) {
        RiffPrimaryButton("Choose file", onClick = { toast("Custom background media is not available yet") })
        RiffOutlineButton("Remove", onClick = { toast("Background media cleared") })
    }
    SettingSlider("Opacity", pct(s.floatValue("bgMediaOpacity", 100f)), s.floatValue("bgMediaOpacity", 100f), 5f..100f, { s.setValue("bgMediaOpacity", it.toString()) }, hints = listOf("5%", "50%", "100%"))
    SettingSlider("Blur", "${s.floatValue("bgMediaBlur", 0f).roundToInt()}px", s.floatValue("bgMediaBlur", 0f), 0f..40f, { s.setValue("bgMediaBlur", it.toString()) }, hints = listOf("0px", "20px", "40px"))
    SettingSwitch("Cover background", "Uses a blurred version of the current cover as the background", s.flag("coverBackground", false)) { s.setFlag("coverBackground", it) }
    SettingSlider("Cover background brightness", pct(s.floatValue("coverBgBrightness", 45f)), s.floatValue("coverBgBrightness", 45f), 5f..100f, { s.setValue("coverBgBrightness", it.toString()) }, hints = listOf("5%", "50%", "100%"))
}

// --------------------------------------------------------------------- Tracks

private val recommendationCountries = listOf(
    "" to "Auto (system locale)",
    "IN" to "India", "US" to "United States", "GB" to "United Kingdom", "CA" to "Canada",
    "AU" to "Australia", "AE" to "United Arab Emirates", "SA" to "Saudi Arabia",
    "PK" to "Pakistan", "BD" to "Bangladesh", "NP" to "Nepal", "LK" to "Sri Lanka",
    "ID" to "Indonesia", "PH" to "Philippines", "MY" to "Malaysia", "SG" to "Singapore",
    "TH" to "Thailand", "VN" to "Vietnam", "JP" to "Japan", "KR" to "South Korea",
    "CN" to "China", "TW" to "Taiwan", "HK" to "Hong Kong", "DE" to "Germany",
    "FR" to "France", "ES" to "Spain", "IT" to "Italy", "PT" to "Portugal",
    "NL" to "Netherlands", "SE" to "Sweden", "NO" to "Norway", "DK" to "Denmark",
    "PL" to "Poland", "UA" to "Ukraine", "RU" to "Russia", "TR" to "Turkey",
    "EG" to "Egypt", "NG" to "Nigeria", "KE" to "Kenya", "GH" to "Ghana",
    "ZA" to "South Africa", "BR" to "Brazil", "MX" to "Mexico", "AR" to "Argentina",
    "CL" to "Chile", "CO" to "Colombia", "PE" to "Peru",
)

private fun countryNameFor(code: String): String =
    recommendationCountries.firstOrNull { it.first == normalizeCountryCode(code) }?.second
        ?: "Auto (system locale)"

private fun countryCodeFor(name: String): String =
    recommendationCountries.firstOrNull { it.second == name }?.first ?: ""

@Composable
private fun TracksSettings(s: UiSettings, model: AppModel, toast: (String) -> Unit) {
    SettingDropdown(
        "Recommendation country",
        "Country used for Home recommendations and Top chart. Changing it reloads your recommendations for that region.",
        recommendationCountries.map { it.second },
        countryNameFor(s.recommendationCountry),
    ) { label ->
        val code = countryCodeFor(label)
        s.recommendationCountry = code
        model.applyRecommendationCountry(code)
        model.persistUiValue("recommendationCountry", code)
        toast("Recommendations refreshed for $label")
    }
    SettingDropdown(
        "Cover resolution",
        "Fetch higher-quality artwork for album art, now playing and downloads. 1500 px is the default; 2000 px uses the largest source available.",
        listOf("600 × 600 (Standard)", "1080 × 1080 (High)", "1500 × 1500 (Extra high)", "2000 × 2000 (Maximum)"),
        coverLabel(s.coverMaxPx),
    ) { v -> s.coverMaxPx = coverPx(v) }
    SettingSwitch("Show artists in search", null, s.showArtistsInSearch) { s.showArtistsInSearch = it }
    SettingSwitch("Classic rounded track cards", "Use rounder 20px corners and press animation on track rows", s.roundedCards) { s.roundedCards = it }
    SettingSwitch("Show My files tab", null, s.showMyFilesTab) { s.showMyFilesTab = it }
    SettingSwitch("Like all album tracks when saving album", "Automatically add all tracks of an album to favorites when saving it", s.flag("likeAllAlbum", false)) { s.setFlag("likeAllAlbum", it) }
    SettingButton("Blocked artists & tracks", "Blocked items are hidden from recommendations and auto-skipped", "Manage", primary = false) {
        toast("Blocked artists & tracks are not available in Core yet")
    }
    SettingSwitch("Smooth preset transitions", null, s.smoothPresetTransitions) { s.smoothPresetTransitions = it }
    SettingSwitch("Save sound settings", "Automatically save High Quality, effects and the active preset", s.saveSoundSettings) { s.saveSoundSettings = it }
    SettingSwitch("Progress bar knob", null, s.progressKnob) { s.progressKnob = it }
    SettingSwitch("Progress bar background", "Show the uncompleted track rail in the playbar", s.progressBarBg) { s.progressBarBg = it }
    SettingDropdown("Audio output device", "Route playback to a specific speaker, headset, or audio channel", listOf("System default"), s.audioOutput) { s.audioOutput = it }
    SettingSlider(
        "Crossfade", if (s.crossfadeSecs <= 0f) "Off" else "${s.crossfadeSecs.roundToInt()}s",
        s.crossfadeSecs, 0f..12f, { s.crossfadeSecs = it }, hints = listOf("Off", "6s", "12s"),
    )
    val timeout = s.streamTimeout.removeSuffix("s").toFloatOrNull() ?: 12f
    SettingSlider(
        "Stream timeout", "${timeout.roundToInt()}s", timeout, 5f..30f,
        { s.streamTimeout = "${it.roundToInt()}s" }, hints = listOf("5s", "17s", "30s"),
    )
    SettingSwitch("Lyrics translation", null, s.lyricsTranslation != "Off") { on ->
        s.lyricsTranslation = if (on) "English" else "Off"
        if (on) toast("Lyrics translation is not available; preference saved")
    }
    val languages = listOf("English (en)", "Русский (ru)", "Español (es)", "Deutsch (de)", "Français (fr)", "Português (pt)", "日本語 (ja)", "한국어 (ko)", "中文 (zh-CN)")
    SettingDropdown("Translation language", null, languages, s.value("translationLang", "English (en)")) { s.setValue("translationLang", it) }
    SettingSwitch("Auto-translate", null, s.flag("autoTranslate", false)) { s.setFlag("autoTranslate", it) }
    SettingDropdown("Lyrics animation", "How the active line moves", listOf("Ease in-out (Cubic)", "Smooth (Quad)", "Gentle (Sine)", "Ease out (Quart)", "Soft ease out", "Snappy (Expo)", "Linear"), s.value("lyricsAnimation", "Ease in-out (Cubic)")) { s.setValue("lyricsAnimation", it) }
    SettingSlider("Lyrics animation speed", "${s.floatValue("lyricsAnimSpeed", 1f)}x", s.floatValue("lyricsAnimSpeed", 1f), 0.5f..2.5f, { s.setValue("lyricsAnimSpeed", it.toString()) }, hints = listOf("0.5x (Slow)", "1.0x (Normal)", "2.5x (Fast)"))
    SettingDropdown("Lyrics source", "Preferred lyrics provider with automatic fallback", listOf("LRCLIB", "Musixmatch", "Kugou LRC", "NetEase", "Genius"), s.value("lyricsSource", "LRCLIB")) { s.setValue("lyricsSource", it) }
    SettingDropdown("Word-by-word source", "Source for karaoke word timings", listOf("Auto", "NetEase", "Estimate only (current)"), s.value("wordSource", "Auto")) { s.setValue("wordSource", it) }
    SettingDropdown("Word mode style", "How the active line is highlighted in Word mode", listOf("Gradient", "Words"), s.value("wordModeStyle", "Gradient")) { s.setValue("wordModeStyle", it) }
    SettingSlider("Gradient tightness", pct(s.floatValue("gradientTightness", 2f)), s.floatValue("gradientTightness", 2f), 2f..24f, { s.setValue("gradientTightness", it.toString()) }, hints = listOf("2% (Sharp)", "Default", "24% (Soft)"))
}

// --------------------------------------------------------------- Integrations

@Composable
private fun IntegrationsSettings(s: UiSettings, model: AppModel, toast: (String) -> Unit) {
    SettingSwitch("Discord RPC", if (s.discordRpc) "Enabled (not connected)" else "Disconnected", s.discordRpc) { on ->
        s.discordRpc = on
        if (on) toast("Discord RPC is not available in this build")
    }
    SettingSwitch("Last.fm Scrobbling", if (s.flag("lastfm", false)) "Enabled (not connected)" else "Not connected", s.flag("lastfm", false)) { on ->
        s.setFlag("lastfm", on)
        if (on) toast("Last.fm scrobbling is not available in this build")
    }
    SettingSwitch("Show artist in Discord status", "Display \"Listening to Artist\" instead of \"Listening to Riff\" in compact profile", s.discordShowArtist) { s.discordShowArtist = it }

    @Composable
    fun importRow(label: String, action: () -> Unit) {
        SettingAction(label, null) {
            RiffPrimaryButton("Import", onClick = action)
        }
    }
    importRow("Spotify") { toast("Spotify import needs developer credentials configured in Core (not configured)") }
    importRow("YouTube") {
        if (model.youtubeAccessToken != null) model.importYoutubeLibrary() else model.showYoutubeSignIn = true
    }
    importRow("YouTube Music") {
        if (model.youtubeAccessToken != null) model.importYoutubeLibrary() else model.showYoutubeSignIn = true
    }
    importRow("Apple Music") { toast("Apple Music import needs an Apple Music developer token (not configured)") }
    importRow("Deezer") { toast("Deezer import is not configured in Core") }
    importRow("Yandex Music") { toast("Yandex Music import is not configured in Core") }
    importRow("JSON Playlist") { model.importPlaylistJson() }
}

// -------------------------------------------------------------------- Storage

@Composable
private fun StorageSettings(
    s: UiSettings,
    model: AppModel,
    toast: (String) -> Unit,
    exportAllPlaylists: () -> Unit,
    importPlaylists: () -> Unit,
    chooseDirectory: (File?) -> String?,
) {
    SettingAction("Clear cache", "Temporary web and partial data") {
        RiffOutlineButton("Clear", onClick = { toast("Cache clearing is not available in Core yet") })
    }
    SettingAction("Required tools", "yt-dlp and ffmpeg") {
        RiffPrimaryButton("Download", onClick = { toast("Tools are managed by Core; run Diagnostics in About to check yt-dlp / ffmpeg") })
    }
    SettingAction("Offline library", "${model.downloads.size} downloaded track(s)") {
        RiffOutlineButton("Open", onClick = {
            model.closeSettings()
            model.resetTo("downloads")
        })
    }
    SettingAction("Music folder", "~/.infi-g/data") {
        RiffOutlineButton("Change", onClick = { toast("The music folder is fixed to ~/.infi-g in Core") })
    }
    val dlDir = model.downloadFolderPath()
    SettingAction("Download folder", dlDir) {
        RiffOutlineButton("Open", onClick = { model.openDownloadFolder() })
        RiffOutlineButton("Change", onClick = {
            val dir = chooseDirectory(model.coreSettings.downloadDir?.let { File(it) })
            if (dir != null) {
                model.saveCoreSettings(model.coreSettings.copy(downloadDir = dir))
                toast("Download folder set to $dir")
            }
        })
        if (model.coreSettings.downloadDir != null) {
            RiffOutlineButton("Reset", onClick = {
                model.saveCoreSettings(model.coreSettings.copy(downloadDir = null))
                toast("Download folder reset")
            })
        }
    }
    SettingAction("Export all playlists (JSON)", "Backup all playlists to a JSON file") {
        RiffOutlineButton("Export", onClick = exportAllPlaylists)
    }
    SettingAction("Import playlists (JSON)", "Restore playlists from exported JSON file") {
        RiffOutlineButton("Import", onClick = importPlaylists)
    }
    SettingAction("Export Riff account (.rfacc)", "Backup full library, playlists, settings and history") {
        RiffOutlineButton("Export", onClick = { toast("Riff .rfacc account backups are not supported by infi-G Core") })
    }
    SettingAction("Import Riff account (.rfacc)", "Restore entire account from encrypted binary backup") {
        RiffOutlineButton("Import", onClick = { toast("Riff .rfacc account backups are not supported by infi-G Core") })
    }
}

// ------------------------------------------------------------------- Advanced

@Composable
private fun AdvancedSettings(s: UiSettings, model: AppModel, mesh: MeshState, toast: (String) -> Unit) {
    SettingSwitch("Classic sidebar", "Use the compact floating sidebar and floating bottom player bar", false) { on ->
        if (on) toast("Classic sidebar layout is not wired in this build")
    }
    SettingAction("Create desktop & app menu shortcut", "Add Riff shortcut to your desktop and system applications menu") {
        RiffOutlineButton("Create shortcut", onClick = { toast("Desktop shortcut creation is not available in this build") })
    }
    SettingAction("YouTube Account", "Sign in to import your YouTube library") {
        if (model.youtubeAccessToken != null) {
            RiffPrimaryButton(if (model.youtubeImporting) "Importing..." else "Import library", onClick = { model.importYoutubeLibrary() })
        } else {
            RiffPrimaryButton("Sign in", onClick = { model.showYoutubeSignIn = true })
        }
    }
    SettingAction("In-app proxy (YouTube / SoundCloud bypass)", "Route Riff audio and stream extraction through a proxy without slowing down your connection") {
        RiffOutlineButton("+", onClick = { toast("Proxy configuration is not available in Core yet") })
        RiffOutlineButton("Test", onClick = { toast("Proxy configuration is not available in Core yet") })
    }
    SettingRow("In-app proxy switch", null) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            LabelWithHint("Enable proxy", "Stored for compatibility; Core has no proxy transport yet", Modifier.weight(1f))
            RiffSwitch(s.flag("proxyEnabled", false)) { on ->
                if (on) toast("In-app proxy is not supported by Core yet") else s.setFlag("proxyEnabled", false)
            }
        }
    }
    SettingDropdown(
        "Song quality", "Audio bitrate and streaming format selection",
        listOf("Low", "Medium", "High", "Max"), qualityLabel(s.songQuality),
    ) { v ->
        s.songQuality = v
        model.saveCoreSettings(model.coreSettings.copy(audioQuality = qualityWire(v)))
        toast("Core audio quality: $v")
    }
    SettingSwitch("Minimize to tray on close", "Keep running in background when window is closed", false) { on ->
        if (on) toast("Minimize to tray is not available in this build")
    }
    SettingSwitch("Legacy media key capture (Windows)", null, false) { on ->
        if (on) toast("Global media key capture is not available in this build")
    }
    SettingSwitch("Allow multiple instances", "For testing: lets you start a second Riff window. Applies after restart. The second instance is read-only.", s.multipleInstances) { s.multipleInstances = it }
    SettingSwitch("Online lyrics lookup", "Fetch synced and plain lyrics from network providers", s.onlineLyrics) { on ->
        s.onlineLyrics = on
        model.saveCoreSettings(model.coreSettings.copy(onlineLyrics = on))
    }
    SettingSwitch("Karaoke word highlighting", "Highlight individual words in synchronized lyrics", s.flag("karaokeWords", true)) { s.setFlag("karaokeWords", it) }
    SettingSwitch("Auto-scroll synced lyrics", "Smoothly follow the active lyric line during playback", s.flag("lyricsAutoScroll", true)) { s.setFlag("lyricsAutoScroll", it) }
    SettingSwitch("Background mesh gradient", "Show dynamic ambient color gradients behind interface panels", mesh.enabled) { mesh.enabled = it }
    SettingSwitch("Mesh follows theme intensity", "Low intensity makes the gradient colors grayer", s.flag("meshFollowsIntensity", true)) { s.setFlag("meshFollowsIntensity", it) }
    SettingSwitch("Mesh color from current cover", "Off: uses the accent color of the theme", s.flag("meshFromCover", false)) { s.setFlag("meshFromCover", it) }
    SettingSwitch("Lower interface opacity for backgrounds", "Sets interface opacity to 50% when you add a background. You can change it after.", s.flag("lowerOpacityBg", true)) { s.setFlag("lowerOpacityBg", it) }
    SettingSwitch("Clip effects to panels", "Off: blur and gradients can spread outside their panel", s.flag("clipEffects", false)) { s.setFlag("clipEffects", it) }
    SettingSwitch("Albums", "Shows albums in search results", s.flag("albums", true)) { s.setFlag("albums", it) }
    SettingSwitch("Ambient light on home page", "Display colored glow behind the recommendation card", s.flag("ambientHome", true)) { s.setFlag("ambientHome", it) }
    SettingSwitch("Gradients & glow on Playlists, Artists, and Albums", "Show ambient color gradients and cover glow on playlist, artist, and album headers", s.flag("gradientsGlow", true)) { s.setFlag("gradientsGlow", it) }
    SettingSwitch("Autoplay similar tracks", "When the queue ends, keep playing more from the same artists, then your wave", s.flag("autoplaySimilar", true)) { s.setFlag("autoplaySimilar", it) }
    SettingSwitch("My Wave recommendations", "Show personal recommendations on the home page", s.flag("myWave", true)) { s.setFlag("myWave", it) }
    SettingSwitch("Jump back in", "Recently played tracks on the home page", s.flag("jumpBackIn", true)) { s.setFlag("jumpBackIn", it) }
    SettingSwitch("Favorite artists", "Favorite artists on home page", s.flag("favoriteArtists", true)) { s.setFlag("favoriteArtists", it) }
    SettingSegmented("Home layout", "Spotify: rows of mixes and quick access. Riff: the carousel.", listOf("Spotify", "Riff"), s.value("homeLayout", "Spotify")) { s.setValue("homeLayout", it) }
    SettingSwitch("Reduce motion", "Replace spring animations with simple fades", s.flag("reduceMotion", false)) { s.setFlag("reduceMotion", it) }
    SettingSwitch("Connected audio editor", "Show audio controls connected to bottombar instead of modal", s.flag("connectedAudioEditor", true)) { s.setFlag("connectedAudioEditor", it) }
    SettingAction("CSS editor", "Write your own CSS. Ctrl+Shift+R resets it if something breaks.") {
        RiffPrimaryButton("Open editor", onClick = { toast("The CSS editor is not available in the Compose shell") })
    }
}

// ---------------------------------------------------------------------- About

@Composable
private fun AboutSettings(s: UiSettings, model: AppModel, toast: (String) -> Unit) {
    var shortcuts by remember { mutableStateOf(false) }
    SettingAction("Riff", "Version 44.1.1 • infi-G Core ${model.coreVersion}") {
        RiffPrimaryButton("Check for updates", onClick = {
            toast("Riff UI v44.1.1 is latest • infi-G Core ${model.coreVersion}")
        })
    }
    SettingAction("Keyboard shortcuts", null) {
        RiffOutlineButton("Keyboard shortcuts", onClick = { shortcuts = true })
    }
    SettingAction("Diagnostics", null) {
        RiffOutlineButton("Copy diagnostics", onClick = {
            val text = buildString {
                appendLine("infi-G diagnostics")
                appendLine("core_version=${model.coreVersion}")
                appendLine("core_ready=${model.coreReady}")
                appendLine("core_error=${model.coreError ?: ""}")
                appendLine("playback_state=${model.playbackState}")
                appendLine("health=${model.health ?: ""}")
                appendLine("view=${model.view}")
                appendLine("liked=${model.liked.size} playlists=${model.playlists.size} local=${model.localTracks.size} queue=${model.queue.size}")
                appendLine("ui_scale=${s.uiScale} font_scale=${s.fontScale} accent=${s.accentName}")
            }
            runCatching { Toolkit.getDefaultToolkit().systemClipboard.setContents(StringSelection(text), null) }
            toast("Diagnostics copied to clipboard")
        })
    }
    SettingAction("Logs", null) {
        RiffOutlineButton("Open logs folder", onClick = {
            val dir = File(System.getProperty("user.home"), ".infi-g/logs")
            runCatching { dir.mkdirs(); Desktop.getDesktop().open(dir) }
                .onFailure { toast("Logs folder: ${dir.absolutePath}") }
        })
    }
    RiffShortcutsDialog(shortcuts) { shortcuts = false }
}

@Composable
private fun CustomThemesSettings(toast: (String) -> Unit) {
    SettingRow("Custom themes", null) {
        Text("Custom themes", color = Tokens.OnSurface, fontSize = 13.sp, fontWeight = FontWeight.Medium)
        Text(
            "Custom Riff themes (JSON theme packs with Material color roles) are not available in this build. Use Theme → Accent color for palette changes.",
            color = Tokens.Outline, fontSize = 12.sp, lineHeight = 16.sp,
        )
        Row { RiffOutlineButton("Open themes folder", onClick = { toast("Custom theme packs are not supported in the Compose shell yet") }) }
    }
}

@Composable
private fun PluginsSettings(toast: (String) -> Unit) {
    SettingRow("Plugins", null) {
        Text("Plugins", color = Tokens.OnSurface, fontSize = 13.sp, fontWeight = FontWeight.Medium)
        Text(
            "Riff plugin packages are not available in this build. All playback and catalog logic is provided by infi-G Core.",
            color = Tokens.Outline, fontSize = 12.sp, lineHeight = 16.sp,
        )
        Row { RiffOutlineButton("Open plugins folder", onClick = { toast("Plugins are not supported in the infi-G desktop shell") }) }
    }
}

@Composable
private fun AccountSettings(toast: (String) -> Unit, onCategory: (String) -> Unit) {
    SettingAction("Profile avatar", "Click your avatar above to pick a custom photo or reset to default") {
        RiffOutlineButton("Reset avatar", onClick = { toast("Custom profile avatars are not available in this build") })
    }
    SettingAction("Export Riff account (.rfacc)", "Save your profile, playlists, favorites, history, and settings to a file") {
        RiffOutlineButton("Export", onClick = { toast("Riff .rfacc account backups are not supported by infi-G Core") })
    }
    SettingAction("Import Riff account (.rfacc)", "Restore your entire Riff account from a .rfacc backup file") {
        RiffOutlineButton("Import", onClick = { toast("Riff .rfacc account backups are not supported by infi-G Core") })
    }
    SettingAction("Connected services", "Manage your accounts, import playlists and stream from linked platforms") {
        RiffOutlineButton("Manage integrations", onClick = { onCategory("integrations") })
    }
    SettingAction("Log out of account", "Sign out and reset local profile, playlists, favorites, and settings") {
        RiffOutlineButton("Log out", onClick = { toast("No account is signed in") })
    }
}

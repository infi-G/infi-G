// Tier B settings: every Riff settings section as an infi-G option
// surface. Shell options drive the Compose shell live and persist to
// ~/.infi-g/ui-settings.json; Core-backed options (audio quality,
// online lookups, download format/dir, scrobbling, crash reports) read
// and write Rust Core settings through the #32 ABI.

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.awt.FileDialog
import java.awt.Toolkit
import java.awt.datatransfer.StringSelection
import java.io.File

class UiSettings {
    // Interface
    var hideTitlebar by mutableStateOf(false)
    var uiAlpha by mutableStateOf(1f)
    var uiScale by mutableStateOf(1f)
    var fontScale by mutableStateOf(1f)
    var radiusMode by mutableStateOf("Default")
    var fontChoice by mutableStateOf("Inter")
    var iconStyle by mutableStateOf("Lucide Crisp")
    var searchbarPosition by mutableStateOf("Middle")
    var searchEngine by mutableStateOf("YouTube Music")
    var floatingBlur by mutableStateOf(true)
    var showVisualizer by mutableStateOf(true)
    var noHandCursor by mutableStateOf(false)
    var classicSidebar by mutableStateOf(false)
    // Theme
    var themeMode by mutableStateOf("Dark")
    var paletteStyle by mutableStateOf("Tonal spot")
    var accentName by mutableStateOf("Green")
    // Banners / mesh
    var bannersEnabled by mutableStateOf(true)
    var bannerFit by mutableStateOf("Cover")
    var coverBrightness by mutableStateOf(1f)
    // Tracks / playback
    var showArtistsInSearch by mutableStateOf(true)
    var roundedCards by mutableStateOf(true)
    var showMyFilesTab by mutableStateOf(true)
    var showAlbumsTab by mutableStateOf(true)
    var smoothPresetTransitions by mutableStateOf(true)
    var saveSoundSettings by mutableStateOf(true)
    var wavyProgress by mutableStateOf(false)
    var progressKnob by mutableStateOf(true)
    var progressBarBg by mutableStateOf(true)
    var showUncompletedRail by mutableStateOf(true)
    var audioOutput by mutableStateOf("System default")
    var crossfadeSecs by mutableStateOf(0f)
    var streamTimeout by mutableStateOf("20 s")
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

    val radiusScale: Float
        get() = when (radiusMode) {
            "Sharp" -> 0.35f
            "Extra round" -> 1.6f
            else -> 1f
        } * if (roundedCards) 1f else 0.55f

    /** Persisted flat string map for ~/.infi-g/ui-settings.json. */
    fun snapshotMap(): Map<String, Any?> = mapOf(
        "hideTitlebar" to hideTitlebar,
        "uiAlpha" to uiAlpha,
        "uiScale" to uiScale,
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
        "showArtistsInSearch" to showArtistsInSearch,
        "roundedCards" to roundedCards,
        "showMyFilesTab" to showMyFilesTab,
        "showAlbumsTab" to showAlbumsTab,
        "smoothPresetTransitions" to smoothPresetTransitions,
        "saveSoundSettings" to saveSoundSettings,
        "wavyProgress" to wavyProgress,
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
    )

    fun restore(map: Map<String, String>) {
        fun b(k: String, cur: Boolean) = map[k]?.toBooleanStrictOrNull() ?: cur
        fun s(k: String, cur: String) = map[k] ?: cur
        fun f(k: String, cur: Float) = map[k]?.toFloatOrNull() ?: cur
        hideTitlebar = b("hideTitlebar", hideTitlebar)
        uiAlpha = f("uiAlpha", uiAlpha)
        uiScale = f("uiScale", uiScale)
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
        bannerFit = s("bannerFit", bannerFit)
        coverBrightness = f("coverBrightness", coverBrightness)
        showArtistsInSearch = b("showArtistsInSearch", showArtistsInSearch)
        roundedCards = b("roundedCards", roundedCards)
        showMyFilesTab = b("showMyFilesTab", showMyFilesTab)
        showAlbumsTab = b("showAlbumsTab", showAlbumsTab)
        smoothPresetTransitions = b("smoothPresetTransitions", smoothPresetTransitions)
        saveSoundSettings = b("saveSoundSettings", saveSoundSettings)
        wavyProgress = b("wavyProgress", wavyProgress)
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
    }
}

enum class SettingsCat(val label: String) {
    Interface("Interface"), Theme("Theme"), Banners("Banners"), Tracks("Tracks"),
    Integrations("Integrations"), Storage("Storage"), Advanced("Advanced"),
    About("About"), CustomThemes("Custom themes"), Plugins("Plugins"), Account("Account"),
}

@Composable
fun SettingsScreen(
    model: AppModel,
    settings: UiSettings,
    mesh: MeshState,
    onAccent: (String) -> Unit,
    toast: (String) -> Unit,
    onConfigureMesh: () -> Unit,
    onBack: () -> Unit,
) {
    var cat by remember { mutableStateOf(SettingsCat.Interface) }
    var query by remember { mutableStateOf("") }
    Row(Modifier.fillMaxSize()) {
        // -- left sub-navigation (Riff settings-nav)
        Column(
            Modifier.width(248.dp).fillMaxHeight().background(Tokens.Lowest)
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            TextButtonLike("‹  Back to app") { onBack() }
            Spacer(Modifier.height(10.dp))
            OutlinedTextField(
                value = query, onValueChange = { query = it },
                placeholder = { Text("Search settings") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth().height(44.dp),
                shape = RoundedCornerShape(R(22.dp)),
            )
            Spacer(Modifier.height(12.dp))
            SettingsCat.entries
                .filter { query.isBlank() || it.label.contains(query, ignoreCase = true) }
                .forEach { item ->
                    val selected = item == cat
                    Row(
                        Modifier.fillMaxWidth()
                            .clip(RoundedCornerShape(R(12.dp)))
                            .background(if (selected) Tokens.High else Color.Transparent)
                            .clickable { cat = item }
                            .padding(horizontal = 16.dp, vertical = 11.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Box(
                            Modifier.width(8.dp).height(8.dp)
                                .clip(RoundedCornerShape(50))
                                .background(if (selected) Tokens.Primary else Color.Transparent),
                        )
                        Spacer(Modifier.width(12.dp))
                        Text(
                            item.label,
                            color = if (selected) Tokens.TextPrimary else Tokens.TextSecondary,
                            fontSize = 15.sp,
                            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                        )
                    }
                }
        }
        Box(Modifier.width(1.dp).fillMaxHeight().background(Tokens.OutlineVariant))
        // -- section content
        AnimatedContent(
            targetState = cat,
            transitionSpec = {
                fadeIn(Motion.m3()) + slideInHorizontally(Motion.emphasized()) { it / 16 } togetherWith
                    fadeOut(Motion.fast()) + slideOutHorizontally(Motion.normal()) { -it / 16 }
            },
            modifier = Modifier.weight(1f).fillMaxHeight(),
            label = "settingsCat",
        ) { target ->
            LazyColumn(
                Modifier.fillMaxSize().padding(horizontal = 28.dp),
                contentPadding = androidx.compose.foundation.layout.PaddingValues(vertical = 20.dp),
            ) {
                item {
                    when (target) {
                        SettingsCat.Interface -> InterfaceSection(settings, toast)
                        SettingsCat.Theme -> ThemeSection(settings, mesh, onAccent, onConfigureMesh, toast)
                        SettingsCat.Banners -> BannersSection(settings, mesh)
                        SettingsCat.Tracks -> TracksSection(settings, toast)
                        SettingsCat.Integrations -> IntegrationsSection(settings, model, toast)
                        SettingsCat.Storage -> StorageSection(model, toast)
                        SettingsCat.Advanced -> AdvancedSection(settings, model, toast)
                        SettingsCat.About -> AboutSection(model, toast)
                        SettingsCat.CustomThemes -> CustomThemesSection(toast)
                        SettingsCat.Plugins -> PluginsSection(toast)
                        SettingsCat.Account -> AccountSection(toast)
                    }
                    Spacer(Modifier.height(40.dp))
                }
            }
        }
    }
}

@Composable
private fun TextButtonLike(label: String, onClick: () -> Unit) {
    Text(
        label, color = Tokens.TextSecondary, fontSize = 14.sp,
        modifier = Modifier.clickable { onClick() }.padding(vertical = 6.dp),
    )
}

@Composable
private fun InterfaceSection(s: UiSettings, toast: (String) -> Unit) {
    SettingSectionTitle("Interface")
    SettingChoiceRow("Interface language", listOf("English", "Deutsch", "Français", "Português", "日本語"), "English") { toast("Language: $it (applied at restart in the full build)") }
    SettingSwitchRow("Hide top titlebar", null, s.hideTitlebar) { s.hideTitlebar = it }
    SettingSwitchRow("Auto-hide timeline timestamps", "Fade timestamps after a few seconds", false) {}
    SettingSliderRow("UI scale", null, s.uiScale, 0.8f..1.4f, { s.uiScale = it }, { "${(it * 100).toInt()}%" })
    SettingSliderRow("Font scale", null, s.fontScale, 0.8f..1.4f, { s.fontScale = it }, { "${(it * 100).toInt()}%" })
    SettingChoiceRow("Interface font", listOf("Inter", "Google Sans", "SF Pro", "System"), s.fontChoice) {
        s.fontChoice = it
        if (it != "Inter") toast("$it needs its font files bundled — Inter stays active for now")
    }
    SettingChoiceRow("Icon style", listOf("Lucide Crisp", "Solar Duotone", "Filled"), s.iconStyle) { s.iconStyle = it }
    SettingChoiceRow("Position of searchbar", listOf("Middle", "Left"), s.searchbarPosition) { s.searchbarPosition = it }
    SettingChoiceRow("Search engine", listOf("YouTube Music", "YouTube"), s.searchEngine) { s.searchEngine = it }
    SettingChoiceRow("Corner radius", listOf("Default", "Sharp", "Extra round"), s.radiusMode) { s.radiusMode = it }
    SettingSliderRow("Interface opacity", "Transparency of panels over the mesh", s.uiAlpha, 0.55f..1f, { s.uiAlpha = it }, { "${(it * 100).toInt()}%" })
    SettingSwitchRow("Floating panels blur", null, s.floatingBlur) { s.floatingBlur = it }
    SettingSwitchRow("Show wave visualizer in bottom bar", null, s.showVisualizer) { s.showVisualizer = it }
    SettingSwitchRow("No-hand cursor", "Plain arrow cursor over clickable rows", s.noHandCursor) { s.noHandCursor = it }
    SettingSwitchRow("Classic sidebar", "Fixed icon rail instead of the wide sidebar", s.classicSidebar) { s.classicSidebar = it }
}

@Composable
private fun ThemeSection(s: UiSettings, mesh: MeshState, onAccent: (String) -> Unit, onConfigureMesh: () -> Unit, toast: (String) -> Unit) {
    SettingSectionTitle("Theme")
    SettingChoiceRow("Theme mode", listOf("Dark", "Light"), s.themeMode) {
        s.themeMode = it
        if (it == "Light") toast("Light theme ships with the M7 design pass — Dark stays active")
    }
    SettingChoiceRow("Palette style", listOf("Classic", "Tonal spot", "Expressive", "Vibrant", "Neutral"), s.paletteStyle) { s.paletteStyle = it }
    SettingChoiceRow("Accent color", listOf("Green", "Purple", "Orange", "Red", "Blue"), s.accentName) {
        s.accentName = it; onAccent(it)
    }
    SettingSliderRow("Mesh gradient brightness", null, mesh.brightness, 0.3f..1.6f, { mesh.brightness = it }, { "${(it * 100).toInt()}%" })
    SettingButtonRow("Mesh gradient", "Four draggable colour meshes over the artwork palette", "Configure") { onConfigureMesh() }
    SettingInfoRow("Home button icon", "Default")
}

@Composable
private fun BannersSection(s: UiSettings, mesh: MeshState) {
    SettingSectionTitle("Banners")
    SettingSwitchRow("Enable banners", "Mesh backdrop behind the whole interface", s.bannersEnabled) {
        s.bannersEnabled = it; mesh.enabled = it
    }
    SettingSwitchRow("Track banners", "Per-track artwork banners on headers", true) {}
    SettingButtonRow("Banner media", "Custom image or video behind the UI", "Choose file") {}
    SettingButtonRow("Reset to track art", null, "Reset") { mesh.resetAnchors() }
    SettingChoiceRow("Banner fit", listOf("Cover", "Zoom", "Stretch"), s.bannerFit) { s.bannerFit = it }
    SettingSliderRow("Banner blur", null, mesh.softness, 0.6f..1.8f, { mesh.softness = it }, { "${(it * 100).toInt()}%" })
    SettingSliderRow("Banner opacity", null, mesh.brightness, 0.3f..1.6f, { mesh.brightness = it }, { "${(it * 100).toInt()}%" })
    SettingSliderRow("Cover background brightness", null, s.coverBrightness, 0.4f..1.6f, { s.coverBrightness = it }, { "${(it * 100).toInt()}%" })
}

@Composable
private fun TracksSection(s: UiSettings, toast: (String) -> Unit) {
    SettingSectionTitle("Tracks")
    SettingSwitchRow("Show artists in search", null, s.showArtistsInSearch) { s.showArtistsInSearch = it }
    SettingSwitchRow("Classic rounded track cards", null, s.roundedCards) { s.roundedCards = it }
    SettingSwitchRow("Show My files tab", null, s.showMyFilesTab) { s.showMyFilesTab = it }
    SettingSwitchRow("Show Albums tab", null, s.showAlbumsTab) { s.showAlbumsTab = it }
    SettingSwitchRow("Like all album tracks when saving album", null, false) {}
    SettingButtonRow("Blocked artists & tracks", "Never autoplay or recommend these", "Manage") { toast("Blocked list is stored with the library (Core) — editor lands with wiring") }
    SettingSwitchRow("Smooth preset transitions", "Ramp speed/reverb instead of switching instantly", s.smoothPresetTransitions) { s.smoothPresetTransitions = it }
    SettingSwitchRow("Save sound settings", "Remember volume + preset per session", s.saveSoundSettings) { s.saveSoundSettings = it }
    SettingSwitchRow("Wavy progress bar", null, s.wavyProgress) { s.wavyProgress = it }
    SettingSwitchRow("Progress bar knob", null, s.progressKnob) { s.progressKnob = it }
    SettingSwitchRow("Progress bar background", null, s.progressBarBg) { s.progressBarBg = it }
    SettingSwitchRow("Show the uncompleted track rail in the playbar", null, s.showUncompletedRail) { s.showUncompletedRail = it }
    SettingChoiceRow("Audio output device", listOf("System default", "Speakers", "Headphones"), s.audioOutput) { s.audioOutput = it }
    SettingSliderRow("Crossfade", "Seconds of overlap between tracks", s.crossfadeSecs, 0f..12f, { s.crossfadeSecs = it }, { "%.0f s".format(it) })
    SettingChoiceRow("Stream timeout", listOf("10 s", "20 s", "30 s"), s.streamTimeout) { s.streamTimeout = it }
    SettingChoiceRow("Lyrics translation", listOf("Off", "English", "Auto"), s.lyricsTranslation) { s.lyricsTranslation = it }
}

@Composable
private fun IntegrationsSection(s: UiSettings, model: AppModel, toast: (String) -> Unit) {
    SettingSectionTitle("Integrations")
    SettingSwitchRow("Discord RPC", "Show the current track in Discord status", s.discordRpc) { s.discordRpc = it }
    SettingSwitchRow("Show artist in Discord status", null, s.discordShowArtist) { s.discordShowArtist = it }
    SettingButtonRow("Reconnect Discord", "Not connected", "Reconnect") { toast("Discord bridge lands with the desktop service layer") }
    ImportRow("Spotify", toast); ImportRow("YouTube", toast); ImportRow("YouTube Music", toast)
    ImportRow("SoundCloud", toast); ImportRow("Apple Music", toast); ImportRow("Deezer", toast)
    ImportRow("Yandex Music", toast)
    SettingButtonRow("JSON Playlist", "Import/export a .json playlist file", "Import") { toast("Core imports_run exists; file picker wiring is next") }
    HorizontalDivider(color = Tokens.OutlineVariant, modifier = Modifier.padding(vertical = 8.dp))
    SettingSwitchRow(
        "ListenBrainz scrobbling",
        "Core setting — scrobbles drain when a token is configured",
        model.coreSettings.scrobble,
    ) { on ->
        model.saveCoreSettings(model.coreSettings.copy(scrobble = on))
    }
}

@Composable
private fun ImportRow(name: String, toast: (String) -> Unit) {
    SettingButtonRow("Import from $name", null, "Import") {
        toast("$name import goes through Core (already built) — UI wiring is the next step")
    }
}

@Composable
private fun StorageSection(model: AppModel, toast: (String) -> Unit) {
    val cs = model.coreSettings
    SettingSectionTitle("Storage")
    SettingButtonRow("Clear cache", "Temporary web and partial stream data", "Clear") { toast("Cache lives in the Core database — no cache-clear command in the #32 ABI yet") }
    SettingInfoRow("Required tools (yt-dlp / ffmpeg)", "Detected at Core open")
    SettingButtonRow("Download required tools", null, "Download") { toast("Tool download is a Core-side flow (B6) — pending wiring") }
    SettingInfoRow("Offline library", "Downloads folder controlled by Core")
    SettingInfoRow("Music folder", "Library tracks")
    SettingChoiceRow("Download format", listOf("M4A", "MP3", "FLAC", "OPUS", "OGG"), cs.downloadFormat.uppercase()) { label ->
        model.saveCoreSettings(cs.copy(downloadFormat = label.lowercase()))
    }
    SettingInfoRow("Download folder", cs.downloadDir ?: "${System.getProperty("user.home")}${File.separator}Music${File.separator}infi-G")
    SettingButtonRow("Download folder", "Where downloads are written", "Change") {
        val picked = chooseDirectory(model.baseDir)
        if (picked != null) {
            model.saveCoreSettings(model.coreSettings.copy(downloadDir = picked))
            toast("Download folder: $picked")
        }
    }
    SettingButtonRow("Backup all playlists", "JSON file", "Export") { toast("Playlist JSON export runs through Core library") }
    SettingButtonRow("Restore playlists", "From exported JSON file", "Import") { toast("Playlist JSON import runs through Core library") }
}

private fun chooseDirectory(start: File): String? {
    val dialog = FileDialog(null as java.awt.Frame?, "Choose downloads folder", FileDialog.LOAD)
    dialog.directory = start.absolutePath
    dialog.isVisible = true
    val dir = dialog.directory
    val file = dialog.file
    return when {
        dir == null -> null
        file == null -> dir
        else -> File(dir, file).absolutePath
    }
}

private fun qualityLabel(q: String): String = when (q) {
    "low" -> "Low"
    "medium" -> "Medium"
    "ultra" -> "Ultra"
    else -> "High"
}

private fun qualityWire(label: String): String = when (label) {
    "Low" -> "low"
    "Medium" -> "medium"
    "Ultra" -> "ultra"
    else -> "high"
}

@Composable
private fun AdvancedSection(s: UiSettings, model: AppModel, toast: (String) -> Unit) {
    val cs = model.coreSettings
    SettingSectionTitle("Advanced")
    SettingSwitchRow("Performance mode", "Freeze mesh drift and visualizers to save battery", s.performanceMode) { s.performanceMode = it }
    SettingSwitchRow("Online lyrics lookup", "Fetch lyrics from providers when not cached", cs.onlineLyrics) { on ->
        model.saveCoreSettings(cs.copy(onlineLyrics = on))
    }
    SettingSwitchRow("Online metadata lookup", "Fetch metadata from providers when not cached", cs.onlineMetadata) { on ->
        model.saveCoreSettings(cs.copy(onlineMetadata = on))
    }
    SettingSwitchRow("Send crash reports", "Core crash report toggle", cs.crashReports) { on ->
        model.saveCoreSettings(cs.copy(crashReports = on))
    }
    SettingSwitchRow("Minimize to tray on close", "Keep running in background when window is closed", s.minimizeToTray) { s.minimizeToTray = it }
    SettingSwitchRow("Allow multiple instances", null, s.multipleInstances) { s.multipleInstances = it }
    SettingChoiceRow("Song quality", listOf("Low", "Medium", "High", "Ultra"), qualityLabel(cs.audioQuality)) { label ->
        model.saveCoreSettings(cs.copy(audioQuality = qualityWire(label)))
        if (label == "Low") toast("Low = Performance tier: audio presets are ignored by Core")
    }
    SettingSwitchRow("Experimental features", "Unfinished flows, may break — use at own risk", s.experimental) { s.experimental = it }
    SettingButtonRow("YouTube account", "Sign in to import your YouTube library", "Sign in") { toast("Browser login runs through Core Google OAuth (B5.3) after secret rotation") }
    SettingButtonRow("Create desktop shortcut", null, "Create") { toast("Shortcut creation lands with packaging (M7)") }
}

@Composable
private fun AboutSection(model: AppModel, toast: (String) -> Unit) {
    SettingSectionTitle("About")
    SettingInfoRow("infi-G", if (model.coreReady) "core ${model.coreVersion}" else "core not connected")
    SettingButtonRow("Check for updates", null, "Check") { toast("Update checks land with release packaging") }
    SettingSectionTitle("Keyboard shortcuts")
    SettingInfoRow("Ctrl+K / Ctrl+F", "Focus search")
    SettingInfoRow("Space", "Play / pause")
    SettingInfoRow("Ctrl+← / Ctrl+→", "Previous / next track")
    SettingInfoRow("Ctrl+↑ / Ctrl+↓", "Volume up / down")
    SettingInfoRow("Ctrl+M", "Mute")
    SettingInfoRow("Ctrl+L", "Toggle lyrics")
    SettingInfoRow("Esc", "Close panel / sheet")
    SettingSectionTitle("Diagnostics")
    SettingInfoRow("Core health", model.health ?: "not checked this session")
    SettingButtonRow("Run health check", "Probe every stream source + yt-dlp", "Run") { model.runHealthCheck() }
    SettingButtonRow("Copy diagnostics", "Core version, counts and log tail (no secrets)", "Copy") {
        val text = buildString {
            appendLine("infi-G core ${model.coreVersion}")
            appendLine("state=${model.playbackState} queue=${model.queue.size} liked=${model.liked.size} downloads=${model.downloads.size}")
            appendLine("health=${model.health ?: "n/a"}")
            appendLine("data=${model.baseDir.absolutePath}")
        }
        runCatching {
            Toolkit.getDefaultToolkit().systemClipboard.setContents(StringSelection(text), null)
            toast("Diagnostics copied")
        }.onFailure { toast("Clipboard unavailable") }
    }
    SettingButtonRow("Logs", "Open logs folder", "Open") {
        runCatching {
            val dir = File(model.baseDir, "logs").apply { mkdirs() }
            java.awt.Desktop.getDesktop().open(dir)
        }.onFailure { toast("Could not open logs folder") }
    }
    SettingButtonRow("Audio & Art", "Device + pipeline info", "Details") { toast("Audio device info comes from the Core engine at wiring time") }
}

@Composable
private fun CustomThemesSection(toast: (String) -> Unit) {
    SettingSectionTitle("Custom themes")
    SettingChoiceRow("Preset", listOf("Riff Dark (default)", "Midnight", "Forest", "Sunset", "Mono"), "Riff Dark (default)") {
        toast("Theme preset: $it — token swap lands with the theme engine")
    }
    SettingButtonRow("Custom CSS theme", "Advanced: inject a stylesheet", "Edit") { toast("CSS themes are a web-shell concept; Compose themes land in the theme engine") }
}

@Composable
private fun PluginsSection(toast: (String) -> Unit) {
    SettingSectionTitle("Plugins")
    SettingInfoRow("Plugin API", "None installed")
    SettingButtonRow("Install plugin", "From a local folder", "Install") { toast("Plugin hosting is post-M7 scope") }
}

@Composable
private fun AccountSection(toast: (String) -> Unit) {
    SettingSectionTitle("Account")
    SettingInfoRow("Profile", "Guest (local library)")
    SettingButtonRow("Connected services", "Manage integrations", "Manage") { toast("Services are managed under Integrations") }
    SettingButtonRow("Export account data", null, "Export") { toast("Account export runs through Core library") }
    SettingButtonRow("Reset avatar", null, "Reset") {}
    SettingButtonRow("Log out", null, "Log out") { toast("Local guest mode: nothing to log out of") }
}

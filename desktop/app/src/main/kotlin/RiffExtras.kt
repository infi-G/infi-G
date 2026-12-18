// Riff v44.1.1 extras: audio settings drawer, custom lyrics editor,
// custom lyrics sync editor, playbar visualizer and right-panel banner.

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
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
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlin.math.sin

// ------------------------------------------------------------ audio bridge

private fun eqBands(s: UiSettings): List<Float> {
    val raw = s.value("eqBands", "0,0,0,0,0,0,0,0,0,0")
    val parts = raw.split(",").map { it.trim().toFloatOrNull() ?: 0f }
    return (0 until 10).map { i -> parts.getOrElse(i) { 0f }.coerceIn(-12f, 12f) }
}

fun audioSettingsPayload(s: UiSettings): Map<String, Any?> = mapOf(
    "speed" to s.floatValue("audioSpeed", 1f).coerceIn(0.5f, 2f),
    "speed_pitch" to s.floatValue("audioSpeedPitch", 1f).coerceIn(0.5f, 2f),
    "pitch_semitones" to s.floatValue("audioPitch", 0f).coerceIn(-12f, 12f),
    "reverb" to s.floatValue("audioReverb", 0f).coerceIn(0f, 100f),
    "distortion" to s.floatValue("audioDistortion", 0f).coerceIn(0f, 100f),
    "echo" to s.floatValue("audioEcho", 0f).coerceIn(0f, 100f),
    "volume" to (s.floatValue("audioGain", 100f).coerceIn(0f, 200f) / 100f),
    "eq_low" to s.floatValue("eqLow", 0f).coerceIn(-12f, 12f),
    "eq_mid" to s.floatValue("eqMid", 0f).coerceIn(-12f, 12f),
    "eq_high" to s.floatValue("eqHigh", 0f).coerceIn(-12f, 12f),
    "eq_bands" to eqBands(s),
)

/** Push the saved audio drawer values to Core (`player_set_audio`). */
fun pushAudioSettings(model: AppModel, s: UiSettings) {
    model.applyAudioPayload(audioSettingsPayload(s))
}

@Composable
private fun AudioSliderRow(
    label: String,
    valueText: String,
    value: Float,
    range: ClosedFloatingPointRange<Float>,
    step: Float,
    hints: List<String> = emptyList(),
    onChange: (Float) -> Unit,
) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text(label, color = Tokens.OnSurface, fontSize = 13.sp, fontWeight = FontWeight.Medium)
            Text(valueText, color = Tokens.OnSurfaceVariant, fontSize = 12.sp)
        }
        RiffSlider(value = value, range = range, onChange = onChange, modifier = Modifier.fillMaxWidth(), step = step)
        if (hints.isNotEmpty()) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                hints.forEach { Text(it, color = Tokens.Outline, fontSize = 10.sp) }
            }
        }
    }
}

@Composable
private fun AudioToggleRow(label: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(label, color = Tokens.OnSurface, fontSize = 13.sp, fontWeight = FontWeight.Medium)
        RiffSwitch(checked, onCheckedChange = onChange)
    }
}

@Composable
private fun AudioTabPill(label: String, icon: ImageVector, active: Boolean, onClick: () -> Unit) {
    Row(
        Modifier
            .clip(RoundedCornerShape(percent = 50))
            .background(if (active) Tokens.PrimaryContainer else Tokens.Container)
            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(icon, null, Modifier.size(15.dp), tint = if (active) Tokens.Primary else Tokens.OnSurfaceVariant)
        Text(label, color = if (active) Tokens.Primary else Tokens.OnSurfaceVariant, fontSize = 12.sp, fontWeight = FontWeight.Medium)
    }
}

@Composable
fun RiffAudioDialog(model: AppModel, s: UiSettings, visible: Boolean, onDismiss: () -> Unit) {
    if (!visible) return
    var tab by remember { mutableStateOf("Tempo") }
    var now by remember { mutableStateOf(System.currentTimeMillis()) }
    LaunchedEffect(visible, model.sleepTimerMode) {
        while (visible && model.sleepTimerMode == "minutes") {
            now = System.currentTimeMillis()
            delay(500)
        }
    }
    fun applyNow() = pushAudioSettings(model, s)
    Box(
        Modifier
            .fillMaxSize()
            .background(Color.Black.copy(alpha = 0.55f))
            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, onClick = onDismiss),
        contentAlignment = Alignment.Center,
    ) {
        Column(
            Modifier
                .width(720.dp)
                .heightIn(max = 680.dp)
                .clip(RoundedCornerShape(28.dp))
                .background(Tokens.High)
                .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, onClick = {})
                .padding(22.dp),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Icon(RiffIcons.sliders, null, Modifier.size(20.dp), tint = Tokens.OnSurface)
                Spacer(Modifier.width(10.dp))
                Text("Audio", color = Tokens.OnSurface, fontSize = 18.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
                RiffIconButton(RiffIcons.x, onClick = onDismiss, size = 32.dp, iconSize = 16.dp)
            }
            Spacer(Modifier.height(12.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                AudioTabPill("Enhance", RiffIcons.sparkles, tab == "Enhance") { tab = "Enhance" }
                AudioTabPill("Tempo", RiffIcons.sliders, tab == "Tempo") { tab = "Tempo" }
                AudioTabPill("Effects", RiffIcons.sparkles, tab == "Effects") { tab = "Effects" }
                AudioTabPill("Equalizer", RiffIcons.sliders, tab == "Equalizer") { tab = "Equalizer" }
                AudioTabPill("Sleep", RiffIcons.clock, tab == "Sleep") { tab = "Sleep" }
            }
            Spacer(Modifier.height(14.dp))
            Column(
                Modifier.fillMaxWidth().weight(1f, fill = false).verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                when (tab) {
                    "Enhance" -> {
                        Text("High Quality enhancer", color = Tokens.OnSurface, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
                        Text(
                            "The beta HQ enhancer engine (compressor, vocal clarity, air, bass and normalization) is not exposed by Core yet. Tempo, FX, equalizer and the sleep timer below run through Core.",
                            color = Tokens.OnSurfaceVariant, fontSize = 12.sp, lineHeight = 18.sp,
                        )
                    }
                    "Tempo" -> {
                        AudioSliderRow(
                            "Speed (pitch preserved)", "%.2f×".format(s.floatValue("audioSpeed", 1f)),
                            s.floatValue("audioSpeed", 1f), 0.5f..2f, 0.05f, listOf("0.5×", "1×", "2×"),
                        ) { v ->
                            s.setValue("audioSpeed", v.toString()); s.setValue("audioSpeedPitch", "1.0"); applyNow()
                        }
                        AudioSliderRow(
                            "Speed (pitch changes)", "%.2f×".format(s.floatValue("audioSpeedPitch", 1f)),
                            s.floatValue("audioSpeedPitch", 1f), 0.5f..2f, 0.05f, listOf("0.5×", "1×", "2×"),
                        ) { v ->
                            s.setValue("audioSpeedPitch", v.toString()); s.setValue("audioSpeed", "1.0"); applyNow()
                        }
                        AudioSliderRow(
                            "Pitch", "%+.0f st".format(s.floatValue("audioPitch", 0f)),
                            s.floatValue("audioPitch", 0f), -12f..12f, 1f, listOf("-12", "0", "+12"),
                        ) { v -> s.setValue("audioPitch", v.toString()); applyNow() }
                        AudioSliderRow(
                            "Volume gain", "${s.floatValue("audioGain", 100f).roundToInt()}%",
                            s.floatValue("audioGain", 100f), 0f..200f, 5f, listOf("0%", "100%", "200%"),
                        ) { v -> s.setValue("audioGain", v.toString()); applyNow() }
                    }
                    "Effects" -> {
                        AudioSliderRow(
                            "Reverb", "${s.floatValue("audioReverb", 0f).roundToInt()}%",
                            s.floatValue("audioReverb", 0f), 0f..100f, 1f, listOf("0", "50", "100"),
                        ) { v -> s.setValue("audioReverb", v.toString()); applyNow() }
                        AudioSliderRow(
                            "Distortion", "${s.floatValue("audioDistortion", 0f).roundToInt()}%",
                            s.floatValue("audioDistortion", 0f), 0f..100f, 1f, listOf("0", "50", "100"),
                        ) { v -> s.setValue("audioDistortion", v.toString()); applyNow() }
                        AudioSliderRow(
                            "Echo", "${s.floatValue("audioEcho", 0f).roundToInt()}%",
                            s.floatValue("audioEcho", 0f), 0f..100f, 1f, listOf("0", "50", "100"),
                        ) { v -> s.setValue("audioEcho", v.toString()); applyNow() }
                    }
                    "Equalizer" -> {
                        AudioSliderRow(
                            "Low", "%+.0f dB".format(s.floatValue("eqLow", 0f)),
                            s.floatValue("eqLow", 0f), -12f..12f, 1f, listOf("-12", "0", "+12"),
                        ) { v -> s.setValue("eqLow", v.toString()); applyNow() }
                        AudioSliderRow(
                            "Mid", "%+.0f dB".format(s.floatValue("eqMid", 0f)),
                            s.floatValue("eqMid", 0f), -12f..12f, 1f, listOf("-12", "0", "+12"),
                        ) { v -> s.setValue("eqMid", v.toString()); applyNow() }
                        AudioSliderRow(
                            "High", "%+.0f dB".format(s.floatValue("eqHigh", 0f)),
                            s.floatValue("eqHigh", 0f), -12f..12f, 1f, listOf("-12", "0", "+12"),
                        ) { v -> s.setValue("eqHigh", v.toString()); applyNow() }
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            Text("10-band Equalizer", color = Tokens.OnSurface, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
                            RiffOutlineButton("Reset", onClick = {
                                s.setValue("eqBands", "0,0,0,0,0,0,0,0,0,0"); applyNow()
                            }, compact = true)
                        }
                        val freqs = listOf("32", "64", "125", "250", "500", "1k", "2k", "4k", "8k", "16k")
                        val bands = eqBands(s)
                        freqs.forEachIndexed { i, f ->
                            AudioSliderRow(
                                "$f Hz", "%+.0f dB".format(bands[i]),
                                bands[i], -12f..12f, 1f,
                            ) { v ->
                                val next = eqBands(s).toMutableList()
                                next[i] = v
                                s.setValue("eqBands", next.joinToString(",")); applyNow()
                            }
                        }
                    }
                    "Sleep" -> {
                        val status = when (model.sleepTimerMode) {
                            "minutes" -> {
                                val left = ((model.sleepTimerEndsAt - now) / 1000L).coerceAtLeast(0L)
                                "Pauses in %d:%02d".format(left / 60, left % 60)
                            }
                            "end" -> "Pauses at end of track"
                            else -> "Off"
                        }
                        Text(status, color = Tokens.OnSurface, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
                        Text("Fades out and pauses when the timer runs out.", color = Tokens.OnSurfaceVariant, fontSize = 12.sp)
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            listOf(15, 30, 45, 60).forEach { min ->
                                RiffOutlineButton("$min min", onClick = { model.setSleepTimer(min) }, compact = true)
                            }
                        }
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            RiffOutlineButton("End of track", onClick = { model.sleepAtEndOfTrack() }, compact = true)
                            RiffOutlineButton("Turn off", onClick = { model.turnOffSleepTimer() }, compact = true)
                        }
                    }
                }
            }
            Spacer(Modifier.height(14.dp))
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                RiffOutlineButton("Reset audio settings", onClick = {
                    listOf(
                        "audioSpeed", "audioSpeedPitch", "audioPitch", "audioReverb",
                        "audioDistortion", "audioEcho", "audioGain", "eqLow", "eqMid", "eqHigh",
                    ).forEach { s.extra.remove(it) }
                    s.setValue("eqBands", "0,0,0,0,0,0,0,0,0,0")
                    applyNow()
                    model.showToast("Audio settings reset")
                })
                Spacer(Modifier.weight(1f))
                RiffPrimaryButton("Done", onClick = onDismiss)
            }
        }
    }
}

// ------------------------------------------------------- custom lyrics editor

@Composable
fun RiffCustomLyricsDialog(model: AppModel, visible: Boolean, onDismiss: () -> Unit) {
    if (!visible) return
    val current = model.current
    var text by remember { mutableStateOf("") }
    LaunchedEffect(visible, current?.id) {
        if (visible) {
            text = model.lyrics.joinToString("\n") { it.text }
        }
    }
    RiffDialog(visible = true, title = "Custom lyrics editor", onDismiss = onDismiss, width = 520.dp) {
        Text(
            "Paste or type lyrics for the current track. One line per row.",
            color = Tokens.OnSurfaceVariant, fontSize = 12.sp, lineHeight = 18.sp,
        )
        if (current != null) {
            Spacer(Modifier.height(6.dp))
            Text("${current.title} — ${current.artist}", color = Tokens.OnSurfaceVariant, fontSize = 12.sp, fontWeight = FontWeight.Medium)
        }
        Spacer(Modifier.height(10.dp))
        Box(
            Modifier.fillMaxWidth().height(230.dp)
                .clip(RoundedCornerShape(12.dp)).background(Tokens.Highest).padding(12.dp),
        ) {
            BasicTextField(
                value = text,
                onValueChange = { text = it },
                textStyle = TextStyle(color = Tokens.OnSurface, fontSize = 13.sp, lineHeight = 20.sp),
                cursorBrush = SolidColor(Tokens.Primary),
                modifier = Modifier.fillMaxSize(),
            )
        }
        Spacer(Modifier.height(8.dp))
        Text("Tip: use [Instrumental] for tracks with no lyrics. Saving an empty box removes the custom override.", color = Tokens.Outline, fontSize = 11.sp)
        Spacer(Modifier.height(14.dp))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End, verticalAlignment = Alignment.CenterVertically) {
            RiffOutlineButton("Cancel", onClick = onDismiss)
            Spacer(Modifier.width(8.dp))
            RiffPrimaryButton("Save lyrics", onClick = {
                model.saveCustomLyrics(text)
                onDismiss()
            })
        }
    }
}

// ---------------------------------------------------------- sync mode editor

private fun fmtLrcTime(ms: Long): String {
    val totalSec = (ms / 1000).coerceAtLeast(0)
    val m = totalSec / 60
    val s = totalSec % 60
    val cs = ((ms % 1000) / 10).coerceIn(0, 99)
    return "%02d:%02d.%02d".format(m, s, cs)
}

@Composable
fun RiffSyncLyricsDialog(model: AppModel, visible: Boolean, onDismiss: () -> Unit) {
    if (!visible) return
    var texts by remember { mutableStateOf<List<String>>(emptyList()) }
    var times by remember { mutableStateOf<List<Long?>>(emptyList()) }
    var nextIndex by remember { mutableStateOf(0) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(visible, model.current?.id) {
        if (visible) {
            val list = model.lyrics.map { it.text }.filter { it.isNotBlank() }
            texts = list
            times = List(list.size) { null }
            nextIndex = 0
            model.seekTo(0L)
            if (!model.playing) model.togglePlay()
            model.showToast("Click or tap each line when you hear it")
            runCatching { focus.requestFocus() }
        }
    }
    fun record(index: Int) {
        if (index !in texts.indices) return
        val updated = times.toMutableList()
        updated[index] = model.positionMs
        times = updated
        nextIndex = (index + 1).coerceAtMost(texts.size)
    }
    fun restart() {
        times = List(texts.size) { null }
        nextIndex = 0
        model.seekTo(0L)
        model.showToast("Sync restarted")
    }
    fun saveAndExit() {
        val sb = StringBuilder()
        texts.forEachIndexed { i, t ->
            val ms = times.getOrNull(i)
            sb.append("[${fmtLrcTime(ms ?: 0L)}]").append(t).append('\n')
        }
        model.saveCustomLyrics(sb.toString())
        onDismiss()
    }
    val synced = times.count { it != null }
    Box(
        Modifier
            .fillMaxSize()
            .background(Color(0xEE08080C))
            .focusRequester(focus)
            .focusable()
            .onPreviewKeyEvent { ev ->
                if (ev.type == KeyEventType.KeyDown && ev.key == Key.Spacebar) {
                    record(nextIndex)
                    true
                } else false
            }
            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, onClick = {}),
        contentAlignment = Alignment.Center,
    ) {
        Column(
            Modifier.width(540.dp).clip(RoundedCornerShape(28.dp)).background(Tokens.High).padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Row(
                    Modifier.clip(RoundedCornerShape(percent = 50)).background(Color(0x33FF8A80)).padding(horizontal = 10.dp, vertical = 5.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Box(Modifier.size(8.dp).clip(androidx.compose.foundation.shape.CircleShape).background(Color(0xFFFF8A80)))
                    Text("Recording", color = Color(0xFFFFB4AB), fontSize = 11.sp, fontWeight = FontWeight.SemiBold)
                }
                Spacer(Modifier.weight(1f))
                RiffIconButton(RiffIcons.x, onClick = onDismiss, size = 32.dp, iconSize = 16.dp)
            }
            Text("Tap a line or press Space on beat", color = Tokens.OnSurface, fontSize = 17.sp, fontWeight = FontWeight.SemiBold)
            Text("${model.current?.title ?: "No track"} — ${model.current?.artist ?: ""}", color = Tokens.OnSurfaceVariant, fontSize = 12.sp)
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                RiffOutlineButton("Restart", onClick = { restart() }, compact = true)
                Spacer(Modifier.weight(1f))
                Text("$synced / ${texts.size} lines synced", color = Tokens.OnSurfaceVariant, fontSize = 12.sp)
            }
            Column(
                Modifier.fillMaxWidth().heightIn(max = 280.dp)
                    .clip(RoundedCornerShape(14.dp)).background(Tokens.Container)
                    .verticalScroll(rememberScrollState()).padding(6.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                if (texts.isEmpty()) {
                    Text("No lyric lines available for this track. Add custom lyrics first.", color = Tokens.Outline, fontSize = 12.sp, modifier = Modifier.padding(10.dp))
                }
                texts.forEachIndexed { i, line ->
                    val stamp = times.getOrNull(i)?.let { fmtLrcTime(it) } ?: "--:--.--"
                    val active = i == nextIndex
                    Row(
                        Modifier.fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .background(if (active) Tokens.PrimaryContainer else Color.Transparent)
                            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) { record(i) }
                            .padding(horizontal = 10.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Text(stamp, color = if (times.getOrNull(i) != null) Tokens.Primary else Tokens.Outline, fontSize = 11.sp, modifier = Modifier.width(66.dp))
                        Text(line, color = Tokens.OnSurface, fontSize = 13.sp, maxLines = 2)
                    }
                }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                RiffOutlineButton("Cancel", onClick = onDismiss)
                Spacer(Modifier.width(8.dp))
                RiffPrimaryButton("Save and exit", onClick = { saveAndExit() })
            }
        }
    }
}

// -------------------------------------------------------- right panel banner

@Composable
fun RiffBannerBackdrop(url: String, s: UiSettings, modifier: Modifier = Modifier) {
    val bitmap = rememberArtwork(url)
    val fit = s.bannerFit
    val scale = when (fit) {
        "Fit" -> ContentScale.Fit
        "Stretch" -> ContentScale.FillBounds
        else -> ContentScale.Crop
    }
    val blurDp = s.floatValue("bannerBlur", 3f).coerceIn(0f, 12f)
    val opacity = (s.floatValue("bannerOpacity", 100f).coerceIn(20f, 100f) / 100f)
    val fade = (s.floatValue("bannerFade", 100f).coerceIn(0f, 100f) / 100f)
    Box(modifier.clip(RoundedCornerShape(28.dp))) {
        if (bitmap != null) {
            Image(
                bitmap = bitmap,
                contentDescription = null,
                contentScale = scale,
                modifier = Modifier.matchParentSize()
                    .then(if (blurDp > 0f) Modifier.blur(blurDp.dp) else Modifier),
                alpha = opacity,
            )
        }
        Box(
            Modifier.matchParentSize().background(
                Brush.verticalGradient(
                    0f to Tokens.Container.copy(alpha = 0.10f),
                    0.45f to Tokens.Container.copy(alpha = 0.45f),
                    (0.55f + 0.45f * fade) to Tokens.Container.copy(alpha = 0.78f),
                    1f to Tokens.Container.copy(alpha = 0.94f),
                ),
            ),
        )
    }
}

fun bannerUrlFor(current: Track, s: UiSettings): String? {
    if (!s.bannersEnabled) return null
    val media = s.value("bannerMedia", "")
    if (media.isNotBlank() && java.io.File(media).exists()) return media
    if (s.flag("trackBanners", false)) return current.art
    return null
}

// -------------------------------------------------------- playbar visualizer

@Composable
fun PlaybarVisualizer(model: AppModel, s: UiSettings, compact: Boolean, modifier: Modifier = Modifier) {
    if (!s.showVisualizer) return
    val pos = s.value("vizPos", "Compact")
    if (compact != (pos == "Compact")) return
    val tr = rememberInfiniteTransition(label = "playbarViz")
    val t by tr.animateFloat(0f, 1f, infiniteRepeatable(tween(1400, easing = LinearEasing)), label = "playbarVizT")
    val perf = s.performanceMode
    val liquid = s.flag("liquidVisualizer", false)
    val opacity = (s.floatValue("vizOpacity", 22f).coerceIn(5f, 85f) / 100f)
    val sensitivity = (s.floatValue("vizSensitivity", 100f).coerceIn(20f, 250f) / 100f)
    val smoothness = (s.floatValue("vizSmoothness", 55f).coerceIn(0f, 90f) / 100f)
    val accent = androidx.compose.material3.MaterialTheme.colorScheme.primary
    val phase = (if (perf) 0.25f else t) * 2f * Math.PI.toFloat()
    val playing = model.playing
    Canvas(modifier) {
        val w = size.width
        val h = size.height
        val amp = (if (playing) 1f else 0.12f) * sensitivity
        if (liquid) {
            val path = Path()
            val steps = 48
            for (i in 0..steps) {
                val x = w * i / steps
                val p = i.toFloat() / steps * 2f * Math.PI.toFloat()
                val wave = sin(p * 2f + phase * 2f) * 0.35f + sin(p * 3f + phase * 3f) * 0.25f + sin(p * 5f - phase) * 0.12f
                val y = h / 2f + wave * amp * (h * 0.45f) * (1f - 0.35f * smoothness)
                if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
            }
            drawPath(path, accent.copy(alpha = (opacity * 2.2f).coerceAtMost(1f)), style = Stroke(width = 2.dp.toPx()))
        } else {
            val count = if (compact) 7 else 64
            val gap = if (compact) 2.dp.toPx() else 5.dp.toPx()
            val bw = ((w - gap * (count - 1)) / count).coerceAtLeast(1f)
            for (i in 0 until count) {
                val wave = abs(sin((phase * 2f + i * 0.42f).toDouble()).toFloat()) * 0.65f +
                    abs(sin((phase * 3.1f + i * 0.21f).toDouble()).toFloat()) * 0.35f
                val bh = ((0.12f + 0.88f * wave) * amp).coerceIn(0.06f, 1f) * h
                drawRoundRect(
                    color = accent.copy(alpha = (if (compact) 0.9f else opacity).coerceIn(0f, 1f)),
                    topLeft = Offset(i * (bw + gap), (h - bh) / 2f),
                    size = androidx.compose.ui.geometry.Size(bw, bh),
                    cornerRadius = androidx.compose.ui.geometry.CornerRadius(bw / 2f),
                )
            }
        }
    }
}

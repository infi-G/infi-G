// Riff v44.1.1 lyrics word-fill and fullscreen TV karaoke overlay.
// Word classes and timings follow styles.css (.lyric-line / .lyric-word,
// --lyric-ease cubic-bezier(0.786, 0.648, 0, 0.935), 450ms) and app.js
// computeEstimatedWordIndex; the overlay follows .tv-karaoke (tvk-in 400ms,
// tvk-out 300ms cubic-bezier(0.4, 0, 1, 1), tvkOrbit1..4 blobs).

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sin

private val LyricEase = CubicBezierEasing(0.786f, 0.648f, 0f, 0.935f)
private val KaraokeExitEase = CubicBezierEasing(0.4f, 0f, 1f, 1f)

// Riff app.js computeEstimatedWordIndex: char-length weights plus punctuation
// pauses, with a tail weight on the last word.
private fun wordWeights(tokens: List<String>): FloatArray {
    val w = FloatArray(tokens.size)
    for (i in tokens.indices) {
        val t = tokens[i]
        var v = max(1.2f, t.length * 0.45f)
        if (t.endsWith(",") || t.endsWith(";") || t.endsWith(":") || t.endsWith("、") || t.endsWith("，")) v += 1.65f
        else if (t.endsWith(".") || t.endsWith("!") || t.endsWith("?") || t.endsWith("—") || t.endsWith("…")) v += 2.1f
        if (i == tokens.size - 1) v += 0.65f
        w[i] = v
    }
    return w
}

private fun estimatedWordIndex(weights: FloatArray, progress: Float): Int {
    if (weights.isEmpty()) return 0
    if (progress <= 0f) return 0
    if (progress >= 1f) return weights.size
    var total = 0f
    for (v in weights) total += v
    val target = progress * total
    var acc = 0f
    for (i in weights.indices) {
        acc += weights[i]
        if (target <= acc) return i
    }
    return weights.size - 1
}

@Composable
fun RiffLyricsLines(
    model: AppModel,
    modifier: Modifier = Modifier,
    fontSizeSp: Float = 18f,
    karaoke: Boolean = false,
) {
    val settings = LocalRiffSettings.current
    val perf = settings?.performanceMode == true
    val lines = model.lyrics
    if (lines.isEmpty()) return
    val wordEnabled = settings?.flag("karaokeWords", true) ?: true
    val wordMode = wordEnabled && (settings?.value("lyricsMode", "word") ?: "word") != "line"
    val textBase = if (karaoke) Color.White else Tokens.OnSurface
    val now = model.positionMs
    val activeIndex = lines.indexOfLast { (it.startMs ?: 0L) <= now }.coerceAtLeast(0)
    val scroll = rememberScrollState()
    val tops = remember { mutableStateMapOf<Int, Int>() }
    val heights = remember { mutableStateMapOf<Int, Int>() }
    BoxWithConstraints(modifier) {
        val density = LocalDensity.current
        val viewport = with(density) { maxHeight.toPx() }.roundToInt()
        val pad = (viewport * 0.40f).roundToInt()
        LaunchedEffect(activeIndex, tops[activeIndex], viewport) {
            val top = tops[activeIndex] ?: return@LaunchedEffect
            val h = heights[activeIndex] ?: 0
            val target = (top + h / 2 - viewport / 2).coerceIn(0, scroll.maxValue.coerceAtLeast(0))
            if (perf) scroll.scrollTo(target)
            else scroll.animateScrollTo(target, tween(420, easing = Motion.Emphasized))
        }
        Column(
            Modifier.fillMaxWidth().verticalScroll(scroll),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Spacer(Modifier.height(with(density) { pad.toDp() }))
            lines.forEachIndexed { i, line ->
                val start = line.startMs ?: 0L
                val avg = (model.durationMs / max(1, lines.size)).coerceAtLeast(800L)
                val end = lines.getOrNull(i + 1)?.startMs?.takeIf { it > start } ?: (start + avg)
                val progress = if (end > start) ((now - start).toFloat() / (end - start).toFloat()).coerceIn(0f, 1f) else 0f
                RiffLyricLine(
                    text = line.text,
                    active = i == activeIndex,
                    past = i < activeIndex,
                    progress = progress,
                    wordMode = wordMode,
                    karaoke = karaoke,
                    fontSizeSp = fontSizeSp,
                    textBase = textBase,
                    perf = perf,
                    onClick = { line.startMs?.let { model.seekTo(it) } },
                    modifier = Modifier.onGloballyPositioned { c ->
                        tops[i] = c.positionInParent().y.roundToInt()
                        heights[i] = c.size.height
                    },
                )
            }
            Spacer(Modifier.height(with(density) { pad.toDp() }))
        }
    }
}

@Composable
private fun RiffLyricLine(
    text: String,
    active: Boolean,
    past: Boolean,
    progress: Float,
    wordMode: Boolean,
    karaoke: Boolean,
    fontSizeSp: Float,
    textBase: Color,
    perf: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    val alpha by animateFloatAsState(
        targetValue = if (active || hovered) 1f else 0.48f,
        animationSpec = if (perf) tween(0) else tween(450, easing = LyricEase),
        label = "lyricAlpha",
    )
    val primary = androidx.compose.material3.MaterialTheme.colorScheme.primary
    val tokens = remember(text) { text.trim().split(Regex("\\s+")).filter { it.isNotEmpty() } }
    val weights = remember(tokens) { wordWeights(tokens) }
    val currentWord = if (active && wordMode) estimatedWordIndex(weights, progress) else -1
    val annotated = remember(tokens, active, past, currentWord, wordMode, fontSizeSp, primary, textBase) {
        buildAnnotatedString {
            var inParen = false
            tokens.forEachIndexed { idx, tok ->
                if (tok.startsWith("(") || tok.startsWith("[")) inParen = true
                val paren = inParen
                var color = textBase
                if (active && wordMode && idx == currentWord) color = primary
                val weight = FontWeight.SemiBold
                val base = if (paren) SpanStyle(
                    color = color.copy(alpha = if (active) 0.82f else 0.6f),
                    fontSize = (fontSizeSp * 0.72f).sp,
                    fontWeight = weight,
                ) else SpanStyle(color = color, fontWeight = weight)
                withStyle(base) { append(tok) }
                if (idx < tokens.size - 1) append(" ")
                if (tok.endsWith(")") || tok.endsWith("]")) inParen = false
            }
        }
    }
    Text(
        annotated,
        fontSize = fontSizeSp.sp,
        fontWeight = FontWeight.SemiBold,
        lineHeight = (fontSizeSp * 1.45f).sp,
        textAlign = TextAlign.Center,
        modifier = modifier
            .fillMaxWidth()
            .graphicsLayer {
                this.alpha = alpha
                translationY = if (active || perf) 0f else 4.dp.toPx()
            }
            .hoverable(src)
            .clickable(interactionSource = src, indication = null, onClick = onClick)
            .padding(horizontal = 12.dp, vertical = if (karaoke) 12.dp else 6.dp),
    )
}

// ------------------------------------------------------------- TV karaoke

@Composable
fun RiffTvKaraoke(model: AppModel, settings: UiSettings, visible: Boolean, onClose: () -> Unit) {
    val perf = settings.performanceMode
    var rendered by remember { mutableStateOf(false) }
    val enter = remember { Animatable(0f) }
    LaunchedEffect(visible) {
        if (visible) {
            rendered = true
            if (perf) enter.snapTo(1f) else enter.animateTo(1f, tween(400, easing = Motion.Emphasized))
        } else if (rendered) {
            if (!perf) enter.animateTo(0f, tween(300, easing = KaraokeExitEase))
            rendered = false
        }
    }
    if (!rendered) return
    val current = model.current
    val pal = model.palette ?: current?.let { fallbackPalette(it.id) } ?: (Tokens.Primary to Tokens.PrimaryContainer)
    val accent = androidx.compose.material3.MaterialTheme.colorScheme.primary
    var coverMode by remember { mutableStateOf(settings.flag("tvkCoverMode", false)) }
    val linesOk = model.lyricsState == "ok" && model.lyrics.isNotEmpty()
    val showContent = linesOk && !coverMode
    Box(
        Modifier.fillMaxSize().graphicsLayer {
            val p = enter.value
            alpha = p
            val sc = 0.96f + 0.04f * p
            scaleX = sc
            scaleY = sc
            translationY = (1f - p) * 32.dp.toPx()
        }.background(Color(0xFF0A0A0E)),
    ) {
        TvAmbient(pal, perf)
        Canvas(Modifier.fillMaxSize()) {
            drawRect(
                Brush.radialGradient(
                    colors = listOf(Color.Black.copy(alpha = 0.14f), Color.Black.copy(alpha = 0.48f)),
                    center = Offset(size.width / 2f, size.height * 0.45f),
                    radius = max(size.width, size.height) * 0.75f,
                ),
            )
        }
        val vizOn = if (linesOk) settings.flag("vizWithLyrics", true) else settings.flag("vizKaraoke", true)
        if (vizOn) {
            Box(
                Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(start = 64.dp, end = 64.dp, bottom = 20.dp)
                    .graphicsLayer { alpha = (settings.floatValue("karaokeVizOpacity", 85f) / 100f).coerceIn(0f, 1f) },
                contentAlignment = Alignment.BottomCenter,
            ) { TvVisualizer(model.playing, perf) }
        }
        BoxWithConstraints(Modifier.fillMaxSize()) {
            val screenH = maxHeight
            val coverSize = (maxWidth * 0.28f).coerceIn(200.dp, 420.dp)
            val sideW = coverSize + 40.dp
            Column(Modifier.fillMaxSize().padding(top = 48.dp, bottom = 108.dp, start = 56.dp, end = 56.dp)) {
                Row(
                    Modifier.weight(1f).fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.Center,
                ) {
                    if (showContent) {
                        Column(Modifier.width(sideW), horizontalAlignment = Alignment.CenterHorizontally) {
                            TvCoverArtist(model, current, coverSize)
                        }
                        Spacer(Modifier.width(48.dp))
                        RiffLyricsLines(model, Modifier.weight(1f).fillMaxHeight(), fontSizeSp = 30f, karaoke = true)
                    } else {
                        Column(horizontalAlignment = Alignment.CenterHorizontally) {
                            val big = if (coverMode) (screenH * 0.48f).coerceIn(260.dp, 560.dp)
                            else (screenH * 0.36f).coerceIn(220.dp, 440.dp)
                            TvCoverArtist(model, current, big)
                        }
                    }
                }
                Column(
                    Modifier.fillMaxWidth(),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                        TvControlButton(RiffIcons.prev, "Previous", 44.dp, 20.dp) { model.previous() }
                        TvPlayButton(model.playing, accent) { model.togglePlay() }
                        TvControlButton(RiffIcons.next, "Next", 44.dp, 20.dp) { model.next() }
                    }
                    Row(
                        Modifier.widthIn(max = 620.dp).fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Text(fmtTime(model.positionMs), color = Color.White.copy(alpha = 0.7f), fontSize = 12.sp, fontWeight = FontWeight.Medium)
                        RiffSlider(
                            value = if (model.durationMs > 0) model.positionMs.toFloat() / model.durationMs else 0f,
                            range = 0f..1f,
                            onChange = { f -> if (model.durationMs > 0) model.seekTo((f * model.durationMs).toLong()) },
                            modifier = Modifier.weight(1f),
                        )
                        Text(fmtTime(model.durationMs), color = Color.White.copy(alpha = 0.7f), fontSize = 12.sp, fontWeight = FontWeight.Medium)
                    }
                }
            }
            Row(
                Modifier.align(Alignment.TopEnd).padding(top = 28.dp, end = 28.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                TvCircleButton(RiffIcons.sliders, "Lyrics settings") { model.showToast("Karaoke styling uses the Riff defaults") }
                TvCircleButton(RiffIcons.image, "Toggle album cover") {
                    coverMode = !coverMode
                    settings.setFlag("tvkCoverMode", coverMode)
                }
                TvCircleButton(RiffIcons.chevronDown, "Close") { onClose() }
            }
        }
    }
}

@Composable
private fun TvCoverArtist(model: AppModel, current: Track?, coverSize: Dp) {
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (current == null) {
            Text("No track playing", color = Color.White, fontSize = 26.sp, fontWeight = FontWeight.Bold)
            Text("Select a track to listen", color = Color.White.copy(alpha = 0.7f), fontSize = 17.sp)
            return@Column
        }
        RiffArtwork(
            url = current.art, fallbackKey = current.id,
            size = coverSize, radius = 28.dp, iconSize = 64.dp,
        )
        Spacer(Modifier.height(10.dp))
        Text(
            current.title, color = Color.White, fontSize = 26.sp, fontWeight = FontWeight.Bold,
            textAlign = TextAlign.Center, maxLines = 2, overflow = TextOverflow.Ellipsis,
            modifier = Modifier.widthIn(max = coverSize + 60.dp),
        )
        Text(
            current.artist, color = Color.White.copy(alpha = 0.78f), fontSize = 17.sp, fontWeight = FontWeight.Medium,
            textAlign = TextAlign.Center, maxLines = 1, overflow = TextOverflow.Ellipsis,
            modifier = Modifier.widthIn(max = coverSize + 60.dp),
        )
    }
}

@Composable
private fun TvControlButton(icon: ImageVector, desc: String, size: Dp, iconSize: Dp, onClick: () -> Unit) {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    val pressed by src.collectIsPressedAsState()
    Box(
        Modifier.size(size).clip(CircleShape)
            .background(Color.White.copy(alpha = if (pressed) 0.36f else if (hovered) 0.28f else 0.16f))
            .hoverable(src)
            .clickable(interactionSource = src, indication = null, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) { Icon(icon, desc, Modifier.size(iconSize), tint = Color.White) }
}

@Composable
private fun TvPlayButton(playing: Boolean, accent: Color, onClick: () -> Unit) {
    val src = remember { MutableInteractionSource() }
    val pressed by src.collectIsPressedAsState()
    // Riff .tvk-controls .btn-play-pause: 56x56 circle, playing widens to 78
    // with radius 20 using a 200ms jelly cubic-bezier(0.34, 1.56, 0.64, 1).
    val w by animateDpAsState(if (playing) 78.dp else 56.dp, tween(200, easing = Motion.JellyEasing), label = "tvkPlayW")
    val r by animateDpAsState(if (playing) 20.dp else 28.dp, tween(200, easing = Motion.JellyEasing), label = "tvkPlayR")
    Box(
        Modifier.height(56.dp).width(w).clip(RoundedCornerShape(r))
            .background(if (pressed) lerp(accent, Color.White, 0.18f) else accent)
            .clickable(interactionSource = src, indication = null, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            if (playing) RiffIcons.pause else RiffIcons.play,
            if (playing) "Pause" else "Play",
            Modifier.size(26.dp),
            tint = Tokens.OnPrimary,
        )
    }
}

@Composable
private fun TvCircleButton(icon: ImageVector, desc: String, onClick: () -> Unit) {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    Box(
        Modifier.size(44.dp).graphicsLayer {
            val s = if (hovered) 1.05f else 1f
            scaleX = s
            scaleY = s
        }.clip(CircleShape)
            .background(Color.White.copy(alpha = if (hovered) 0.30f else 0.15f))
            .border(1.dp, Color.White.copy(alpha = 0.20f), CircleShape)
            .hoverable(src)
            .clickable(interactionSource = src, indication = null, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) { Icon(icon, desc, Modifier.size(22.dp), tint = Color.White) }
}

private fun key3(a: Float, b: Float, c: Float, p: Float): Float =
    if (p < 0.5f) a + (b - a) * (p / 0.5f) else b + (c - b) * ((p - 0.5f) / 0.5f)

// Riff .tvk-ambient-blob b1..b4 orbit around the screen; tvkOrbit1..4 are
// 17s / 4s / 6s / 22s ease-in-out alternate loops over the four corners.
@Composable
private fun TvAmbient(pal: Pair<Color, Color>, perf: Boolean) {
    val tr = rememberInfiniteTransition(label = "tvkAmbient")
    val raw1 by tr.animateFloat(0f, 1f, infiniteRepeatable(tween(17000, easing = FastOutSlowInEasing), RepeatMode.Reverse), label = "a1")
    val raw2 by tr.animateFloat(0f, 1f, infiniteRepeatable(tween(4000, easing = FastOutSlowInEasing), RepeatMode.Reverse), label = "a2")
    val raw3 by tr.animateFloat(0f, 1f, infiniteRepeatable(tween(6000, easing = FastOutSlowInEasing), RepeatMode.Reverse), label = "a3")
    val raw4 by tr.animateFloat(0f, 1f, infiniteRepeatable(tween(22000, easing = FastOutSlowInEasing), RepeatMode.Reverse), label = "a4")
    val a1 = if (perf) 0.5f else raw1
    val a2 = if (perf) 0.5f else raw2
    val a3 = if (perf) 0.5f else raw3
    val a4 = if (perf) 0.5f else raw4
    Canvas(Modifier.fillMaxSize().clipToBounds()) {
        val w = size.width
        val h = size.height
        val m = max(w, h)
        fun blob(cx: Float, cy: Float, radius: Float, col: Color, alpha: Float) {
            drawCircle(
                brush = Brush.radialGradient(
                    colors = listOf(col.copy(alpha = alpha), col.copy(alpha = alpha * 0.45f), Color.Transparent),
                    center = Offset(cx, cy),
                    radius = radius,
                ),
                radius = radius,
                center = Offset(cx, cy),
            )
        }
        val x1 = key3(-0.15f, 0.05f, -0.05f, a1) * w
        val y1 = key3(-0.10f, 0.10f, 0.20f, a1) * h
        blob(x1, y1, m * (0.55f + 0.10f * a1), pal.first, 0.62f)
        val x2 = key3(1.10f, 0.90f, 0.98f, a2) * w
        val y2 = key3(1.05f, 0.90f, 0.80f, a2) * h
        blob(x2, y2, m * (0.52f + 0.08f * a2), pal.second, 0.58f)
        val x3 = key3(0.70f, 0.55f, 0.80f, a3) * w
        val y3 = key3(0.25f, 0.40f, 0.15f, a3) * h
        blob(x3, y3, m * (0.45f + 0.05f * a3), Tokens.Primary, 0.40f)
        val x4 = key3(0.10f, 0.30f, 0.15f, a4) * w
        val y4 = key3(0.85f, 0.70f, 0.90f, a4) * h
        blob(x4, y4, m * (0.50f + 0.06f * a4), pal.first, 0.40f)
    }
}

@Composable
private fun TvVisualizer(playing: Boolean, perf: Boolean) {
    val tr = rememberInfiniteTransition(label = "tvkViz")
    val t by tr.animateFloat(0f, 1f, infiniteRepeatable(tween(1400, easing = LinearEasing)), label = "tvkT")
    Canvas(Modifier.fillMaxWidth().height(52.dp)) {
        val count = 56
        val gap = 4.dp.toPx()
        val bw = ((size.width - gap * (count - 1)) / count).coerceAtLeast(1f)
        val amp = if (playing) 1f else 0.15f
        val phase = (if (perf) 0.25f else t) * 2f * Math.PI.toFloat()
        for (i in 0 until count) {
            val wave = abs(sin((phase * 2f + i * 0.45f).toDouble()).toFloat()) * 0.7f +
                abs(sin((phase * 3f + i * 0.19f).toDouble()).toFloat()) * 0.3f
            val bh = (0.12f + 0.88f * wave) * amp * size.height
            drawRoundRect(
                color = Color.White,
                topLeft = Offset(i * (bw + gap), size.height - bh),
                size = Size(bw, bh),
                cornerRadius = CornerRadius(min(bw / 2f, 3.dp.toPx())),
            )
        }
    }
}

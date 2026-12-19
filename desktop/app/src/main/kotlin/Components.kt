// Shared Tier A+B components: draggable scrubber (Riff pointer-capture
// seek behaviour), vinyl disc, droplet toasts, shimmer sweep, and the
// M3 settings row primitives used by every Settings section.

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredHeight
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.*

data class ToastData(val id: Long, val message: String, val loading: Boolean = false)

/** Droplet toast: springs up from the bottom centre, auto-dismissed by caller timing. */
@Composable
fun ToastHost(toast: ToastData?) {
    Box(Modifier.fillMaxWidth().padding(bottom = 112.dp), contentAlignment = Alignment.BottomCenter) {
        AnimatedVisibility(
            visible = toast != null,
            enter = slideInVertically(spring(dampingRatio = 0.72f, stiffness = 380f)) { it } +
                fadeIn(Motion.fast()),
            exit = slideOutVertically(Motion.fast()) { it } + fadeOut(Motion.fast()),
        ) {
            Box(
                Modifier
                    .clip(RoundedCornerShape(50))
                    .background(Tokens.Highest)
                    .border(1.dp, Tokens.OutlineVariant, RoundedCornerShape(50))
                    .padding(horizontal = 20.dp, vertical = 12.dp),
            ) {
                Text(toast?.message ?: "", color = Tokens.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.Medium)
            }
        }
    }
}

/**
 * Straight playbar scrubber with a clear seekable hit area: 32dp tall,
 * 8dp inset on both sides, 4dp rail, filled primary progress and a round
 * knob that grows while dragging. Press or drag shows the target time via
 * [onPreview]; release calls [onScrub] with the fraction (0..1) and resumes
 * live progress. Works with mouse press-and-release as well as drag.
 */
@Composable
fun Scrubber(
    progress: Float,
    onScrub: (Float) -> Unit,
    modifier: Modifier = Modifier,
    showKnob: Boolean = true,
    showRail: Boolean = true,
    onPreview: ((Float?) -> Unit)? = null,
) {
    val density = LocalDensity.current
    val padPx = with(density) { 8.dp.toPx() }
    val railPx = with(density) { 4.dp.toPx() }
    val activePx = with(density) { 6.dp.toPx() }
    val knobPx = with(density) { 6.5.dp.toPx() }
    val knobDragPx = with(density) { 8.dp.toPx() }
    val knobInnerInset = with(density) { 2.5.dp.toPx() }
    val primary = MaterialTheme.colorScheme.primary
    val dimRail = Tokens.OnSurface.copy(alpha = 0.24f)

    val dragState = remember { mutableStateOf<Float?>(null) }
    val onScrubState = rememberUpdatedState(onScrub)
    val onPreviewState = rememberUpdatedState(onPreview)
    val latestProgress by rememberUpdatedState(progress.coerceIn(0f, 1f))
    val shown = (dragState.value ?: latestProgress).coerceIn(0f, 1f)

    Box(
        modifier
            .height(32.dp)
            .pointerInput(padPx) {
                awaitPointerEventScope {
                    while (true) {
                        val down = awaitPointerEvent().changes.firstOrNull { it.changedToDown() } ?: continue
                        down.consume()
                        val trackWidth = (size.width.toFloat() - padPx * 2f).coerceAtLeast(1f)
                        fun fractionAt(x: Float): Float = ((x - padPx) / trackWidth).coerceIn(0f, 1f)
                        var frac = fractionAt(down.position.x)
                        dragState.value = frac
                        onPreviewState.value?.invoke(frac)
                        var pointer = down
                        var cancelled = false
                        while (true) {
                            val ev = awaitPointerEvent()
                            val ch = ev.changes.firstOrNull { it.id == down.id }
                            if (ch == null) {
                                cancelled = true
                                break
                            }
                            if (ch.changedToUp()) {
                                pointer = ch
                                break
                            }
                            if (!ch.pressed) {
                                cancelled = true
                                break
                            }
                            frac = fractionAt(ch.position.x)
                            dragState.value = frac
                            onPreviewState.value?.invoke(frac)
                            ch.consume()
                        }
                        val finalFrac = fractionAt(pointer.position.x)
                        dragState.value = finalFrac
                        onPreviewState.value?.invoke(finalFrac)
                        if (!cancelled) onScrubState.value(finalFrac)
                        dragState.value = null
                        onPreviewState.value?.invoke(null)
                    }
                }
            },
        contentAlignment = Alignment.CenterStart,
    ) {
        Canvas(Modifier.fillMaxWidth().height(32.dp)) {
            val w = size.width
            val cy = size.height / 2f
            val startX = padPx
            val endX = (w - padPx).coerceAtLeast(startX)
            val trackW = (endX - startX).coerceAtLeast(0f)
            val dragging = dragState.value != null
            val knobX = (startX + shown * trackW).coerceIn(startX, endX)
            val stroke = if (dragging) activePx else railPx
            if (showRail) {
                drawLine(
                    color = dimRail,
                    start = Offset(startX, cy),
                    end = Offset(endX, cy),
                    strokeWidth = stroke,
                    cap = StrokeCap.Round,
                )
            }
            if (knobX > startX) {
                drawLine(
                    color = primary,
                    start = Offset(startX, cy),
                    end = Offset(knobX, cy),
                    strokeWidth = stroke,
                    cap = StrokeCap.Round,
                )
            }
            if (showKnob) {
                val outer = if (dragging) knobDragPx else knobPx
                drawCircle(Color.White.copy(alpha = 0.92f), radius = outer, center = Offset(knobX, cy))
                drawCircle(primary, radius = outer - knobInnerInset, center = Offset(knobX, cy))
            } else if (knobX > startX) {
                drawCircle(primary, radius = stroke / 2f, center = Offset(knobX, cy))
            }
        }
    }
}

/** Spinning vinyl disc for Now Playing (Riff `vinylSpin`): pauses with playback. */
@Composable
fun VinylDisc(playing: Boolean, size: androidx.compose.ui.unit.Dp, base: Color, label: String, art: String? = null) {
    var rot by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(playing) {
        if (playing) {
            var last = withFrameMillis { it }
            while (true) {
                val now = withFrameMillis { it }
                rot = (rot + (now - last) * 0.036f) % 360f // 10 s per revolution
                last = now
            }
        }
    }
    Box(
        Modifier
            .size(size)
            .graphicsLayer { rotationZ = rot }
            .clip(CircleShape)
            .background(base),
        contentAlignment = Alignment.Center,
    ) {
        Canvas(Modifier.size(size)) {
            val rings = 7
            for (i in 1..rings) {
                drawCircle(
                    color = Color.White.copy(alpha = 0.06f),
                    radius = this.size.minDimension / 2 * (i.toFloat() / (rings + 1)),
                    style = Stroke(width = 2f),
                )
            }
        }
        Box(
            Modifier.size(size * 0.36f).clip(CircleShape).background(base.copy(alpha = 0.85f)),
            contentAlignment = Alignment.Center,
        ) {
            val bitmap = rememberArtwork(art)
            if (bitmap != null) {
                androidx.compose.foundation.Image(
                    bitmap = bitmap,
                    contentDescription = label,
                    contentScale = androidx.compose.ui.layout.ContentScale.Crop,
                    modifier = Modifier.fillMaxSize().clip(CircleShape),
                )
            } else {
                Text(label.take(1), color = Color.White, fontWeight = FontWeight.Bold, fontSize = (size.value * 0.14f).sp)
            }
            Box(Modifier.size(10.dp).clip(CircleShape).background(Color.White.copy(alpha = 0.9f)))
        }
    }
}

/** Horizontal shimmer sweep brush for skeleton cards (Riff `shimmerWave`). */
@Composable
fun shimmerBrush(): Brush {
    val transition = rememberInfiniteTransition(label = "shimmerSweep")
    val p by transition.animateFloat(
        initialValue = 0f, targetValue = 1f,
        animationSpec = infiniteRepeatable(tween(1400)), label = "shimmerP",
    )
    val x = -400f + p * 1200f
    return Brush.linearGradient(
        colors = listOf(
            Tokens.Container.copy(alpha = 0.55f),
            Tokens.High.copy(alpha = 0.95f),
            Tokens.Container.copy(alpha = 0.55f),
        ),
        start = Offset(x, 0f), end = Offset(x + 350f, 0f),
    )
}

// ------------------------------------------------------- settings rows

@Composable
fun SettingSectionTitle(title: String) {
    Text(
        title, color = Tokens.TextPrimary, fontSize = 20.sp, fontWeight = FontWeight.Bold,
        modifier = Modifier.padding(top = 18.dp, bottom = 6.dp),
    )
}

@Composable
fun SettingSwitchRow(title: String, desc: String?, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(R(12.dp))).clickable { onChange(!checked) }
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, color = Tokens.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Medium)
            if (desc != null) Text(desc, color = Tokens.TextMuted, fontSize = 12.5.sp)
        }
        Switch(checked = checked, onCheckedChange = onChange)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SettingChoiceRow(title: String, options: List<String>, selected: String, onSelect: (String) -> Unit) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp)) {
        Text(title, color = Tokens.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Medium)
        Spacer(Modifier.height(8.dp))
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            options.forEach { opt ->
                FilterChip(
                    selected = selected == opt,
                    onClick = { onSelect(opt) },
                    label = { Text(opt) },
                    colors = FilterChipDefaults.filterChipColors(
                        selectedContainerColor = Tokens.PrimaryContainer,
                        selectedLabelColor = Tokens.OnPrimaryContainer,
                    ),
                )
            }
        }
    }
}

@Composable
fun SettingSliderRow(title: String, desc: String?, value: Float, range: ClosedFloatingPointRange<Float>, onChange: (Float) -> Unit, format: (Float) -> String = { "%.2f".format(it) }) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(title, color = Tokens.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Medium)
                if (desc != null) Text(desc, color = Tokens.TextMuted, fontSize = 12.5.sp)
            }
            Text(format(value), color = Tokens.TextSecondary, fontSize = 13.sp)
        }
        Slider(value = value, onValueChange = onChange, valueRange = range)
    }
}

@Composable
fun SettingButtonRow(title: String, desc: String?, buttonLabel: String, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, color = Tokens.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Medium)
            if (desc != null) Text(desc, color = Tokens.TextMuted, fontSize = 12.5.sp)
        }
        Button(
            onClick = onClick,
            colors = ButtonDefaults.buttonColors(containerColor = Tokens.High, contentColor = Tokens.TextPrimary),
            shape = RoundedCornerShape(R(20.dp)),
        ) { Text(buttonLabel) }
    }
}

@Composable
fun SettingInfoRow(title: String, value: String) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(title, color = Tokens.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Medium, modifier = Modifier.weight(1f))
        Text(value, color = Tokens.TextSecondary, fontSize = 13.sp)
    }
}

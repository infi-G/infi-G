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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.*

data class ToastData(val id: Long, val message: String)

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
 * Seek scrubber with Riff's pointer-capture drag: press/drag previews
 * the position (thumb grows), release commits. `wavy` draws the
 * sine progress rail from Riff's "Wavy progress bar" option.
 */
@Composable
fun Scrubber(
    progress: Float,
    onScrub: (Float) -> Unit,
    modifier: Modifier = Modifier,
    wavy: Boolean = false,
    showKnob: Boolean = true,
    onPreview: ((Float?) -> Unit)? = null,
) {
    var preview by remember { mutableStateOf<Float?>(null) }
    val shown = (preview ?: progress).coerceIn(0f, 1f)
    val primary = MaterialTheme.colorScheme.primary
    androidx.compose.foundation.layout.BoxWithConstraints(
        modifier.height(28.dp).scrubPointer(
            onScrub = onScrub,
            onPreview = { frac -> preview = frac; onPreview?.invoke(frac) },
        ),
        contentAlignment = Alignment.CenterStart,
    ) {
        if (wavy) {
            Canvas(Modifier.fillMaxWidth().height(16.dp)) {
                val midY = size.height / 2
                val amp = size.height * 0.32f
                fun wavePath(frac: Float, color: Color) {
                    val p = Path()
                    for (x in 0..size.width.toInt() step 4) {
                        val y = midY + sin(x / 46f) * amp * (if (x / size.width <= frac) 1f else 0.45f)
                        if (x == 0) p.moveTo(0f, y) else p.lineTo(x.toFloat(), y)
                    }
                    drawPath(p, color, style = Stroke(width = 3.5f))
                }
                wavePath(1f, Tokens.Highest)
                wavePath(shown, primary)
                if (showKnob) {
                    val cx = shown * size.width
                    val cy = midY + sin(cx / 46f) * amp
                    drawCircle(Color.White, radius = if (preview != null) 9f else 7f, center = Offset(cx, cy))
                }
            }
        } else {
            val trackH = if (preview != null) 6.dp else 4.dp
            Box(Modifier.fillMaxWidth().height(trackH).clip(RoundedCornerShape(50)).background(Tokens.Highest))
            Box(Modifier.fillMaxWidth(shown).height(trackH).clip(RoundedCornerShape(50)).background(primary))
            if (showKnob) {
                val thumb = if (preview != null) 16.dp else 12.dp
                Box(
                    Modifier
                        .offset(x = maxWidth * shown - thumb / 2)
                        .size(thumb)
                        .clip(CircleShape)
                        .background(Color.White),
                )
            }
        }
    }
}

private fun Modifier.scrubPointer(onScrub: (Float) -> Unit, onPreview: (Float?) -> Unit): Modifier =
    this.then(
        Modifier.pointerInput(Unit) {
            awaitPointerEventScope {
                while (true) {
                    val down = awaitPointerEvent().changes.firstOrNull { it.changedToDown() } ?: continue
                    down.consume()
                    var frac = (down.position.x / size.width.toFloat()).coerceIn(0f, 1f)
                    onPreview(frac)
                    var up = false
                    while (!up) {
                        val ev = awaitPointerEvent()
                        val ch = ev.changes.firstOrNull { it.id == down.id } ?: break
                        if (ch.changedToUp()) {
                            up = true
                        } else {
                            frac = (ch.position.x / size.width.toFloat()).coerceIn(0f, 1f)
                            onPreview(frac)
                            ch.consume()
                        }
                    }
                    onScrub(frac)
                    onPreview(null)
                }
            }
        },
    )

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

// Riff mesh background (Tier A+B UI copy): two soft radial-gradient
// layers drifting with the `meshFloat` keyframes (scale 1 → 1.06 →
// 1.03, translate ±2%), colours crossfading on track change
// (Riff fades mesh opacity over 500ms), anchors draggable in the
// mesh customizer (Settings → Theme → Configure; preview 280×160dp
// with 24dp dots, as in Riff). Soft radial falloff is used instead
// of a blur filter — visually the same mesh, no per-frame blur cost.

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.PI
import kotlin.math.sin

class MeshState {
    var enabled by mutableStateOf(true)
    var brightness by mutableFloatStateOf(1f)
    /** Gradient falloff radius multiplier (Riff "Mesh gradient blur"). */
    var softness by mutableFloatStateOf(1f)
    /** meshFloat cycle seconds; 0 = static (Riff default). */
    var speedSecs by mutableFloatStateOf(0f)
    // Four colour anchors as fractions of width/height (Riff --mesh-p1x…).
    val anchorX = mutableStateListOf(0.20f, 0.85f, 0.70f, 0.30f)
    val anchorY = mutableStateListOf(0.0f, 0.05f, 0.85f, 0.90f)
    val defaultX = listOf(0.20f, 0.85f, 0.70f, 0.30f)
    val defaultY = listOf(0.0f, 0.05f, 0.85f, 0.90f)

    fun resetAnchors() {
        for (i in 0..3) {
            anchorX[i] = defaultX[i]
            anchorY[i] = defaultY[i]
        }
    }
}

/** Drift phase keyframes from Riff's `meshFloat`. Returns scale + translate fractions. */
private fun meshDrift(p: Float): Triple<Float, Float, Float> {
    // stops: 0% (1, 0, 0) · 50% (1.06, .02, .015) · 100% (1.03, -.015, .01)
    fun lerp(a: Float, b: Float, t: Float) = a + (b - a) * t
    return if (p < 0.5f) {
        val t = p * 2f
        Triple(lerp(1f, 1.06f, t), lerp(0f, 0.02f, t), lerp(0f, 0.015f, t))
    } else {
        val t = (p - 0.5f) * 2f
        Triple(lerp(1.06f, 1.03f, t), lerp(0.02f, -0.015f, t), lerp(0.015f, 0.01f, t))
    }
}

@Composable
fun MeshBackground(
    state: MeshState,
    colors: List<Color>,
    performanceMode: Boolean,
    modifier: Modifier = Modifier,
) {
    val animatedColors = colors.take(4).mapIndexed { i, c ->
        val anim by animateColorAsState(c, Motion.emphasized(), label = "meshColor$i")
        anim
    }
    val fade by animateColorAsState(
        if (state.enabled) Color.White else Color.Transparent, Motion.normal(), label = "meshFade",
    )
    val drift = rememberInfiniteTransition(label = "meshFloat")
    val phase by drift.animateFloat(
        initialValue = 0f, targetValue = 1f,
        animationSpec = infiniteRepeatable(
            tween((state.speedSecs.coerceAtLeast(1f) * 1000).toInt(), easing = Motion.Emphasized),
            RepeatMode.Reverse,
        ),
        label = "meshPhase",
    )
    val (scale, txFrac, tyFrac) = if (state.speedSecs > 0f && !performanceMode) {
        meshDrift(phase)
    } else {
        Triple(1f, 0f, 0f)
    }
    val meshAlpha = (fade.red) * state.brightness

    BoxWithConstraints(modifier.fillMaxSize().background(Tokens.BgSolid)) {
        val w = maxWidth
        val h = maxHeight
        Box(
            Modifier.fillMaxSize().graphicsLayer {
                scaleX = scale; scaleY = scale
                translationX = txFrac * w.toPx()
                translationY = tyFrac * h.toPx()
                this.alpha = meshAlpha.coerceIn(0f, 1f)
            },
        ) {
            for (i in 0 until 4) {
                val color = animatedColors.getOrElse(i) { Tokens.PrimaryContainer }
                val blob = w * 0.62f * state.softness
                val cx = w * state.anchorX[i]
                val cy = h * state.anchorY[i]
                Box(
                    Modifier
                        .offset(x = cx - blob / 2, y = cy - blob / 2)
                        .size(blob)
                        .background(
                            Brush.radialGradient(
                                colors = listOf(
                                    color.copy(alpha = 0.85f),
                                    color.copy(alpha = 0.35f),
                                    Color.Transparent,
                                ),
                            ),
                            CircleShape,
                        ),
                )
            }
        }
        // Gentle vignette toward the canvas colour at the edges.
        Box(
            Modifier.fillMaxSize().background(
                Brush.verticalGradient(
                    listOf(
                        Tokens.BgSolid.copy(alpha = 0.25f),
                        Color.Transparent,
                        Tokens.BgSolid.copy(alpha = 0.45f),
                    ),
                ),
            ),
        )
    }
}

@Composable
fun MeshCustomizerSheet(
    visible: Boolean,
    state: MeshState,
    colors: List<Color>,
    onDismiss: () -> Unit,
) {
    androidx.compose.animation.AnimatedVisibility(
        visible = visible,
        enter = androidx.compose.animation.slideInVertically(Motion.emphasized()) { it } +
            androidx.compose.animation.fadeIn(Motion.normal()),
        exit = androidx.compose.animation.slideOutVertically(Motion.normal()) { it } +
            androidx.compose.animation.fadeOut(Motion.fast()),
        modifier = Modifier.fillMaxSize(),
    ) {
        Box(
            Modifier.fillMaxSize()
                .background(Color.Black.copy(alpha = 0.6f))
                .padding(32.dp),
            contentAlignment = Alignment.Center,
        ) {
            Column(
                Modifier
                    .clip(RoundedCornerShape(28.dp))
                    .background(Tokens.Container)
                    .padding(28.dp),
            ) {
                // Preview box 280×160dp with draggable colour dots (Riff).
                BoxWithConstraints(
                    Modifier.width(280.dp).height(160.dp)
                        .clip(RoundedCornerShape(12.dp))
                        .background(Tokens.BgSolid),
                ) {
                    val pw = maxWidth
                    val ph = maxHeight
                    for (i in 0 until 4) {
                        val color = colors.getOrElse(i) { Tokens.Primary }
                        val blob = pw * 0.8f
                        Box(
                            Modifier
                                .offset(
                                    x = pw * state.anchorX[i] - blob / 2,
                                    y = ph * state.anchorY[i] - blob / 2,
                                )
                                .size(blob)
                                .background(
                                    Brush.radialGradient(
                                        listOf(color.copy(alpha = 0.8f), color.copy(alpha = 0.3f), Color.Transparent),
                                    ),
                                    CircleShape,
                                ),
                        )
                        Box(
                            Modifier
                                .offset(
                                    x = pw * state.anchorX[i] - 12.dp,
                                    y = ph * state.anchorY[i] - 12.dp,
                                )
                                .size(24.dp)
                                .clip(CircleShape)
                                .background(color)
                                .pointerInput(i) {
                                    detectDragGestures { change, drag ->
                                        change.consume()
                                        state.anchorX[i] =
                                            ((state.anchorX[i] + drag.x / size.width.coerceAtLeast(1)).coerceIn(0f, 1f))
                                        state.anchorY[i] =
                                            ((state.anchorY[i] + drag.y / size.height.coerceAtLeast(1)).coerceIn(0f, 1f))
                                    }
                                },
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(
                                "${i + 1}", color = Color.White, fontSize = 11.sp,
                                fontWeight = FontWeight.Bold,
                            )
                        }
                    }
                }
                Spacer(Modifier.height(20.dp))
                Text("Mesh gradient", color = Tokens.TextPrimary, fontSize = 18.sp, fontWeight = FontWeight.Bold)
                Spacer(Modifier.height(4.dp))
                Text(
                    "Drag the numbered dots to place the colour meshes. Changes apply live.",
                    color = Tokens.TextMuted, fontSize = 13.sp,
                )
                Spacer(Modifier.height(16.dp))
                Text("Blur", color = Tokens.TextSecondary, fontSize = 13.sp)
                Slider(value = state.softness, onValueChange = { state.softness = it }, valueRange = 0.6f..1.8f)
                Text("Float speed (0 = static)", color = Tokens.TextSecondary, fontSize = 13.sp)
                Slider(value = state.speedSecs, onValueChange = { state.speedSecs = it }, valueRange = 0f..30f)
                Text("Brightness", color = Tokens.TextSecondary, fontSize = 13.sp)
                Slider(value = state.brightness, onValueChange = { state.brightness = it }, valueRange = 0.3f..1.6f)
                Spacer(Modifier.height(8.dp))
                Row {
                    TextButton(onClick = { state.resetAnchors() }) {
                        Text("Reset positions", color = Tokens.TextSecondary)
                    }
                    Spacer(Modifier.weight(1f))
                    TextButton(onClick = onDismiss) {
                        Text("Done", color = Tokens.Primary)
                    }
                }
            }
        }
    }
}

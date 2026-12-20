// Riff widgets — literal ports of Riff v44.1.1 DOM/CSS primitives:
// pill buttons, icon pills, effect switches, m3 dropdowns, theme toggles,
// pill range sliders, search boxes, artwork, track rows and cover cards.

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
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
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupProperties
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.isSecondaryPressed
import androidx.compose.ui.input.pointer.pointerInput
import kotlin.math.hypot
import kotlin.math.roundToInt

/** Riff's `body.sidebar-expanded` uses --panel-bg #111111; right panel #0f0f0f. */
val RiffPanelBg = Color(0xFF111111)
val RiffRightBg = Color(0xFF0F0F0F)

val LocalRiffSettings = staticCompositionLocalOf<UiSettings?> { null }

@Composable
fun RiffIconButton(
    icon: ImageVector,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    size: Dp = 36.dp,
    iconSize: Dp = 18.dp,
    tint: Color = Tokens.OnSurfaceVariant,
    bg: Color = Color.Transparent,
    hoverBg: Color = Tokens.OnSurface.copy(alpha = 0.08f),
    contentDescription: String? = null,
    enabled: Boolean = true,
    shape: RoundedCornerShape = RoundedCornerShape(percent = 50),
) {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    val pressed by src.collectIsPressedAsState()
    val perf = LocalRiffSettings.current?.performanceMode == true
    // Riff: --hl .18s ease (hover 8%, pressed 12%), border-radius .22s
    // cubic-bezier(.2, 0, 0, 1): round buttons go 50% -> 40% on hover.
    val fill by animateColorAsState(
        targetValue = when {
            !enabled -> bg
            pressed -> Tokens.OnSurface.copy(alpha = 0.12f)
            hovered -> hoverBg
            else -> bg
        },
        animationSpec = Motion.fast(), label = "iconFill",
    )
    val radius by animateDpAsState(
        targetValue = size * if (hovered && enabled && !perf) 0.40f else 0.50f,
        animationSpec = tween(if (perf) 0 else 220, easing = Motion.Emphasized),
        label = "iconRadius",
    )
    Box(
        modifier
            .size(size)
            .clip(RoundedCornerShape(radius))
            .background(fill)
            .riffRipple(tint, enabled)
            .hoverable(src, enabled)
            .clickable(interactionSource = src, indication = null, enabled = enabled, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            icon, contentDescription, Modifier.size(iconSize),
            tint = tint.copy(alpha = if (enabled) 1f else 0.38f),
        )
    }
}

@Composable
private fun pillHover(modifier: Modifier, hoverColor: Color): Modifier {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    return modifier
        .hoverable(src)
        .background(if (hovered) hoverColor else Color.Transparent, RoundedCornerShape(percent = 50))
}

@Composable
fun RiffPrimaryButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    icon: ImageVector? = null,
    enabled: Boolean = true,
    filled: Boolean = true,
    compact: Boolean = false,
) {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    val pressed by src.collectIsPressedAsState()
    val perf = LocalRiffSettings.current?.performanceMode == true
    val bg by animateColorAsState(
        targetValue = when {
            !filled -> when {
                pressed -> Tokens.OnSurface.copy(alpha = 0.12f)
                hovered -> Tokens.OnSurface.copy(alpha = 0.10f)
                else -> Color.Transparent
            }
            pressed -> lerp(Tokens.Primary, Tokens.OnSurface, 0.12f)
            hovered -> Tokens.Primary.copy(alpha = 0.9f)
            else -> Tokens.Primary
        },
        animationSpec = Motion.fast(), label = "pillBg",
    )
    // Riff pill buttons morph 28px -> 18px radius on hover (.22s).
    val radius by animateDpAsState(
        if (hovered && enabled && !perf) 18.dp else 28.dp,
        tween(if (perf) 0 else 220, easing = Motion.Emphasized),
        label = "pillRadius",
    )
    val fg = if (filled) Tokens.OnPrimary else Tokens.Primary
    Row(
        modifier
            .height(if (compact) 32.dp else 40.dp)
            .clip(RoundedCornerShape(radius))
            .background(bg)
            .riffRipple(fg, enabled)
            .hoverable(src)
            .clickable(interactionSource = src, indication = null, enabled = enabled, onClick = onClick)
            .padding(horizontal = if (compact) 14.dp else 24.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Center,
    ) {
        if (icon != null) {
            Icon(icon, null, Modifier.size(16.dp), tint = fg.copy(alpha = if (enabled) 1f else 0.5f))
            Spacer(Modifier.width(8.dp))
        }
        Text(
            text, color = fg.copy(alpha = if (enabled) 1f else 0.5f),
            fontSize = if (compact) 12.sp else 14.sp, fontWeight = FontWeight.Medium, maxLines = 1,
        )
    }
}

@Composable
fun RiffOutlineButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    icon: ImageVector? = null,
    enabled: Boolean = true,
    compact: Boolean = false,
) {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    val pressed by src.collectIsPressedAsState()
    val perf = LocalRiffSettings.current?.performanceMode == true
    val bg by animateColorAsState(
        targetValue = when {
            pressed -> lerp(Tokens.Highest, Tokens.OnSurface, 0.12f)
            hovered -> Tokens.Highest
            else -> Tokens.High
        },
        animationSpec = Motion.fast(), label = "outlineBg",
    )
    val radius by animateDpAsState(
        if (hovered && enabled && !perf) 18.dp else 28.dp,
        tween(if (perf) 0 else 220, easing = Motion.Emphasized),
        label = "outlineRadius",
    )
    Row(
        modifier
            .height(if (compact) 32.dp else 40.dp)
            .clip(RoundedCornerShape(radius))
            .background(bg)
            .riffRipple(Tokens.OnSurfaceVariant, enabled)
            .hoverable(src)
            .clickable(interactionSource = src, indication = null, enabled = enabled, onClick = onClick)
            .padding(horizontal = if (compact) 14.dp else 20.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Center,
    ) {
        if (icon != null) {
            Icon(icon, null, Modifier.size(16.dp), tint = Tokens.OnSurfaceVariant)
            Spacer(Modifier.width(8.dp))
        }
        Text(
            text, color = Tokens.OnSurfaceVariant.copy(alpha = if (enabled) 1f else 0.5f),
            fontSize = if (compact) 12.sp else 14.sp, fontWeight = FontWeight.Medium, maxLines = 1,
        )
    }
}

@Composable
fun RiffSwitch(checked: Boolean, modifier: Modifier = Modifier, onCheckedChange: (Boolean) -> Unit) {
    val track by animateColorAsState(if (checked) Tokens.Primary else Tokens.Highest, label = "swTrack")
    val border by animateColorAsState(if (checked) Color.Transparent else Tokens.Outline, label = "swBorder")
    val thumbSize by animateDpAsState(if (checked) 24.dp else 16.dp, label = "swThumbSize")
    val thumbX by animateDpAsState(if (checked) 22.dp else 6.dp, label = "swThumbX")
    val shape = RoundedCornerShape(percent = 50)
    Box(
        modifier
            .size(52.dp, 32.dp)
            .clip(shape)
            .background(track)
            .border(2.dp, border, shape)
            .clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
            ) { onCheckedChange(!checked) },
        contentAlignment = Alignment.CenterStart,
    ) {
        // Riff: off thumb 16x16 @ left 6; active thumb 24x24 @ left 22.
        Box(
            Modifier
                .padding(start = thumbX)
                .size(thumbSize)
                .clip(CircleShape)
                .background(if (checked) Tokens.OnPrimary else Tokens.Outline),
        )
    }
}

@Composable
fun RiffSegmented(
    options: List<String>,
    selected: String,
    onSelect: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier
            .clip(RoundedCornerShape(percent = 50))
            .background(Tokens.Container)
            .padding(4.dp),
        horizontalArrangement = Arrangement.spacedBy(4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        options.forEach { opt ->
            val active = opt == selected
            val src = remember { MutableInteractionSource() }
            val hovered by src.collectIsHoveredAsState()
            Box(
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
                    .clickable(interactionSource = src, indication = null) { onSelect(opt) }
                    .padding(horizontal = 16.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    opt,
                    color = if (active) Tokens.OnSecondaryContainer else Tokens.OnSurfaceVariant,
                    fontSize = 12.sp,
                    fontWeight = if (active) FontWeight.Bold else FontWeight.Medium,
                    maxLines = 1,
                )
            }
        }
    }
}

@Composable
fun RiffDropdown(
    options: List<String>,
    selected: String,
    onSelect: (String) -> Unit,
    modifier: Modifier = Modifier,
    width: Dp? = null,
    menuMinWidth: Dp = 190.dp,
) {
    var open by remember { mutableStateOf(false) }
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    Box(modifier.then(if (width != null) Modifier.width(width) else Modifier)) {
        Row(
            Modifier
                .fillMaxWidth()
                .height(42.dp)
                .clip(RoundedCornerShape(12.dp))
                .background(if (hovered) Tokens.Bright else Tokens.Highest)
                .hoverable(src)
                .clickable(interactionSource = src, indication = null) { open = !open }
                .padding(horizontal = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                selected, color = Tokens.OnSurface, fontSize = 14.sp, fontWeight = FontWeight.Medium,
                maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false),
            )
            Spacer(Modifier.width(8.dp))
            Icon(RiffIcons.chevronDown, null, Modifier.size(16.dp), tint = Tokens.OnSurfaceVariant)
        }
        if (open) {
            Popup(
                alignment = Alignment.TopStart,
                offset = IntOffset(0, 48),
                onDismissRequest = { open = false },
                properties = PopupProperties(focusable = true),
            ) {
                Column(
                    Modifier
                        .widthIn(min = menuMinWidth, max = 320.dp)
                        .heightIn(max = 340.dp)
                        .clip(RoundedCornerShape(18.dp))
                        .background(Color(0xFF141418))
                        .verticalScroll(rememberScrollState())
                        .padding(6.dp),
                ) {
                    options.forEach { opt ->
                        val active = opt == selected
                        val s = remember { MutableInteractionSource() }
                        val h by s.collectIsHoveredAsState()
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .height(40.dp)
                                .clip(RoundedCornerShape(12.dp))
                                .background(
                                    when {
                                        active -> Tokens.OnSurface.copy(alpha = 0.09f)
                                        h -> Tokens.OnSurface.copy(alpha = 0.06f)
                                        else -> Color.Transparent
                                    },
                                )
                                .hoverable(s)
                                .clickable(interactionSource = s, indication = null) {
                                    open = false
                                    onSelect(opt)
                                }
                                .padding(horizontal = 12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                opt, color = Tokens.OnSurface,
                                fontSize = 14.sp,
                                fontWeight = if (active) FontWeight.Medium else FontWeight.Normal,
                                maxLines = 1, overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun RiffSlider(
    value: Float,
    range: ClosedFloatingPointRange<Float>,
    onChange: (Float) -> Unit,
    modifier: Modifier = Modifier,
    step: Float = 0f,
) {
    val density = LocalDensity.current
    var widthPx by remember { mutableStateOf(1f) }
    val thumbPx = with(density) { 6.dp.toPx() }
    val usable = (widthPx - thumbPx).coerceAtLeast(1f)
    val span = (range.endInclusive - range.start).coerceAtLeast(0.0001f)
    val fraction = ((value - range.start) / span).coerceIn(0f, 1f)
    fun setFromX(x: Float) {
        var v = range.start + ((x - thumbPx / 2f) / usable).coerceIn(0f, 1f) * span
        if (step > 0f) {
            v = range.start + Math.round((v - range.start) / step) * step
            v = v.coerceIn(range.start, range.endInclusive)
        }
        onChange(v)
    }
    Canvas(
        modifier
            .height(28.dp)
            .fillMaxWidth()
            .onSizeChanged { widthPx = it.width.toFloat().coerceAtLeast(1f) }
            .pointerInput(range, step) {
                awaitEachGesture {
                    val down = awaitFirstDown()
                    setFromX(down.position.x)
                    down.consume()
                    drag(down.id) { change ->
                        setFromX(change.position.x)
                        change.consume()
                    }
                }
            },
    ) {
        // Riff .sl: 28px host, 16px rails inset 6px, 6px x 28px capsule thumb.
        val w = size.width
        val thumbW = 6.dp.toPx()
        val thumbX = (w - thumbW) * fraction
        val railTop = 6.dp.toPx()
        val railH = 16.dp.toPx()
        val gap = 5.dp.toPx()
        val activeW = (thumbX - gap).coerceAtLeast(0f)
        if (activeW > 0f) {
            val p = Path().apply {
                addRoundRect(
                    RoundRect(
                        Rect(0f, railTop, activeW, railTop + railH),
                        topLeft = CornerRadius(8.dp.toPx()), bottomLeft = CornerRadius(8.dp.toPx()),
                        topRight = CornerRadius(3.dp.toPx()), bottomRight = CornerRadius(3.dp.toPx()),
                    ),
                )
            }
            drawPath(p, Tokens.Primary)
        }
        val inactiveX = thumbX + thumbW + gap
        val inactiveW = (w - inactiveX).coerceAtLeast(0f)
        if (inactiveW > 0f) {
            val p = Path().apply {
                addRoundRect(
                    RoundRect(
                        Rect(inactiveX, railTop, inactiveX + inactiveW, railTop + railH),
                        topLeft = CornerRadius(3.dp.toPx()), bottomLeft = CornerRadius(3.dp.toPx()),
                        topRight = CornerRadius(8.dp.toPx()), bottomRight = CornerRadius(8.dp.toPx()),
                    ),
                )
            }
            drawPath(p, Tokens.OnSurface.copy(alpha = 0.16f))
        }
        drawRoundRect(
            color = Tokens.Primary,
            topLeft = Offset(thumbX, 0f),
            size = Size(thumbW, size.height),
            cornerRadius = CornerRadius(3.dp.toPx()),
        )
    }
}

@Composable
fun RiffSearchBox(
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String,
    modifier: Modifier = Modifier,
    height: Dp = 44.dp,
    fontSize: Int = 16,
    onSubmit: (() -> Unit)? = null,
    bg: Color = Tokens.Container,
    showClear: Boolean = false,
    rawFontSize: Boolean = false,
) {
    val inputFont = if (rawFontSize) (fontSize / 1.1875f).sp else fontSize.sp
    Row(
        modifier
            .height(height)
            .clip(RoundedCornerShape(percent = 50))
            .background(bg)
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(RiffIcons.search, null, Modifier.size(18.dp), tint = Tokens.OnSurfaceVariant)
        Spacer(Modifier.width(10.dp))
        Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
            if (value.isEmpty()) {
                Text(placeholder, color = Tokens.OnSurfaceVariant, fontSize = inputFont, fontWeight = if (rawFontSize) FontWeight.Medium else FontWeight.Normal, maxLines = 1)
            }
            BasicTextField(
                value = value,
                onValueChange = onValueChange,
                singleLine = true,
                textStyle = TextStyle(color = Tokens.OnSurface, fontSize = inputFont, fontWeight = if (rawFontSize) FontWeight.Medium else FontWeight.Normal),
                cursorBrush = SolidColor(Tokens.Primary),
                modifier = Modifier.fillMaxWidth(),
            )
        }
        if (showClear && value.isNotEmpty()) {
            RiffIconButton(
                RiffIcons.x, onClick = { onValueChange("") }, size = 26.dp, iconSize = 14.dp,
                tint = Tokens.OnSurfaceVariant,
            )
        }
    }
}

@Composable
fun RiffTextField(
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String,
    modifier: Modifier = Modifier,
    singleLine: Boolean = true,
    minHeight: Dp = 44.dp,
) {
    Box(
        modifier
            .clip(RoundedCornerShape(12.dp))
            .background(Tokens.Highest)
            .padding(horizontal = 14.dp, vertical = 12.dp),
        contentAlignment = Alignment.CenterStart,
    ) {
        if (value.isEmpty()) Text(placeholder, color = Tokens.Outline, fontSize = 14.sp)
        BasicTextField(
            value = value,
            onValueChange = onValueChange,
            singleLine = singleLine,
            textStyle = TextStyle(color = Tokens.OnSurface, fontSize = 14.sp),
            cursorBrush = SolidColor(Tokens.Primary),
            modifier = Modifier.fillMaxWidth().height(minHeight - 24.dp),
        )
    }
}

/** Shapes offered for the right-panel Now playing cover. */
val RiffCoverShapes = listOf("Rounded", "Square", "Circle", "Hexagon", "Octagon", "Diamond", "Star", "Leaf")

private class RiffPolygonShape(private val kind: String) : Shape {
    override fun createOutline(size: Size, layoutDirection: LayoutDirection, density: Density): Outline {
        val w = size.width
        val h = size.height
        val points = mutableListOf<Offset>()
        fun pt(fx: Float, fy: Float): Offset = Offset(w * fx, h * fy)
        when (kind) {
            "Hexagon" -> points.addAll(listOf(
                pt(0.25f, 0f), pt(0.75f, 0f), pt(1f, 0.5f),
                pt(0.75f, 1f), pt(0.25f, 1f), pt(0f, 0.5f),
            ))
            "Octagon" -> points.addAll(listOf(
                pt(0.29f, 0f), pt(0.71f, 0f), pt(1f, 0.29f), pt(1f, 0.71f),
                pt(0.71f, 1f), pt(0.29f, 1f), pt(0f, 0.71f), pt(0f, 0.29f),
            ))
            "Diamond" -> points.addAll(listOf(
                pt(0.5f, 0f), pt(1f, 0.5f), pt(0.5f, 1f), pt(0f, 0.5f),
            ))
            "Star" -> {
                val cx = w / 2f
                val cy = h / 2f
                val outer = 0.5f * minOf(w, h)
                val inner = outer * 0.44f
                for (i in 0 until 10) {
                    val r = if (i % 2 == 0) outer else inner
                    val a = Math.toRadians((-90 + i * 36).toDouble())
                    points.add(Offset(
                        cx + (r * kotlin.math.cos(a)).toFloat(),
                        cy + (r * kotlin.math.sin(a)).toFloat(),
                    ))
                }
            }
        }
        val path = Path()
        if (points.isNotEmpty()) {
            path.moveTo(points[0].x, points[0].y)
            for (i in 1 until points.size) path.lineTo(points[i].x, points[i].y)
            path.close()
        }
        return Outline.Generic(path)
    }
}

fun riffCoverShape(name: String, cornerRadius: Dp): Shape = when (name) {
    "Circle" -> CircleShape
    // Small rounded corners; old "Squircle" selections map here too.
    "Square", "Squircle" -> RoundedCornerShape(8.dp)
    "Leaf" -> RoundedCornerShape(topStartPercent = 50, topEndPercent = 14, bottomEndPercent = 50, bottomStartPercent = 14)
    "Hexagon", "Octagon", "Diamond", "Star" -> RiffPolygonShape(name)
    else -> RoundedCornerShape(cornerRadius)
}

@Composable
fun RiffArtwork(
    url: String?,
    fallbackKey: String,
    modifier: Modifier = Modifier,
    size: Dp? = null,
    round: Boolean = false,
    radius: Dp = 12.dp,
    shape: Shape? = null,
    iconSize: Dp = 20.dp,
    iconTint: Color? = null,
) {
    val clipShape = shape ?: if (round) CircleShape else RoundedCornerShape(radius)
    val coverPx = LocalRiffSettings.current?.coverMaxPx ?: 1500
    val art = rememberCoverArtworkState(url, fallbackKey, coverPx)
    // Riff cover placeholder: flat surface-container-highest with a music-note
    // icon (.sp-tile-cover / .sp-card-cover-empty), never a coloured gradient.
    // While the real cover is still downloading the tile carries the shimmer.
    val base = modifier
        .then(if (size != null) Modifier.size(size) else Modifier)
        .clip(clipShape)
        .background(Tokens.Highest)
    Box(base, contentAlignment = Alignment.Center) {
        if (art.bitmap != null) {
            Image(
                bitmap = art.bitmap, contentDescription = null,
                contentScale = ContentScale.Crop, modifier = Modifier.matchParentSize(),
            )
        } else if (art.loading) {
            Box(Modifier.matchParentSize().riffShimmer())
        } else {
            Icon(
                RiffIcons.music, null, Modifier.size(iconSize),
                tint = iconTint ?: Tokens.OnSurfaceVariant,
            )
        }
    }
}

@Composable
fun RiffSectionTitle(text: String, icon: ImageVector? = null, modifier: Modifier = Modifier, trailing: (@Composable () -> Unit)? = null) {
    Row(modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        if (icon != null) {
            Icon(icon, null, Modifier.size(20.dp), tint = Tokens.OnSurface)
            Spacer(Modifier.width(10.dp))
        }
        Text(text, color = Tokens.OnSurface, fontSize = 22.sp, fontWeight = FontWeight.Bold)
        if (trailing != null) {
            Spacer(Modifier.weight(1f))
            trailing()
        }
    }
}

@Composable
fun RiffEmpty(text: String, modifier: Modifier = Modifier, action: (@Composable () -> Unit)? = null) {
    Column(modifier.fillMaxWidth().padding(vertical = 32.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Text(text, color = Tokens.Outline, fontSize = 13.sp)
        if (action != null) {
            Spacer(Modifier.height(14.dp))
            action()
        }
    }
}

@Composable
fun RiffLoading(modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth().padding(vertical = 40.dp), contentAlignment = Alignment.Center) {
        androidx.compose.material3.CircularProgressIndicator(
            color = Tokens.Primary, strokeWidth = 2.5.dp, modifier = Modifier.size(26.dp),
        )
    }
}

data class RiffMenuItem(
    val label: String = "",
    val icon: ImageVector? = null,
    val active: Boolean = false,
    val divider: Boolean = false,
    val danger: Boolean = false,
    val onClick: () -> Unit = {},
)

/** Riff `.riff-ctx-menu`: dark rounded popup for track actions. */
@Composable
fun RiffContextMenu(
    expanded: Boolean,
    onDismiss: () -> Unit,
    items: List<RiffMenuItem>,
    offset: IntOffset = IntOffset(8, 40),
    alignment: Alignment = Alignment.TopStart,
) {
    if (!expanded || items.isEmpty()) return
    Popup(
        alignment = alignment,
        offset = offset,
        onDismissRequest = onDismiss,
        properties = PopupProperties(focusable = true),
    ) {
        Column(
            Modifier
                .width(240.dp)
                .heightIn(max = 420.dp)
                .clip(RoundedCornerShape(12.dp))
                .background(Color(0xFF18181C))
                .verticalScroll(rememberScrollState())
                .padding(8.dp),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            items.forEach { item ->
                if (item.divider) {
                    Box(
                        Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 10.dp, vertical = 4.dp)
                            .height(1.dp)
                            .background(Tokens.OutlineVariant.copy(alpha = 0.4f)),
                    )
                } else {
                    val src = remember { MutableInteractionSource() }
                    val hovered by src.collectIsHoveredAsState()
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .height(40.dp)
                            .clip(RoundedCornerShape(10.dp))
                            .background(
                                when {
                                    hovered && item.danger -> Color(0x28FF5449)
                                    hovered -> Tokens.OnSurface.copy(alpha = 0.10f)
                                    else -> Color.Transparent
                                },
                            )
                            .hoverable(src)
                            .clickable(interactionSource = src, indication = null) {
                                onDismiss()
                                item.onClick()
                            }
                            .padding(horizontal = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        if (item.icon != null) {
                            Icon(
                                item.icon, null, Modifier.size(18.dp),
                                tint = when {
                                    item.danger && hovered -> Color(0xFFFFB4AB)
                                    item.active -> Tokens.Primary
                                    else -> Tokens.OnSurfaceVariant
                                },
                            )
                        }
                        Text(
                            item.label,
                            color = when {
                                item.danger && hovered -> Color(0xFFFFB4AB)
                                item.active -> Tokens.Primary
                                else -> Tokens.OnSurface
                            },
                            fontSize = 13.5.sp,
                            fontWeight = if (item.active) FontWeight.SemiBold else FontWeight.Medium,
                            maxLines = 1,
                        )
                    }
                }
            }
        }
    }
}

/** Riff `.explicit-badge`: 14x14, radius 3, 9px/800, #9e9ba8 background,
 *  #121212 letter, placed before the artist name. */
@Composable
fun RiffExplicitBadge() {
    Box(
        Modifier
            .size(14.dp)
            .clip(RoundedCornerShape(3.dp))
            .background(Color(0xFF9E9BA8)),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            "E", color = Color(0xFF121212), fontSize = 9.sp,
            fontWeight = FontWeight.ExtraBold, lineHeight = 9.sp,
        )
    }
}

val LocalRiffTrackMenu = staticCompositionLocalOf<((Track) -> List<RiffMenuItem>)?> { null }

fun trackMenuItems(model: AppModel, track: Track, showLike: Boolean = false): List<RiffMenuItem> {
    val items = mutableListOf<RiffMenuItem>()
    if (showLike) {
        val liked = track.id in model.likedIds
        items.add(
            RiffMenuItem(
                if (liked) "Unlike" else "Like",
                if (liked) RiffIcons.heartFilled else RiffIcons.heart,
            ) { model.toggleLike(track) },
        )
    }
    items.add(RiffMenuItem("Add to playlist", RiffIcons.plusList) { model.openAddToPlaylist(track) })
    items.add(RiffMenuItem("Play next", RiffIcons.next) { model.playNext(track) })
    items.add(RiffMenuItem("Add to queue", RiffIcons.queue) { model.addToQueue(track) })
    if (!track.album.isNullOrBlank()) {
        items.add(RiffMenuItem("Open album", RiffIcons.disc) { model.openAlbumForTrack(track) })
    }
    if (track.artist.isNotBlank() && !track.artist.equals("Unknown artist", true)) {
        items.add(RiffMenuItem("Go to artist", RiffIcons.person) { model.openArtistForTrack(track) })
    }
    items.add(RiffMenuItem(divider = true))
    items.add(RiffMenuItem("Add to library", RiffIcons.library) { model.addToLibrary(track) })
    items.add(RiffMenuItem("Share link", RiffIcons.share) { model.shareTrack(track) })
    items.add(RiffMenuItem("Download", RiffIcons.download) { model.downloadTrack(track) })
    return items
}

fun Modifier.riffSecondaryClick(onSecondary: () -> Unit): Modifier = this.pointerInput(Unit) {
    awaitPointerEventScope {
        while (true) {
            val event = awaitPointerEvent()
            if (event.type == PointerEventType.Press && event.buttons.isSecondaryPressed) {
                event.changes.forEach { it.consume() }
                onSecondary()
            }
        }
    }
}

@Composable
fun RiffTrackRow(
    track: Track,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    index: Int? = null,
    playing: Boolean = false,
    liked: Boolean = false,
    onLike: (() -> Unit)? = null,
    onMore: (() -> Unit)? = null,
    onRemove: (() -> Unit)? = null,
    durationText: String? = null,
    customMenu: List<RiffMenuItem>? = null,
) {
    val settings = LocalRiffSettings.current
    val showExplicit = settings?.let { it.flag("showExplicitTag", true) } ?: true
    val rounded = settings?.roundedCards ?: false
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    val shape = RoundedCornerShape(if (rounded) 20.dp else 10.dp)
    val menuBuilder = LocalRiffTrackMenu.current
    val menuItems = customMenu ?: menuBuilder?.invoke(track) ?: emptyList()
    var menuOpen by remember { mutableStateOf(false) }
    Box(modifier) {
        Row(
            Modifier
                .fillMaxWidth()
                .clip(shape)
                .background(
                    when {
                        playing -> Tokens.High
                        hovered -> Tokens.Container
                        else -> Color.Transparent
                    },
                )
                .riffRipple(Tokens.OnSurface)
                .hoverable(src)
                .riffSecondaryClick { if (menuItems.isNotEmpty()) menuOpen = true }
                .clickable(interactionSource = src, indication = null, onClick = onClick)
                .padding(horizontal = 18.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (index != null) {
                Box(Modifier.width(24.dp), contentAlignment = Alignment.CenterStart) {
                    Text(
                        index.toString(), color = if (playing) Tokens.Primary else Tokens.Outline,
                        fontSize = 12.sp, fontWeight = if (playing) FontWeight.Bold else FontWeight.Normal,
                    )
                }
                Spacer(Modifier.width(16.dp))
            }
            RiffArtwork(
                url = track.art, fallbackKey = track.id, size = 44.dp, radius = 10.dp, iconSize = 18.dp,
            )
            Spacer(Modifier.width(16.dp))
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Text(
                    track.title, color = if (playing) Tokens.Primary else Tokens.OnSurface,
                    fontSize = 14.sp, fontWeight = FontWeight.Medium,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                Row(verticalAlignment = Alignment.CenterVertically) {
                    if (track.explicit && showExplicit) {
                        RiffExplicitBadge()
                        Spacer(Modifier.width(6.dp))
                    }
                    Text(
                        track.artist, color = Tokens.OnSurfaceVariant, fontSize = 12.sp,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            Spacer(Modifier.width(12.dp))
            Text(
                durationText ?: track.duration, color = Tokens.Outline, fontSize = 12.sp,
                modifier = Modifier.padding(end = 4.dp),
            )
            Row(
                Modifier.width(if (onRemove != null) 112.dp else 76.dp).alpha(if (hovered || playing) 1f else 0f),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (onLike != null) {
                    RiffIconButton(
                        icon = if (liked) RiffIcons.heartFilled else RiffIcons.heart,
                        onClick = onLike, size = 32.dp, iconSize = 16.dp,
                        tint = if (liked) Tokens.Primary else Tokens.OnSurfaceVariant,
                        contentDescription = "Like",
                    )
                }
                if (onMore != null || menuItems.isNotEmpty()) {
                    RiffIconButton(
                        RiffIcons.more,
                        onClick = { if (menuItems.isNotEmpty()) menuOpen = true else onMore?.invoke() },
                        size = 32.dp, iconSize = 16.dp,
                        contentDescription = "More options",
                    )
                }
                if (onRemove != null) {
                    RiffIconButton(
                        RiffIcons.trash, onClick = onRemove, size = 32.dp, iconSize = 16.dp,
                        tint = Tokens.Error, contentDescription = "Remove",
                    )
                }
            }
        }
        RiffContextMenu(
            menuOpen, { menuOpen = false }, menuItems, IntOffset(0, 42),
            alignment = Alignment.TopEnd,
        )
    }
}

@Composable
fun RiffAlbumCard(
    album: AlbumUi,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    width: Dp = 150.dp,
) {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    Column(
        modifier
            .width(width)
            .hoverable(src)
            .clickable(interactionSource = src, indication = null, onClick = onClick),
    ) {
        RiffArtwork(
            url = album.thumb, fallbackKey = "album:" + album.browseId,
            size = width, radius = 16.dp, iconSize = 34.dp,
        )
        Spacer(Modifier.height(10.dp))
        Text(
            album.title, color = if (hovered) Tokens.Primary else Tokens.OnSurface,
            fontSize = 14.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
        Text(
            listOfNotNull(album.artist, album.year ?: album.trackCount?.let { "$it tracks" }).joinToString(" • "),
            color = Tokens.Outline, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
fun RiffArtistCard(
    artist: ArtistUi,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    width: Dp = 128.dp,
) {
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    Column(
        modifier
            .width(width)
            .hoverable(src)
            .clickable(interactionSource = src, indication = null, onClick = onClick),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        RiffArtwork(
            url = artist.thumb, fallbackKey = "artist:" + artist.browseId,
            size = width, round = true, iconSize = 32.dp,
        )
        Spacer(Modifier.height(8.dp))
        Text(
            artist.name, color = if (hovered) Tokens.Primary else Tokens.OnSurface,
            fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis,
            textAlign = TextAlign.Center,
        )
        Text(
            "Artist", color = Tokens.Outline, fontSize = 11.sp, textAlign = TextAlign.Center,
        )
    }
}

/** Riff's in-app app icon drawn in the sidebar banner (custom home icon). */
@Composable
fun RiffHomeAppIcon(size: Dp) {
    val shape = RoundedCornerShape(size * 0.23f)
    Box(Modifier.size(size).clip(shape).background(Color(0xFF141418))) {
        Canvas(Modifier.matchParentSize()) {
            val w = this.size.width
            val h = this.size.height
            // Red diagonal wedge over the dark sticker tile.
            drawPath(
                androidx.compose.ui.graphics.Path().apply {
                    moveTo(0f, h * 0.26f)
                    lineTo(w * 0.38f, h * 0.20f)
                    lineTo(w * 0.63f, h)
                    lineTo(0f, h)
                    close()
                },
                color = Color(0xFFF03B2A),
            )
            // White wavy cloud ring.
            val cx = w * 0.45f
            val cy = h * 0.50f
            val dots = 10
            for (i in 0 until dots) {
                val a = (i.toFloat() / dots) * (Math.PI.toFloat() * 2f)
                drawCircle(
                    color = Color.White,
                    radius = w * 0.105f,
                    center = Offset(cx + kotlin.math.cos(a) * w * 0.20f, cy + kotlin.math.sin(a) * h * 0.215f),
                )
            }
            // Cyan vector-path handles.
            val cyan = Color(0xFF57C7FF)
            drawLine(cyan, Offset(cx, cy), Offset(w * 0.84f, h * 0.26f), strokeWidth = w * 0.018f)
            drawLine(cyan, Offset(cx, cy), Offset(w * 0.82f, h * 0.64f), strokeWidth = w * 0.018f)
            drawLine(cyan, Offset(cx, cy), Offset(w * 0.14f, h * 0.84f), strokeWidth = w * 0.018f)
            listOf(
                Offset(w * 0.12f, h * 0.28f), Offset(w * 0.15f, h * 0.82f),
                Offset(w * 0.84f, h * 0.26f), Offset(w * 0.82f, h * 0.64f),
            ).forEach { drawCircle(cyan, w * 0.026f, it) }
        }
    }
}

@Composable
fun RiffCard(
    modifier: Modifier = Modifier,
    bg: Color = Tokens.Container,
    radius: Dp = 18.dp,
    padding: Dp = 16.dp,
    content: @Composable BoxScope.() -> Unit,
) {
    Box(
        modifier
            .clip(androidx.compose.foundation.shape.RoundedCornerShape(radius))
            .background(bg)
            .padding(padding),
        content = content,
    )
}

// ------------------------------------------------------------------- motion
// Riff m3FadeUp: 350ms cubic-bezier(0.2, 0, 0, 1) backwards from opacity 0 and
// translateY(10px). Sidebar rows use sbRowFadeIn: 240ms from opacity 0,
// translateY(8px), scale(0.985), delayed min(index, 12) * 20ms.

@Composable
fun RiffFadeUp(
    modifier: Modifier = Modifier,
    delayMs: Int = 0,
    durationMs: Int = 350,
    shiftDp: Dp = 10.dp,
    scaleFrom: Float = 1f,
    content: @Composable () -> Unit,
) {
    val perf = LocalRiffSettings.current?.performanceMode == true
    val progress = remember { Animatable(if (perf) 1f else 0f) }
    LaunchedEffect(Unit) {
        if (!perf) {
            if (delayMs > 0) delay(delayMs.toLong())
            progress.animateTo(1f, tween(durationMs, easing = Motion.Emphasized))
        }
    }
    Box(modifier.graphicsLayer {
        val p = progress.value
        alpha = p
        translationY = (1f - p) * shiftDp.toPx()
        val sc = scaleFrom + (1f - scaleFrom) * p
        scaleX = sc
        scaleY = sc
    }) { content() }
}

// Riff m3ContainerOpen: 400ms cubic-bezier(0.2, 0, 0, 1) both, opacity 0 -> 1,
// translateY(16px) -> 0, scale(0.96) -> 1, origin top centre. Riff swaps the
// view at once and plays this on the new view only.

@Composable
fun RiffViewEnter(key: Any, content: @Composable () -> Unit) {
    val perf = LocalRiffSettings.current?.performanceMode == true
    val progress = remember(key) { Animatable(if (perf) 1f else 0f) }
    LaunchedEffect(key) {
        if (!perf) progress.animateTo(1f, tween(400, easing = Motion.Emphasized))
    }
    Box(Modifier.fillMaxSize().graphicsLayer {
        val p = progress.value
        alpha = p
        translationY = (1f - p) * 16.dp.toPx()
        val sc = 0.96f + 0.04f * p
        scaleX = sc
        scaleY = sc
        transformOrigin = TransformOrigin(0.5f, 0f)
    }) { content() }
}

// ------------------------------------------------------------ ripple/shimmer

// Riff click ripple: .ripple 550ms cubic-bezier(.2, 0, 0, 1), scale(0) -> 1,
// opacity .16 -> 0, blur 2px, spawned at the pointer inside the clipped host.
@Composable
fun Modifier.riffRipple(color: Color = Tokens.OnSurface, enabled: Boolean = true): Modifier {
    val perf = LocalRiffSettings.current?.performanceMode == true
    if (perf || !enabled) return this
    val scope = rememberCoroutineScope()
    val progress = remember { Animatable(0f) }
    var center by remember { mutableStateOf(Offset.Zero) }
    return this
        .pointerInput(enabled) {
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false)
                center = down.position
                scope.launch {
                    progress.snapTo(0f)
                    progress.animateTo(1f, tween(550, easing = Motion.Emphasized))
                }
                waitForUpOrCancellation()
            }
        }
        .drawBehind {
            val p = progress.value
            if (p <= 0f || p >= 1f) return@drawBehind
            val c = center
            val dx = maxOf(c.x, size.width - c.x)
            val dy = maxOf(c.y, size.height - c.y)
            val maxR = hypot(dx.toDouble(), dy.toDouble()).toFloat()
            val radius = (maxR * p).coerceAtLeast(1f)
            val a = 0.16f * (1f - p)
            drawCircle(
                brush = Brush.radialGradient(
                    colors = listOf(color.copy(alpha = a), color.copy(alpha = a * 0.9f), Color.Transparent),
                    center = c,
                    radius = radius,
                ),
                radius = radius,
                center = c,
            )
        }
}

// Riff .skeleton-shimmer: container-high base with a white 8% gradient band
// sweeping left to right over 1.4s (shimmerWave). Off in performance mode.
@Composable
fun Modifier.riffShimmer(): Modifier {
    val perf = LocalRiffSettings.current?.performanceMode == true
    val tr = rememberInfiniteTransition(label = "shimmer")
    val phase by tr.animateFloat(
        initialValue = -1f, targetValue = 1f,
        animationSpec = infiniteRepeatable(tween(1400, easing = LinearEasing)),
        label = "shimmerPhase",
    )
    return drawWithContent {
        drawContent()
        if (perf) return@drawWithContent
        val w = size.width.coerceAtLeast(1f)
        val x = phase * w
        drawRect(
            brush = Brush.linearGradient(
                colors = listOf(Color.Transparent, Color.White.copy(alpha = 0.12f), Color.Transparent),
                start = Offset(x - w * 0.45f, 0f),
                end = Offset(x + w * 0.45f, 0f),
            ),
        )
    }
}

@Composable
fun RiffSkeleton(modifier: Modifier = Modifier, shape: Shape = RoundedCornerShape(12.dp)) {
    Box(modifier.clip(shape).background(Tokens.Highest).riffShimmer())
}

// Riff artistPaneSlideIn: 260ms cubic-bezier(0.2, 0, 0, 1) both, from
// opacity 0, translateY(10px), scale(0.99) to rest.
@Composable
fun RiffPaneEnter(key: Any, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val perf = LocalRiffSettings.current?.performanceMode == true
    val progress = remember(key) { Animatable(if (perf) 1f else 0f) }
    LaunchedEffect(key) { if (!perf) progress.animateTo(1f, tween(260, easing = Motion.Emphasized)) }
    Box(modifier.graphicsLayer {
        val p = progress.value
        alpha = p
        translationY = (1f - p) * 10.dp.toPx()
        val sc = 0.99f + 0.01f * p
        scaleX = sc
        scaleY = sc
    }) { content() }
}

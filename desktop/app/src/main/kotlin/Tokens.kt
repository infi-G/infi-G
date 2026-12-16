// infi-G desktop shell — Riff-exact design tokens (Tier A+B UI copy).
//
// Values transcribed from Riff's renderer CSS custom properties
// (`styles.css` :root, Material 3 token ladder) and reimplemented in
// Compose. Riff is MIT-licensed; no code is copied — measurements and
// colour values are data, recorded here as the provenance note.
// Font: Inter (SIL OFL 1.1, see resources/fonts/OFL.txt), substituted
// for Riff's proprietary Google Sans per owner decision; a font
// picker lands in Settings later.

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.tween
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

object Tokens {
    // Material 3 surface ladder (Riff :root, exact hex).
    val BgSolid = Color(0xFF121214)
    val Lowest = Color(0xFF0D0E0F)
    val Low = Color(0xFF1A1B1E)
    val Container = Color(0xFF1E1F22)
    val High = Color(0xFF28292C)
    val Highest = Color(0xFF333438)
    val Bright = Color(0xFF38383A)

    val Primary = Color(0xFF1DB954)
    val OnPrimary = Color(0xFF003915)
    val PrimaryContainer = Color(0xFF005321)
    val OnPrimaryContainer = Color(0xFF6FFBBE)
    val SecondaryContainer = Color(0xFF4A4458)
    val OnSecondaryContainer = Color(0xFFE8DEF8)
    val Error = Color(0xFFF2B8B5)
    val OnError = Color(0xFF601410)

    val OnSurface = Color(0xFFE6E6E8)
    val OnSurfaceVariant = Color(0xFFCAC4D0)
    val Outline = Color(0xFF938F99)
    val OutlineVariant = Color(0xFF49454F)

    // Legacy aliases (previous spike names) mapped onto the ladder.
    val Canvas = BgSolid
    val Surface = Low
    val Card = Container
    val CardAlt = High
    val Hairline = OutlineVariant
    val TextPrimary = OnSurface
    val TextSecondary = OnSurfaceVariant
    val TextMuted = Color(0xFF938F99)
    val Negative = Error
    val Warning = Color(0xFFFFA42B)
    val Info = Color(0xFF539DF5)
    val AccentDefault = Primary

    // Geometry (Riff measurements).
    val PagePad = 24.dp
    val SidebarDefault = 288.dp
    val SidebarMin = 200.dp
    val SidebarMax = 420.dp
    val EngineWidth = 435.dp
    val EngineGap = 16.dp
    val ShelfArt = 168.dp
    val Gap = 16.dp
    val CardRadius = 16.dp
    val MiniPlayerHeight = 84.dp
    val TitleBarHeight = 52.dp
    val RailWidth = SidebarDefault
    val RailCollapsed = 76.dp
}

// Corner-radius scale from Settings (Riff "Corner radius" option:
// Default / Sharp / Extra round). Multiplies every shaped surface.
val LocalRadiusScale = staticCompositionLocalOf { 1f }

@Composable
fun R(dp: Dp): Dp = dp * LocalRadiusScale.current

// Material 3 motion tokens (Riff :root --transition-*).
object Motion {
    val Emphasized = CubicBezierEasing(0.2f, 0f, 0f, 1f)
    val HoverInEasing = CubicBezierEasing(0.1f, 0.9f, 0.2f, 1f)
    val JellyEasing = CubicBezierEasing(0.34f, 1.56f, 0.64f, 1f)

    fun <T> fast() = tween<T>(150, easing = Emphasized)
    fun <T> normal() = tween<T>(200, easing = Emphasized)
    fun <T> m3() = tween<T>(350, easing = Emphasized)
    fun <T> emphasized() = tween<T>(400, easing = Emphasized)
    fun <T> hoverIn() = tween<T>(70, easing = HoverInEasing)
    fun <T> hoverOut() = tween<T>(100, easing = Emphasized)
}

// Inter (OFL): Compose Desktop loads every font file in the
// classpath resource directory "fonts" (src/main/resources/fonts).
@OptIn(androidx.compose.ui.text.ExperimentalTextApi::class)
private fun loadInterFamily(): FontFamily = FontFamily("fonts")

object InterFont {
    val family: FontFamily by lazy { loadInterFamily() }
}

fun interTypography(): androidx.compose.material3.Typography {
    val t = androidx.compose.material3.Typography()
    fun s(style: TextStyle) = style.copy(fontFamily = InterFont.family)
    return androidx.compose.material3.Typography(
        displayLarge = s(t.displayLarge), displayMedium = s(t.displayMedium),
        displaySmall = s(t.displaySmall), headlineLarge = s(t.headlineLarge),
        headlineMedium = s(t.headlineMedium), headlineSmall = s(t.headlineSmall),
        titleLarge = s(t.titleLarge), titleMedium = s(t.titleMedium),
        titleSmall = s(t.titleSmall), bodyLarge = s(t.bodyLarge),
        bodyMedium = s(t.bodyMedium), bodySmall = s(t.bodySmall),
        labelLarge = s(t.labelLarge), labelMedium = s(t.labelMedium),
        labelSmall = s(t.labelSmall),
    )
}

/** Applies Settings → Interface scale options (UI scale + font scale). */
@Composable
fun ScaleProvider(uiScale: Float, fontScale: Float, radiusScale: Float, content: @Composable () -> Unit) {
    val base = LocalDensity.current
    val scaled = androidx.compose.ui.unit.Density(
        density = base.density * uiScale,
        fontScale = base.fontScale * fontScale,
    )
    CompositionLocalProvider(
        LocalDensity provides scaled,
        LocalRadiusScale provides radiusScale,
        content = content,
    )
}

// Riff-exact design tokens, transcribed from Riff v44.1.1 styles.css
// (MIT, rootscripts) and its computed 1280x800 reference. Riff renders
// with body zoom 0.945 and font-scale 1.1875; ScaleProvider applies the
// same 0.945 base density so every measurement below is the literal CSS
// value from Riff. Font: Inter (SIL OFL), substituted for Google Sans.

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.tween
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

object Tokens {
    // Riff "obsidian lavender" Material 3 ladder (computed 2026-12-16).
    val BgSolid = Color(0xFF0A0A0A)
    val Lowest = Color(0xFF080808)
    val Low = Color(0xFF0D0D0D)          // main content card
    val Container = Color(0xFF121212)     // sidebar / cards
    val High = Color(0xFF171717)
    val Highest = Color(0xFF1C1C1C)
    val Bright = Color(0xFF2A2A2A)

    val Primary = Color(0xFFA49FE0)
    val OnPrimary = Color(0xFF211D49)
    val PrimaryContainer = Color(0x2EA49FE0) // rgba(164,159,224,.18)
    val OnPrimaryContainer = Color(0xFFA49FE0)
    val SecondaryContainer = Color(0xFF32313F)
    val OnSecondaryContainer = Color(0xFFD0CFE3)
    val Error = Color(0xFFFFB4AB)
    val OnError = Color(0xFF690005)

    val OnSurface = Color(0xFFE2E2E9)
    val OnSurfaceVariant = Color(0xFFC4C6D0)
    val Outline = Color(0xFF8E8E99)
    val OutlineVariant = Color(0xFF3A3A42)

    // Aliases kept for shared components.
    val Canvas = BgSolid
    val Surface = Low
    val Card = Container
    val CardAlt = High
    val Hairline = OutlineVariant
    val TextPrimary = OnSurface
    val TextSecondary = OnSurfaceVariant
    val TextMuted = Outline
    val Negative = Error
    val Warning = Color(0xFFFFA42B)
    val Info = Color(0xFF539DF5)
    val AccentDefault = Primary

    // Riff geometry (CSS px, unzoomed).
    val TitleBarHeight = 40.dp
    val TopNavHeight = 64.dp
    val SidebarWidth = 288.dp
    val SidebarRail = 80.dp
    val SidebarMin = 200.dp
    val SidebarMax = 420.dp
    val RightPanelWidth = 340.dp
    val PlaybarHeight = 96.dp
    val AppGap = 8.dp
    val PagePad = 20.dp
    val CardRadius = 28.dp
    val RightPanelRadius = 28.dp
    val MiniPlayerHeight = 96.dp

    // Legacy geometry names used by older shared code.
    val SidebarDefault = SidebarWidth
    val EngineWidth = 435.dp
    val EngineGap = AppGap
    val ShelfArt = 180.dp
    val Gap = 16.dp
    val RailWidth = SidebarWidth
    val RailCollapsed = SidebarRail

    // Type sizes after Riff's 1.1875 font scale.
    val FsRoot = 19f
    val FsH2 = 26.125f
    val FsCardTitle = 15.5f
    val FsBody = 15.44f
    val FsTrackTitle = 16.625f
    val FsTrackSub = 14.25f
    val FsSmall = 14.25f
}

val LocalRadiusScale = staticCompositionLocalOf { 1f }

@Composable
fun R(dp: Dp): Dp = dp * LocalRadiusScale.current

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

/** Riff body zoom 0.945 plus Settings → UI scale and Font scale. */
@Composable
fun ScaleProvider(uiScale: Float, fontScale: Float, radiusScale: Float, content: @Composable () -> Unit) {
    val base = LocalDensity.current
    val scaled = androidx.compose.ui.unit.Density(
        // Riff default UI scale is 105% (body zoom = 0.9 * uiScale).
        density = base.density * 0.9f * uiScale,
        // Riff's body has font-scale 1.1875; CSS rules sized in em/rem or with
        // calc(px * var(--font-scale)) render at that factor inside the zoomed body.
        fontScale = fontScale * 1.1875f,
    )
    CompositionLocalProvider(
        LocalDensity provides scaled,
        LocalRadiusScale provides radiusScale,
        content = content,
    )
}

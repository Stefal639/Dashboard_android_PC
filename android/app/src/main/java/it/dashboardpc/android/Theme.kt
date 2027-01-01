package it.dashboardpc.android

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.unit.dp

internal val Background = Color(0xFF0C0B0A)
private val Surface = Color(0xFF191614)

/** Lascia intravedere lo sfondo. */
internal val Tile = Surface.copy(alpha = 0.82f)
internal val Danger = Color(0xFFB3403A)
internal val TextPrimary = Color(0xFFF4F2F0)
internal val TextSecondary = Color(0xFFA9A4A0)

/** Per i riquadri troppo alti per essere delle pillole. */
internal val TileShape = RoundedCornerShape(28.dp)
internal val PillShape = CircleShape

private val DefaultAccent = Color(0xFF4DA3FF)
internal val LocalAccent = staticCompositionLocalOf { DefaultAccent }

/** Il colore principale scelto in Windows. */
internal val Accent: Color
    @Composable @ReadOnlyComposable get() = LocalAccent.current

internal val TileActive: Color
    @Composable @ReadOnlyComposable get() = LocalAccent.current.copy(alpha = 0.32f).compositeOver(Surface)

/** Un colore come `#D98C5A`, schiarito se sul fondo scuro si vedrebbe poco. */
internal fun parseAccent(text: String?): Color {
    val rgb = text?.removePrefix("#")?.toLongOrNull(16) ?: return DefaultAccent
    var color = Color(0xFF000000 or rgb)
    while (color.luminance() < 0.3f) color = lerp(color, Color.White, 0.1f)
    return color
}

/** Fondo scuro per il testo che altrimenti starebbe direttamente sullo sfondo. */
internal fun Modifier.plate(shape: Shape = TileShape) = clip(shape).background(Tile)

/** Una pillola scura con il bordo del colore scelto in Windows. */
@Composable
internal fun Modifier.pill(color: Color = Tile, shape: Shape = PillShape) =
    clip(shape).background(color).border(1.5.dp, Accent.copy(alpha = 0.75f), shape)

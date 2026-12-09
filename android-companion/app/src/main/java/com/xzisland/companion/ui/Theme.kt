package com.xzisland.companion.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

object XzPalette {
    val DarkBg = Color(0xFF0C0E14)
    val DarkSurface = Color(0xFF141822)
    val DarkSurfaceHigh = Color(0xFF1C2230)
    val DarkInk = Color(0xFFEEF2FF)
    val DarkSecondary = Color(0xFF98A2B8)
    val DarkHairline = Color(0x1AFFFFFF)

    val LightBg = Color(0xFFF5F7FB)
    val LightSurface = Color(0xFFFFFFFF)
    val LightSurfaceHigh = Color(0xFFE9EEF6)
    val LightInk = Color(0xFF111827)
    val LightSecondary = Color(0xFF5B6478)
    val LightHairline = Color(0x1A0F172A)

    val OkDark = Color(0xFF34D399)
    val OkLight = Color(0xFF059669)
    val WarnDark = Color(0xFFFBBF24)
    val WarnLight = Color(0xFFD97706)
    val ErrDark = Color(0xFFF87171)
    val ErrLight = Color(0xFFDC2626)
}

private val DarkScheme = darkColorScheme(
    primary = XzPalette.DarkInk,
    onPrimary = XzPalette.DarkBg,
    secondary = XzPalette.DarkSecondary,
    onSecondary = XzPalette.DarkBg,
    background = XzPalette.DarkBg,
    onBackground = XzPalette.DarkInk,
    surface = XzPalette.DarkSurface,
    onSurface = XzPalette.DarkInk,
    surfaceVariant = XzPalette.DarkSurfaceHigh,
    onSurfaceVariant = XzPalette.DarkSecondary,
    outline = XzPalette.DarkHairline,
    outlineVariant = XzPalette.DarkHairline,
    error = XzPalette.ErrDark,
)

private val LightScheme = lightColorScheme(
    primary = XzPalette.LightInk,
    onPrimary = Color.White,
    secondary = XzPalette.LightSecondary,
    onSecondary = Color.White,
    background = XzPalette.LightBg,
    onBackground = XzPalette.LightInk,
    surface = XzPalette.LightSurface,
    onSurface = XzPalette.LightInk,
    surfaceVariant = XzPalette.LightSurfaceHigh,
    onSurfaceVariant = XzPalette.LightSecondary,
    outline = XzPalette.LightHairline,
    outlineVariant = XzPalette.LightHairline,
    error = XzPalette.ErrLight,
)

@Composable
fun XzCompanionTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    content: @Composable () -> Unit,
) {
    MaterialTheme(
        colorScheme = if (darkTheme) DarkScheme else LightScheme,
        content = content,
    )
}

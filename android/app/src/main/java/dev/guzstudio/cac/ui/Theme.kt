package dev.guzstudio.cac.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.compositeOver

/** cac's own colours, for what Material has no name for (`warning`, `raised`…). Generated from `app/src/index.css`. */
internal val LocalPalette = staticCompositionLocalOf { LightPalette }

@Composable
fun CacTheme(dark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    val palette = if (dark) DarkPalette else LightPalette
    // The dark borders and tints carry alpha, and Material stacks surfaces:
    // painted over the background they stay the tone they were designed with.
    fun solid(colour: androidx.compose.ui.graphics.Color) = colour.compositeOver(palette.background)
    val base = if (dark) darkColorScheme() else lightColorScheme()
    val scheme = base.copy(
        primary = palette.primary,
        onPrimary = palette.primaryForeground,
        primaryContainer = solid(palette.sidebarAccent),
        onPrimaryContainer = palette.sidebarAccentForeground,
        secondary = palette.primary,
        onSecondary = palette.primaryForeground,
        secondaryContainer = solid(palette.sidebarAccent),
        onSecondaryContainer = palette.sidebarAccentForeground,
        tertiary = palette.info,
        background = palette.background,
        onBackground = palette.foreground,
        surface = palette.background,
        onSurface = palette.foreground,
        surfaceVariant = palette.muted,
        onSurfaceVariant = palette.mutedForeground,
        surfaceTint = palette.background,
        surfaceContainerLowest = palette.background,
        surfaceContainerLow = palette.card,
        surfaceContainer = palette.sidebar,
        surfaceContainerHigh = palette.popover,
        surfaceContainerHighest = palette.popover,
        error = palette.destructive,
        onError = palette.background,
        errorContainer = palette.destructive.copy(alpha = 0.12f).compositeOver(palette.background),
        onErrorContainer = palette.destructive,
        outline = solid(palette.borderStrong),
        outlineVariant = solid(palette.border),
    )
    CompositionLocalProvider(LocalPalette provides palette) { MaterialTheme(colorScheme = scheme, typography = CacTypography, content = content) }
}

package com.conduit.sync

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialExpressiveTheme
import androidx.compose.material3.MotionScheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat

internal fun Color.withTargetLuminance(target: Float): Color {
    val goal = target.coerceIn(0f, 1f)
    val current = luminance()
    if (kotlin.math.abs(current - goal) < 0.0004f) return this
    val pole = if (current < goal) Color.White else Color.Black
    var lo = 0f
    var hi = 1f
    var best = this
    repeat(20) {
        val mid = (lo + hi) * 0.5f
        val candidate = lerp(this, pole, mid)
        best = candidate
        val lum = candidate.luminance()
        if ((current < goal && lum < goal) || (current > goal && lum > goal)) {
            lo = mid
        } else {
            hi = mid
        }
    }
    return best
}

/**
 * Enforces crisp Material 3 Expressive dark surface elevation steps so cards (`surfaceContainerLow`),
 * inner controls (`surfaceContainer`), and secondary labels (`onSurfaceVariant`) stay unmistakably
 * distinct on both the fixed Indigo palette and dynamic wallpaper palettes.
 */
internal fun ensureDarkSurfaceContrast(
    scheme: ColorScheme,
    preserveWallpaperHue: Boolean,
): ColorScheme {
    val seed =
        if (preserveWallpaperHue) {
            lerp(Color(0xFF232836), scheme.primary, 0.14f)
        } else {
            Color(0xFF242A3A)
        }
    val background = seed.withTargetLuminance(0.0048f)
    val containerLowest = seed.withTargetLuminance(0.0024f)
    val surfaceDim = seed.withTargetLuminance(0.0036f)
    val containerLow = seed.withTargetLuminance(0.0390f)
    val container = seed.withTargetLuminance(0.0630f)
    val containerHigh = seed.withTargetLuminance(0.0770f)
    val containerHighest = seed.withTargetLuminance(0.0920f)
    val surfaceBright = seed.withTargetLuminance(0.1160f)
    val onSurfaceVariant =
        if (scheme.onSurfaceVariant.luminance() >= 0.690f) {
            scheme.onSurfaceVariant
        } else {
            scheme.onSurfaceVariant.withTargetLuminance(0.695f)
        }
    return scheme.copy(
        background = background,
        surface = background,
        surfaceVariant = container,
        onSurfaceVariant = onSurfaceVariant,
        surfaceDim = surfaceDim,
        surfaceBright = surfaceBright,
        surfaceContainerLowest = containerLowest,
        surfaceContainerLow = containerLow,
        surfaceContainer = container,
        surfaceContainerHigh = containerHigh,
        surfaceContainerHighest = containerHighest,
    )
}

/** Public Material 3 Expressive API with authentic tonal surfaces and native dynamic color. */
@Composable
internal fun ConduitTheme(
    darkOverride: Boolean? = null,
    motionOverride: Boolean? = null,
    content: @Composable () -> Unit,
) {
    val dark =
        darkOverride ?: when (Settings.themeMode) {
            "dark" -> true
            "light" -> false
            else -> isSystemInDarkTheme()
        }
    val context = LocalContext.current
    val view = LocalView.current
    SideEffect {
        val activity =
            generateSequence<Context>(view.context) { current ->
                (current as? ContextWrapper)?.baseContext?.takeIf { it !== current }
            }.filterIsInstance<Activity>().firstOrNull()
        if (activity != null) {
            val bars = WindowCompat.getInsetsController(activity.window, view)
            bars.isAppearanceLightStatusBars = !dark
            bars.isAppearanceLightNavigationBars = !dark
        }
    }
    val colors =
        when {
            Settings.wallpaperAccent && Build.VERSION.SDK_INT >= 31 -> {
                if (dark) {
                    ensureDarkSurfaceContrast(
                        dynamicDarkColorScheme(context),
                        preserveWallpaperHue = true,
                    )
                } else {
                    dynamicLightColorScheme(context)
                }
            }

            dark -> {
                ensureDarkSurfaceContrast(
                    darkColorScheme(
                        primary = Color(0xFFA8C7FA),
                        onPrimary = Color(0xFF062E6F),
                        primaryContainer = Color(0xFF0842A0),
                        onPrimaryContainer = Color(0xFFD3E3FD),
                        inversePrimary = Color(0xFF0B57D0),
                        secondary = Color(0xFFBEC6DC),
                        onSecondary = Color(0xFF283041),
                        secondaryContainer = Color(0xFF2B3447),
                        onSecondaryContainer = Color(0xFFDAE2F9),
                        tertiary = Color(0xFFD8BAFF),
                        onTertiary = Color(0xFF391F5A),
                        tertiaryContainer = Color(0xFF4F3473),
                        onTertiaryContainer = Color(0xFFEEDBFF),
                        error = Color(0xFFFFB4AB),
                        onError = Color(0xFF690005),
                        errorContainer = Color(0xFF93000A),
                        onErrorContainer = Color(0xFFFFDAD6),
                        background = Color(0xFF0D0F16),
                        onBackground = Color(0xFFE5E8F2),
                        surface = Color(0xFF0D0F16),
                        onSurface = Color(0xFFE5E8F2),
                        surfaceVariant = Color(0xFF3E4558),
                        onSurfaceVariant = Color(0xFFD4DAE9),
                        outline = Color(0xFF959DB2),
                        outlineVariant = Color(0xFF4F576E),
                        scrim = Color.Black,
                        inverseSurface = Color(0xFFE5E8F2),
                        inverseOnSurface = Color(0xFF2B2F3A),
                    ),
                    preserveWallpaperHue = false,
                )
            }

            else -> {
                lightColorScheme(
                    primary = Color(0xFF0B57D0),
                    onPrimary = Color.White,
                    primaryContainer = Color(0xFFD3E3FD),
                    onPrimaryContainer = Color(0xFF041E49),
                    inversePrimary = Color(0xFFA8C7FA),
                    secondary = Color(0xFF565E71),
                    onSecondary = Color.White,
                    secondaryContainer = Color(0xFFDAE2F9),
                    onSecondaryContainer = Color(0xFF131C2B),
                    tertiary = Color(0xFF684D8C),
                    onTertiary = Color.White,
                    tertiaryContainer = Color(0xFFEEDBFF),
                    onTertiaryContainer = Color(0xFF230844),
                    error = Color(0xFFBA1A1A),
                    onError = Color.White,
                    errorContainer = Color(0xFFFFDAD6),
                    onErrorContainer = Color(0xFF410002),
                    background = Color(0xFFF8F9FD),
                    onBackground = Color(0xFF191C22),
                    surface = Color(0xFFF8F9FD),
                    onSurface = Color(0xFF191C22),
                    surfaceVariant = Color(0xFFE1E5F0),
                    onSurfaceVariant = Color(0xFF44474F),
                    outline = Color(0xFF747780),
                    outlineVariant = Color(0xFFC4C6D0),
                    scrim = Color.Black,
                    inverseSurface = Color(0xFF2E3138),
                    inverseOnSurface = Color(0xFFF0F1F7),
                    surfaceDim = Color(0xFFD9DCE5),
                    surfaceBright = Color(0xFFF8F9FD),
                    surfaceContainerLowest = Color.White,
                    surfaceContainerLow = Color(0xFFF2F4FA),
                    surfaceContainer = Color(0xFFECEFF7),
                    surfaceContainerHigh = Color(0xFFE6EAF3),
                    surfaceContainerHighest = Color(0xFFE0E4EE),
                )
            }
        }
    val motionEnabled = motionOverride ?: rememberSystemMotionEnabled()
    CompositionLocalProvider(LocalConduitMotion provides motionEnabled) {
        MaterialExpressiveTheme(
            colorScheme = colors,
            motionScheme = MotionScheme.expressive(),
            typography =
                Typography(
                    headlineLarge = TextStyle(fontSize = 24.sp, lineHeight = 32.sp, fontWeight = FontWeight.SemiBold),
                    headlineMedium = TextStyle(fontSize = 22.sp, lineHeight = 28.sp, fontWeight = FontWeight.SemiBold),
                    titleLarge = TextStyle(fontSize = 20.sp, lineHeight = 26.sp, fontWeight = FontWeight.Medium),
                    titleMedium = TextStyle(fontSize = 16.sp, lineHeight = 22.sp, fontWeight = FontWeight.SemiBold),
                    titleSmall = TextStyle(fontSize = 14.sp, lineHeight = 20.sp, fontWeight = FontWeight.Medium),
                    bodyLarge = TextStyle(fontSize = 17.sp, lineHeight = 24.sp),
                    bodyMedium = TextStyle(fontSize = 14.sp, lineHeight = 20.sp),
                    bodySmall = TextStyle(fontSize = 12.sp, lineHeight = 17.sp),
                    labelLarge = TextStyle(fontSize = 14.sp, lineHeight = 20.sp, fontWeight = FontWeight.Medium),
                    labelMedium = TextStyle(fontSize = 12.sp, lineHeight = 16.sp, fontWeight = FontWeight.Medium),
                    labelSmall = TextStyle(fontSize = 11.sp, lineHeight = 15.sp),
                ),
            content = content,
        )
    }
}

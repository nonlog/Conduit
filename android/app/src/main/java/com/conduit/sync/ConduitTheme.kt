@file:OptIn(androidx.compose.material3.ExperimentalMaterial3ExpressiveApi::class)

package com.conduit.sync

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialExpressiveTheme
import androidx.compose.material3.MotionScheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat

internal val LocalConduitDarkTheme = staticCompositionLocalOf { false }

internal fun fixedDarkColorScheme(): ColorScheme =
    darkColorScheme(
        primary = Color(0xFFA8C8FF),
        onPrimary = Color(0xFF003061),
        primaryContainer = Color(0xFF13467F),
        onPrimaryContainer = Color(0xFFD6E3FF),
        inversePrimary = Color(0xFF285EA7),
        secondary = Color(0xFFBCC7DC),
        onSecondary = Color(0xFF263141),
        secondaryContainer = Color(0xFF394659),
        onSecondaryContainer = Color(0xFFD8E3F8),
        tertiary = Color(0xFFDDBCE2),
        onTertiary = Color(0xFF3F2846),
        tertiaryContainer = Color(0xFF573E5D),
        onTertiaryContainer = Color(0xFFFAD8FE),
        error = Color(0xFFFFB4AB),
        onError = Color(0xFF690005),
        errorContainer = Color(0xFF93000A),
        onErrorContainer = Color(0xFFFFDAD6),
        background = Color(0xFF0F131A),
        onBackground = Color(0xFFE2E6F0),
        surface = Color(0xFF0F131A),
        onSurface = Color(0xFFE2E6F0),
        surfaceVariant = Color(0xFF414753),
        onSurfaceVariant = Color(0xFFC3C8D6),
        outline = Color(0xFF8D929F),
        outlineVariant = Color(0xFF414753),
        scrim = Color.Black,
        inverseSurface = Color(0xFFE2E6F0),
        inverseOnSurface = Color(0xFF2D3038),
        surfaceDim = Color(0xFF0F131A),
        surfaceBright = Color(0xFF353942),
        surfaceContainerLowest = Color(0xFF0A0E14),
        surfaceContainerLow = Color(0xFF171B23),
        surfaceContainer = Color(0xFF1B2029),
        surfaceContainerHigh = Color(0xFF262B35),
        surfaceContainerHighest = Color(0xFF313641),
    )

internal fun fixedLightColorScheme(): ColorScheme =
    lightColorScheme(
        primary = Color(0xFF1B56A8),
        onPrimary = Color.White,
        primaryContainer = Color(0xFFD6E3FF),
        onPrimaryContainer = Color(0xFF001B3D),
        inversePrimary = Color(0xFFA8C8FF),
        secondary = Color(0xFF535F72),
        onSecondary = Color.White,
        secondaryContainer = Color(0xFFD7E3F9),
        onSecondaryContainer = Color(0xFF101C2C),
        tertiary = Color(0xFF6D5575),
        onTertiary = Color.White,
        tertiaryContainer = Color(0xFFF6D9FF),
        onTertiaryContainer = Color(0xFF27132F),
        error = Color(0xFFBA1A1A),
        onError = Color.White,
        errorContainer = Color(0xFFFFDAD6),
        onErrorContainer = Color(0xFF410002),
        background = Color(0xFFF7F9FF),
        onBackground = Color(0xFF181C22),
        surface = Color(0xFFF7F9FF),
        onSurface = Color(0xFF181C22),
        surfaceVariant = Color(0xFFDFE2EE),
        onSurfaceVariant = Color(0xFF434750),
        outline = Color(0xFF737781),
        outlineVariant = Color(0xFFC3C6D2),
        scrim = Color.Black,
        inverseSurface = Color(0xFF2D3038),
        inverseOnSurface = Color(0xFFEEF0F8),
        surfaceDim = Color(0xFFD8DAE2),
        surfaceBright = Color(0xFFF9FAFF),
        surfaceContainerLowest = Color.White,
        surfaceContainerLow = Color(0xFFF1F3FA),
        surfaceContainer = Color(0xFFEBEEF6),
        surfaceContainerHigh = Color(0xFFE5E8F0),
        surfaceContainerHighest = Color(0xFFDFE2EA),
    )

private val ConduitShapes =
    Shapes(
        extraSmall = RoundedCornerShape(8.dp),
        small = RoundedCornerShape(12.dp),
        medium = RoundedCornerShape(18.dp),
        large = RoundedCornerShape(22.dp),
        largeIncreased = RoundedCornerShape(26.dp),
        extraLarge = RoundedCornerShape(28.dp),
        extraLargeIncreased = RoundedCornerShape(32.dp),
        extraExtraLarge = RoundedCornerShape(48.dp),
    )

private val ConduitTypography =
    Typography(
        headlineLarge =
            TextStyle(
                fontSize = 24.sp,
                lineHeight = 32.sp,
                fontWeight = FontWeight.Bold,
                letterSpacing = (-0.3).sp,
            ),
        headlineMedium =
            TextStyle(
                fontSize = 22.sp,
                lineHeight = 28.sp,
                fontWeight = FontWeight.SemiBold,
                letterSpacing = (-0.2).sp,
            ),
        headlineSmall =
            TextStyle(
                fontSize = 20.sp,
                lineHeight = 26.sp,
                fontWeight = FontWeight.SemiBold,
                letterSpacing = (-0.15).sp,
            ),
        titleLarge =
            TextStyle(
                fontSize = 19.sp,
                lineHeight = 25.sp,
                fontWeight = FontWeight.SemiBold,
            ),
        titleMedium =
            TextStyle(
                fontSize = 16.sp,
                lineHeight = 22.sp,
                fontWeight = FontWeight.SemiBold,
            ),
        titleSmall =
            TextStyle(
                fontSize = 13.sp,
                lineHeight = 18.sp,
                fontWeight = FontWeight.SemiBold,
                letterSpacing = 0.2.sp,
            ),
        bodyLarge =
            TextStyle(
                fontSize = 16.sp,
                lineHeight = 22.sp,
                fontWeight = FontWeight.Medium,
            ),
        bodyMedium =
            TextStyle(
                fontSize = 14.sp,
                lineHeight = 20.sp,
            ),
        bodySmall =
            TextStyle(
                fontSize = 12.5.sp,
                lineHeight = 18.sp,
            ),
        labelLarge =
            TextStyle(
                fontSize = 14.sp,
                lineHeight = 20.sp,
                fontWeight = FontWeight.SemiBold,
            ),
        labelMedium =
            TextStyle(
                fontSize = 12.sp,
                lineHeight = 16.sp,
                fontWeight = FontWeight.SemiBold,
            ),
        labelSmall =
            TextStyle(
                fontSize = 11.sp,
                lineHeight = 15.sp,
                fontWeight = FontWeight.Medium,
            ),
    )

/** Material 3 Expressive theme with pure native Material You wallpaper colors & HCT tonal elevation. */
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
                if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
            }
            dark -> fixedDarkColorScheme()
            else -> fixedLightColorScheme()
        }
    val motionEnabled = motionOverride ?: rememberSystemMotionEnabled()
    val lang = resolveConduitLang(Settings.language)
    CompositionLocalProvider(
        LocalConduitMotion provides motionEnabled,
        LocalConduitDarkTheme provides dark,
        LocalConduitLang provides lang,
    ) {
        MaterialExpressiveTheme(
            colorScheme = colors,
            motionScheme = MotionScheme.expressive(),
            shapes = ConduitShapes,
            typography = ConduitTypography,
            content = content,
        )
    }
}

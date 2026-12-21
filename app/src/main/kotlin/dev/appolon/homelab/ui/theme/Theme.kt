package dev.appolon.homelab.ui.theme

import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import dev.appolon.homelab.data.HomerThemeColors

/** Which palette drives the app. */
enum class ThemeSource { HOMER, SYSTEM }

private val DarkScheme = darkColorScheme(
    primary = Color(0xFFFFB86B),
    onPrimary = Color(0xFF2C1705),
    primaryContainer = Color(0xFF5F3515),
    onPrimaryContainer = Color(0xFFFFDDB8),
    secondary = Color(0xFF9BC7FF),
    onSecondary = Color(0xFF0A3054),
    secondaryContainer = Color(0xFF16466F),
    onSecondaryContainer = Color(0xFFD2E7FF),
    tertiary = Color(0xFFB7D7C2),
    onTertiary = Color(0xFF1F3525),
    background = Color(0xFF0B1118),
    onBackground = Color(0xFFE4ECF4),
    surface = Color(0xFF0B1118),
    onSurface = Color(0xFFE4ECF4),
    surfaceVariant = Color(0xFF263442),
    onSurfaceVariant = Color(0xFFB8C5D2),
    surfaceContainerLowest = Color(0xFF070C11),
    surfaceContainerLow = Color(0xFF101923),
    surfaceContainer = Color(0xFF16222D),
    surfaceContainerHigh = Color(0xFF1C2A37),
    surfaceContainerHighest = Color(0xFF263542),
    outlineVariant = Color(0xFF3A4B5B),
)

private val LightScheme = lightColorScheme(
    primary = Color(0xFF9A4E00),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFFFDDB8),
    onPrimaryContainer = Color(0xFF321500),
    secondary = Color(0xFF3A638C),
    onSecondary = Color.White,
    secondaryContainer = Color(0xFFD2E7FF),
    onSecondaryContainer = Color(0xFF0A3054),
    tertiary = Color(0xFF446A4F),
    onTertiary = Color.White,
    background = Color(0xFFF5F8FC),
    onBackground = Color(0xFF16202A),
    surface = Color(0xFFF5F8FC),
    onSurface = Color(0xFF16202A),
    surfaceVariant = Color(0xFFDCE5EE),
    onSurfaceVariant = Color(0xFF43515E),
    surfaceContainerLowest = Color.White,
    surfaceContainerLow = Color(0xFFEDF2F7),
    surfaceContainer = Color(0xFFE6EDF4),
    surfaceContainerHigh = Color(0xFFDCE5EE),
    surfaceContainerHighest = Color(0xFFD4DFE9),
    outlineVariant = Color(0xFFB9C7D3),
)

@Composable
fun HomelabTheme(
    themeSource: ThemeSource,
    homerColors: HomerThemeColors?,
    darkTheme: Boolean = isSystemInDarkTheme(),
    content: @Composable () -> Unit,
) {
    val colorScheme = when {
        themeSource == ThemeSource.HOMER && homerColors != null ->
            homerColorScheme(if (darkTheme) homerColors.dark else homerColors.light, darkTheme)
                ?: fallback(darkTheme)
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S -> {
            val context = LocalContext.current
            if (darkTheme) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
        }
        else -> fallback(darkTheme)
    }
    MaterialTheme(colorScheme = colorScheme, content = content)
}

@Composable
private fun fallback(darkTheme: Boolean) = if (darkTheme) DarkScheme else LightScheme

package org.presa.mobile

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BitmapShader
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Shader
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat
import org.json.JSONObject

internal val LocalMetalTexture = staticCompositionLocalOf<Bitmap?> { null }

@Composable
internal fun columnHeaderColor(): Color = MaterialTheme.colorScheme.onSurface.copy(alpha = .16f)
    .compositeOver(MaterialTheme.colorScheme.surface)

@Composable
internal fun libraryRowBackground(index: Int): Color {
    val colors = MaterialTheme.colorScheme
    if (LocalMetalTexture.current != null) {
        return if (index % 2 == 0) Color.Transparent else Color.White.copy(alpha = .16f)
    }
    val base = colors.surfaceContainer
    return if (index % 2 == 0) base else colors.onSurface.copy(alpha = .07f).compositeOver(base)
}

@Composable
internal fun Modifier.phoneCanvas(): Modifier {
    val texture = LocalMetalTexture.current ?: return this
    return drawWithCache {
        val tile = BitmapShader(texture, Shader.TileMode.REPEAT, Shader.TileMode.REPEAT).apply {
            setLocalMatrix(Matrix().apply { setScale(480f * density / texture.width, 160f * density / texture.height) })
        }
        val paint = Paint(Paint.FILTER_BITMAP_FLAG).apply { shader = tile }
        onDrawBehind {
            drawIntoCanvas { it.nativeCanvas.drawRect(0f, 0f, size.width, size.height, paint) }
        }
    }
}

@Composable
internal fun PhoneTheme(tokens: JSONObject?, artworkMode: String, content: @Composable () -> Unit) {
    val name = tokens?.optString("name") ?: "system"
    val systemDark = isSystemInDarkTheme()
    fun color(key: String, fallback: Color): Color = if (name == "system") fallback else
        runCatching { Color(android.graphics.Color.parseColor(tokens?.getString(key))) }.getOrDefault(fallback)
    val bg = color("background", if (systemDark) Color.Black else Color(0xfff2f2f7))
    val dark = bg.luminance() < .4f
    val base = if (dark) darkColorScheme() else lightColorScheme()
    val fg = color("foreground", if (dark) Color.White else Color.Black)
    val surface = color("surface", if (dark) Color(0xff1c1c1e) else Color.White)
    val muted = color("secondary", if (dark) Color.LightGray else Color.DarkGray)
    val accent = color("accent", if (dark) Color(0xff0a84ff) else Color(0xff007aff))
    val view = LocalView.current
    val activity = LocalContext.current as? android.app.Activity
    SideEffect {
        activity?.window?.let { window ->
            WindowCompat.getInsetsController(window, view).apply {
                isAppearanceLightStatusBars = !dark
                isAppearanceLightNavigationBars = !dark
            }
        }
    }
    MaterialTheme(colorScheme = base.copy(
        primary = accent, onPrimary = if (accent.luminance() > .179f) Color.Black else Color.White,
        background = bg, surface = bg, surfaceContainer = surface, surfaceVariant = surface,
        surfaceContainerLow = surface, surfaceContainerHigh = surface, surfaceContainerHighest = surface,
        onBackground = fg, onSurface = fg, onSurfaceVariant = muted,
        outline = color("border", base.outline), error = color("errorForeground", base.error)
    )) {
        val resources = LocalContext.current.resources
        val texture = if (name == "brushed-aluminum") remember(resources) {
            BitmapFactory.decodeResource(resources, R.drawable.brushed_aluminum)
        } else null
        CompositionLocalProvider(LocalArtworkMode provides artworkMode, LocalMetalTexture provides texture, content = content)
    }
}

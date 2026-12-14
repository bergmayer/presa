package org.presa.mobile

import android.content.pm.ActivityInfo
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import org.json.JSONArray
import kotlin.math.log10

// Same intensity-to-HSL mapping as the desktop spectral display.
private val spectral = Array(256) { bin ->
    val level = bin / 255f
    Color.hsl(252f * (1f - level), .8f, .04f + level * .6f)
}
private val waveformBlue = Color(0xff007aff)
private val signalGreen = Color(0xff34c759)

@Composable
internal fun Visualizer(close: () -> Unit) {
    var mode by rememberSaveable { mutableStateOf("Waveform") }
    var choosing by remember { mutableStateOf(false) }
    val frame by PhoneRuntime.visualization.collectAsState()
    val visible by PhoneRuntime.foreground.collectAsState()
    LaunchedEffect(mode, visible) {
        if (visible) command("visualizer", "mode" to mode) else command("visualizer")
    }
    val activity = LocalActivity.current
    DisposableEffect(activity) {
        val previous = activity?.requestedOrientation
        activity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        onDispose {
            if (activity != null && previous != null) activity.requestedOrientation = previous
            command("visualizer")
        }
    }
    Dialog(close, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        // Android can keep a tablet or multi-window activity in a tall window.
        Surface(Modifier.fillMaxSize().layout { measurable, constraints ->
            val width = constraints.maxWidth
            val height = constraints.maxHeight
            if (height > width) {
                val content = measurable.measure(Constraints.fixed(height, width))
                layout(width, height) {
                    content.placeWithLayer((width - height) / 2, (height - width) / 2) { rotationZ = 90f }
                }
            } else {
                val content = measurable.measure(constraints)
                layout(width, height) { content.place(0, 0) }
            }
        }) {
            val current = frame
            Column(Modifier.fillMaxSize().padding(16.dp)) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text("Visualizer", Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.titleMedium)
                    TextButton(close) { Text("Done") }
                }
                if (current != null) Box(Modifier.align(Alignment.CenterHorizontally)) {
                    TextButton({ choosing = true }, Modifier.semantics {
                        contentDescription = "Visualization"
                        stateDescription = mode
                    }) { Text(mode) }
                    DropdownMenu(choosing, { choosing = false }) {
                        val choices = current.optJSONArray("choices") ?: JSONArray()
                        val unavailable = current.optJSONArray("unavailable") ?: JSONArray()
                        val menuColors = MenuDefaults.itemColors(disabledTextColor = MaterialTheme.colorScheme.onSurface.copy(alpha = .38f))
                        for (i in 0 until choices.length()) {
                            val name = choices.getString(i)
                            DropdownMenuItem(text = { Text(name) }, colors = menuColors,
                                enabled = (0 until unavailable.length()).none { unavailable.getString(it) == name },
                                onClick = { choosing = false; mode = name })
                        }
                    }
                }
                Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                    if (current == null || current.optString("mode") != mode) CircularProgressIndicator()
                    else if (!current.isNull("message")) Text(current.getString("message"))
                    else {
                        val progress = if (mode == "Waveform") {
                            val player by PhoneRuntime.player.collectAsState()
                            (player?.optDouble("position") ?: 0.0) / (player?.optDouble("duration") ?: 0.0).coerceAtLeast(1.0)
                        } else 0.0
                        val meterLabels = if (mode == "Meters") {
                            val textMeasurer = rememberTextMeasurer()
                            val style = MaterialTheme.typography.labelSmall
                            remember(textMeasurer, style) {
                                listOf(textMeasurer.measure("L", style), textMeasurer.measure("R", style))
                            }
                        } else emptyList()
                        Canvas(Modifier.fillMaxSize().background(Color.Black).semantics { contentDescription = mode }) {
                            val w = size.width; val h = size.height
                            val spectra = current.optJSONArray("spectra")
                            when (mode) {
                                "Waveform", "Spectrum" -> {
                                    val centered = mode == "Waveform"
                                    val values = (if (centered) current.optJSONArray("waveform") else spectra?.optJSONArray(0)) ?: return@Canvas
                                    val dx = w / values.length().coerceAtLeast(1)
                                    for (i in 0 until values.length()) {
                                        val value = values.getDouble(i).toFloat() / (if (centered) 1 else 255)
                                        val height = (value * h).coerceAtLeast(1f)
                                        val color = when {
                                            !centered -> spectral[values.getInt(i)]
                                            i <= progress * values.length() -> waveformBlue
                                            else -> Color(0xff8e8e93)
                                        }
                                        drawRect(color, Offset(i * dx, (h - height) / (if (centered) 2 else 1)), Size((dx - 1).coerceAtLeast(1f), height))
                                    }
                                }
                                "Spectrogram", "Landscape" -> if (spectra != null) {
                                    val dx = w / spectra.length().coerceAtLeast(1)
                                    for (row in 0 until spectra.length()) {
                                        val bins = spectra.getJSONArray(row)
                                        val dy = h / bins.length().coerceAtLeast(1)
                                        val path = Path()
                                        for (i in 0 until bins.length()) {
                                            val level = bins.getInt(i) / 255f
                                            if (mode == "Spectrogram") {
                                                if (level > 0) drawRect(spectral[bins.getInt(i)], Offset(row * dx, h - (i + 1) * dy), Size(dx + .5f, dy + .5f))
                                            } else {
                                                val x = w * i / (bins.length() - 1).coerceAtLeast(1)
                                                val y = h * (.25f + .75f * row / (spectra.length() - 1).coerceAtLeast(1) - .25f * level)
                                                if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
                                            }
                                        }
                                        if (mode == "Landscape") drawPath(path, spectral[80 + row * 150 / spectra.length()], style = Stroke(1.dp.toPx()))
                                    }
                                }
                                "Vectorscope" -> {
                                    val points = current.getJSONArray("points")
                                    val path = Path()
                                    for (i in 0 until points.length()) {
                                        val pair = points.getJSONArray(i)
                                        val x = center.x + size.minDimension * pair.getDouble(1).toFloat() / 2
                                        val y = center.y - size.minDimension * pair.getDouble(0).toFloat() / 2
                                        if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
                                    }
                                    drawPath(path, signalGreen, style = Stroke(1.dp.toPx()))
                                }
                                "Meters" -> {
                                    val rms = current.getJSONArray("rms")
                                    val peaks = current.optJSONArray("peak")
                                    fun level(value: Double) = w * ((20 * log10(value.coerceAtLeast(.001)) + 60) / 60).toFloat().coerceIn(0f, 1f)
                                    for (i in 0 until rms.length()) {
                                        val y = h * (i + 1) / 3
                                        meterLabels.getOrNull(i)?.let { label ->
                                            drawText(label, color = Color.White, topLeft = Offset(0f, y - 12.dp.toPx() - label.size.height / 2))
                                        }
                                        val end = level(rms.getDouble(i))
                                        fun segment(start: Float, limit: Float, color: Color) {
                                            val width = minOf(end, limit * w) - start * w
                                            if (width > 0) drawRect(color, Offset(start * w, y), Size(width, 12.dp.toPx()))
                                        }
                                        segment(0f, .8f, signalGreen)
                                        segment(.8f, .95f, Color(0xffffcc00))
                                        segment(.95f, 1f, Color(0xffff453a))
                                        if (peaks != null && i < peaks.length()) drawRect(Color.White, Offset(level(peaks.getDouble(i)).coerceAtMost(w-2), y), Size(2f, 12.dp.toPx()))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

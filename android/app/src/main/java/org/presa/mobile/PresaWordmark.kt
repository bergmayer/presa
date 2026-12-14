package org.presa.mobile

import android.graphics.Paint
import androidx.compose.foundation.Canvas
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics

private data class AnsiCell(val symbol: Char, val foreground: Float, val background: Float)

private val escape = Regex("\\u001b\\[([?0-9;]*)([A-Za-z])")

private fun parseLine(line: String): List<AnsiCell> = buildList {
    var foreground = 0f
    var background = 0f
    var start = 0
    for (match in escape.findAll(line)) {
        for (symbol in line.substring(start, match.range.first)) {
            add(AnsiCell(symbol, foreground, background))
        }
        start = match.range.last + 1
        if (match.groupValues[2] != "m") continue
        val codes = match.groupValues[1].split(';').mapNotNull(String::toIntOrNull)
        var index = 0
        while (index < codes.size) {
            val code = codes[index]
            if (code == 0) {
                foreground = 0f
                background = 0f
            }
            if ((code == 38 || code == 48) && index + 4 < codes.size && codes[index + 1] == 2) {
                val light = (54 * codes[index + 2] + 183 * codes[index + 3] + 19 * codes[index + 4]) /
                    (256f * 255f)
                if (code == 38) foreground = light else background = light
                index += 5
            } else {
                index++
            }
        }
    }
    for (symbol in line.substring(start)) add(AnsiCell(symbol, foreground, background))
}

@Composable
internal fun PresaWordmark(modifier: Modifier = Modifier) {
    val assets = LocalContext.current.assets
    val rows = remember(assets) {
        assets.open("presa_clean.ansi").bufferedReader().useLines { lines ->
            lines.map(::parseLine).filter(List<AnsiCell>::isNotEmpty).toList()
        }
    }
    val background = MaterialTheme.colorScheme.background
    val accent = MaterialTheme.colorScheme.primary
    val paint = remember { Paint() }
    val cellWidth = 10f
    val cellHeight = cellWidth * 2
    val width = rows.maxOf { it.size } * cellWidth
    val height = rows.size * cellHeight
    Canvas(modifier.semantics { contentDescription = "Presa" }) {
        val scale = minOf(size.width / width, size.height / height)
        drawIntoCanvas {
            val canvas = it.nativeCanvas
            canvas.save()
            canvas.translate((size.width - width * scale) / 2, (size.height - height * scale) / 2)
            canvas.scale(scale, scale)
            rows.forEachIndexed { row, cells ->
                cells.forEachIndexed { column, cell ->
                    val x = column * cellWidth
                    val y = row * cellHeight
                    paint.color = lerp(background, accent, cell.background).toArgb()
                    canvas.drawRect(x, y, x + cellWidth, y + cellHeight, paint)
                    if (cell.symbol != ' ') {
                        paint.color = lerp(background, accent, cell.foreground).toArgb()
                        val top = if (cell.symbol == '▄') y + cellWidth else y
                        val bottom = if (cell.symbol == '▀') y + cellWidth else y + cellHeight
                        canvas.drawRect(x, top, x + cellWidth, bottom, paint)
                    }
                }
            }
            canvas.restore()
        }
    }
}

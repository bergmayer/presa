package org.textamp.mobile

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.unit.dp
import java.io.ByteArrayOutputStream
import kotlinx.coroutines.Dispatchers
import org.json.JSONArray
import org.json.JSONObject

internal val LocalArtworkMode = compositionLocalOf { "auto" }

private val decoded = object : LruCache<Pair<String, String>, Bitmap>(40 * 1024 * 1024) {
    override fun sizeOf(key: Pair<String, String>, value: Bitmap) = value.allocationByteCount
}
@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
private val requests = ArtworkRequests(Dispatchers.Default.limitedParallelism(2), decoded::get) { key ->
    val (id, mode) = key
    val bytes = Core.asset(id) ?: return@ArtworkRequests null
    val image = if (mode == "auto") decodeArtworkBitmap(bytes)
        else decodeCharacterArtwork(bytes, mode)
    image?.also { decoded.put(key, it) }
}

private const val MAX_ARTWORK_EDGE = 2048

private fun artworkDecodeOptions(bytes: ByteArray, edgeLimit: Int): BitmapFactory.Options? {
    val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
    val edge = maxOf(options.outWidth, options.outHeight)
    if (edge <= 0) return null

    // Sample within the decoder so a large sidecar never allocates a full-size bitmap first.
    var sample = 1
    while ((edge - 1) / sample >= edgeLimit) sample *= 2
    options.inJustDecodeBounds = false
    options.inSampleSize = sample
    return options
}

internal fun decodeArtworkBitmap(bytes: ByteArray): Bitmap? =
    artworkDecodeOptions(bytes, MAX_ARTWORK_EDGE)?.let { BitmapFactory.decodeByteArray(bytes, 0, bytes.size, it) }

// Media3 embeds artwork bytes in metadata bundles that cross Binder.
internal fun mediaSessionArtwork(bytes: ByteArray): ByteArray? {
    val limit = 192 * 1024
    val options = artworkDecodeOptions(bytes, 512) ?: return null
    if (options.inSampleSize == 1 && bytes.size <= limit) return bytes
    val bitmap = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options) ?: return null
    try {
        val output = ByteArrayOutputStream()
        for (quality in listOf(86, 72, 54)) {
            output.reset()
            if (bitmap.compress(Bitmap.CompressFormat.JPEG, quality, output) && output.size() <= limit) {
                return output.toByteArray()
            }
        }
        return null
    } finally {
        bitmap.recycle()
    }
}

internal fun decodeCharacterArtwork(bytes: ByteArray, mode: String): Bitmap? {
    val options = artworkDecodeOptions(bytes, 1024) ?: return null
    val bitmap = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options) ?: return null
    val width = bitmap.width
    val height = bitmap.height
    val pixels = IntArray(width * height)
    try {
        bitmap.getPixels(pixels, 0, width, 0, 0, width, height)
    } finally {
        bitmap.recycle()
    }
    return Core.characterArt(pixels, width, height, mode)?.let(::renderCells)
}

@Composable
internal fun Artwork(id: String?, modifier: Modifier, mode: String = LocalArtworkMode.current) {
    val bitmap = key(id, mode) {
        produceState(initialValue = id?.let { decoded.get(it to mode) }) {
            if (id != null && value == null) value = requests.image(id to mode)
        }.value
    }
    val template = mode == "auto" && id?.startsWith("placeholder-") == true
    val background = if (template || bitmap == null) MaterialTheme.colorScheme.surfaceContainer
        else androidx.compose.ui.graphics.Color.Transparent
    Box(modifier.clip(RoundedCornerShape(6.dp)).background(background), contentAlignment = Alignment.Center) {
        if (bitmap == null) androidx.compose.material3.Icon(
            androidx.compose.ui.res.painterResource(R.drawable.music), null,
            modifier = Modifier.fillMaxSize(.56f), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        else Image(bitmap.asImageBitmap(), null, Modifier.fillMaxSize(),
            colorFilter = if (template) ColorFilter.tint(MaterialTheme.colorScheme.onSurfaceVariant) else null,
            filterQuality = if (mode == "auto") FilterQuality.High else FilterQuality.None)
    }
}

private fun JSONArray.rgb() = Color.rgb(getInt(0), getInt(1), getInt(2))

private fun renderCells(bytes: ByteArray): Bitmap {
    val document = JSONObject(bytes.decodeToString())
    val width = document.getInt("width")
    val cells = document.getJSONArray("cells")
    val bitmap = Bitmap.createBitmap(width * 10, document.getInt("height") * 20, Bitmap.Config.ARGB_8888)
    val canvas = Canvas(bitmap)
    val paint = Paint()
    for (index in 0 until cells.length()) {
        val cell = cells.getJSONArray(index)
        val x = (index % width) * 10f
        val y = (index / width) * 20f
        paint.color = cell.getJSONArray(2).rgb()
        canvas.drawRect(x, y, x + 10, y + 20, paint)
        paint.color = cell.getJSONArray(1).rgb()
        val symbol = cell.getString(0).first()
        if (symbol == '▀') canvas.drawRect(x, y, x + 10, y + 10, paint)
        else if (symbol in '⠀'..'⣿') {
            // Unicode assigns dots 1–3 and 4–6 down each column, then 7 and 8 across the bottom.
            val dots = symbol.code - 0x2800
            for (bit in 0 until 8) if (dots and (1 shl bit) != 0) {
                val right = bit in 3..5 || bit == 7
                val row = if (bit >= 6) 3 else bit % 3
                canvas.drawCircle(x + if (right) 7.5f else 2.5f, y + row * 5 + 2.5f, 1.8f, paint)
            }
        }
    }
    return bitmap
}

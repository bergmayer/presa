package org.textamp.mobile

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import androidx.test.ext.junit.runners.AndroidJUnit4
import java.io.ByteArrayOutputStream
import kotlin.random.Random
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class ArtworkBitmapTest {
    @Test fun decodesLargeWebDavCoversWithinTheArtworkCacheBudget() {
        val decoded = requireNotNull(decodeArtworkBitmap(jpeg(3000, 2400)))
        try {
            assertEquals(1500, decoded.width)
            assertEquals(1200, decoded.height)
            assertTrue(decoded.allocationByteCount <= 1500 * 1200 * 4)
        } finally {
            decoded.recycle()
        }
    }

    @Test fun preservesNormalSizeServerCovers() {
        val decoded = requireNotNull(decodeArtworkBitmap(jpeg(600, 600)))
        try {
            assertEquals(600, decoded.width)
            assertEquals(600, decoded.height)
        } finally {
            decoded.recycle()
        }
    }

    @Test fun boundsLargeMediaSessionArtworkAndKeepsSmallArtIntact() {
        val original = jpeg(1600, 1200, textured = true)
        assertTrue(original.size > 192 * 1024)
        val thumbnail = requireNotNull(mediaSessionArtwork(original))
        assertTrue(thumbnail.size <= 192 * 1024)
        val result = requireNotNull(BitmapFactory.decodeByteArray(thumbnail, 0, thumbnail.size))
        try {
            assertEquals(400, result.width)
            assertEquals(300, result.height)
        } finally {
            result.recycle()
        }

        val small = jpeg(256, 256)
        assertSame(small, mediaSessionArtwork(small))
    }

    @Test fun rendersLargeCoversThroughBothNativeCharacterModes() {
        val original = jpeg(3000, 2400)
        for (mode in listOf("braille", "halfblocks")) {
            val result = requireNotNull(decodeCharacterArtwork(original, mode))
            try {
                assertEquals(480, result.width)
                assertEquals(380, result.height)
                val pixel = result.getPixel(result.width / 2, result.height / 2)
                assertTrue(Color.blue(pixel) > Color.red(pixel) + 100)
            } finally {
                result.recycle()
            }
        }
    }

    private fun jpeg(width: Int, height: Int, textured: Boolean = false): ByteArray {
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        return try {
            if (textured) {
                val random = Random(42)
                val pixels = IntArray(width * height) { random.nextInt() or Color.BLACK }
                bitmap.setPixels(pixels, 0, width, 0, 0, width, height)
            } else {
                bitmap.eraseColor(Color.BLUE)
            }
            ByteArrayOutputStream().use { output ->
                assertTrue(bitmap.compress(Bitmap.CompressFormat.JPEG, 85, output))
                output.toByteArray()
            }
        } finally {
            bitmap.recycle()
        }
    }
}

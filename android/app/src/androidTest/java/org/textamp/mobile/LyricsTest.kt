package org.textamp.mobile

import android.os.Build
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.*
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class LyricsTest {
    @Test fun followingCentersTheActiveLineAndManualScrollingCanResume() {
        assumeTrue(Build.HARDWARE in setOf("ranchu", "goldfish"))
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val device = UiDevice.getInstance(instrumentation)
        fun find(query: BySelector) = requireNotNull(device.wait(Until.findObject(query), 8000)) { "Missing $query" }
        playFixtureTrack(instrumentation.targetContext, device, "B Track 1.01")
        find(By.desc("Lyrics")).click()
        val current = By.res("lyrics-active-line")
        fun centered(): Boolean {
            val row = device.findObject(current) ?: return false
            val area = device.findObject(By.scrollable(true).hasDescendant(current))?.visibleBounds ?: return false
            return kotlin.math.abs(row.visibleCenter.y - area.centerY()) < area.height() / 6
        }
        fun assertCentered() {
            if (!device.wait({ centered() }, 8000)) {
                val visible = device.findObjects(By.textStartsWith("Fixture lyric ")).map { Triple(it.text, it.isSelected, it.visibleBounds) }
                fail("Active lyric outside scroll center. Lines $visible, scroll areas " +
                    device.findObjects(By.scrollable(true)).map { it.visibleBounds } + ", labels " + device.findObjects(By.clazz("android.widget.TextView")).map { it.text })
            }
        }
        val firstVisible = find(current)
        val lyricViewport = find(By.res("lyrics-scroll")).visibleBounds
        assertTrue(firstVisible.visibleBounds.top - lyricViewport.top < lyricViewport.height() / 4)
        val first = find(current).text
        assertTrue(device.wait({ device.findObject(current)?.text?.let { it != first && centered() } == true }, 8000))
        find(By.text("Follow playback")).click()
        assertTrue(device.wait(Until.gone(current), 3000))
        val area = find(By.scrollable(true).hasDescendant(By.textStartsWith("Fixture lyric "))).visibleBounds
        device.swipe(area.centerX(), area.bottom - area.height() / 4, area.centerX(), area.top + area.height() / 4, 24)
        find(By.text("Follow playback")).click()
        assertCentered()
        find(By.text("Done")).click()
        find(By.desc("Minimize Now Playing")).click()
    }

    @Test fun changingToPlainLyricsStopsFollowingPlayback() {
        assumeTrue(Build.HARDWARE in setOf("ranchu", "goldfish"))
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val device = UiDevice.getInstance(instrumentation)
        fun find(query: BySelector) = requireNotNull(device.wait(Until.findObject(query), 8000)) { "Missing $query" }
        playFixtureTrack(instrumentation.targetContext, device)
        find(By.desc("Lyrics")).click()
        find(By.text("Synthetic fixture lyrics."))
        find(By.textStartsWith("en ·")).click()
        find(By.textStartsWith("fr ·")).click()
        find(By.text("Paroles de test."))
        assertTrue(device.hasObject(By.checkable(true).enabled(false)))
        assertFalse(device.hasObject(By.res("lyrics-active-line")))
        find(By.text("Done")).click()
        find(By.desc("Minimize Now Playing")).click()
    }
}

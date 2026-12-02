package org.textamp.mobile

import android.os.Build
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.Until
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class PlayerSheetTest {
    @Test fun playerToolsOpenRelatedInfoAndGenre() {
        assumeTrue(Build.HARDWARE in setOf("ranchu", "goldfish"))
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val device = UiDevice.getInstance(instrumentation)
        fun find(selector: BySelector) = requireNotNull(device.wait(Until.findObject(selector), 8000)) { "Missing $selector" }
        playFixtureTrack(instrumentation.targetContext, device)
        find(By.desc("Unfavorite Track")).click()
        find(By.desc("Favorite Track")).click()
        find(By.desc("Unfavorite Track"))
        val tools = listOf("Lyrics", "Unfavorite Track", "Visualizer", "Track Info", "Similar Tracks").map { find(By.desc(it)).visibleBounds }
        tools.forEach { assertEquals(tools.first().centerY(), it.centerY()) }
        assertEquals(device.displayWidth / 2.0, (tools.first().left + tools.last().right) / 2.0, 2.0)
        find(By.desc("Similar Tracks")).click()
        find(By.text("Similar Tracks"))
        find(By.text("Done")).click()
        find(By.desc("Track Info")).click()
        find(By.text("Fixture Rock")).click()
        assertTrue(device.wait(Until.gone(By.text("Done")), 8000))
        find(By.textContains("A Album 1"))
    }
}

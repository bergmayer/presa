package org.textamp.mobile

import android.content.Intent
import android.os.Build
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.Until
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class AlbumToolbarTest {
    @Test fun favoriteAndCompletedDownloadUseAlbumToolbar() {
        assumeTrue(Build.HARDWARE in setOf("ranchu", "goldfish"))
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val device = UiDevice.getInstance(instrumentation)
        context.startActivity(Intent(context, PhoneActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
        fun find(selector: BySelector, timeout: Long = 8000) =
            requireNotNull(device.wait(Until.findObject(selector), timeout)) { "Missing $selector" }

        find(By.text("Albums")).click()
        find(By.text("All")).click()
        find(By.textStartsWith("A Album 1")).click()
        val unfavorite = find(By.desc("Unfavorite Album"))
        val download = find(By.desc("Download Album"))
        assertTrue(find(By.desc("Add Album to Queue")).visibleCenter.x < unfavorite.visibleCenter.x)
        assertTrue(unfavorite.visibleCenter.x < download.visibleCenter.x)
        unfavorite.click()
        find(By.desc("Favorite Album").enabled(true)).click()
        find(By.desc("Unfavorite Album").enabled(true))
        download.click()
        find(By.desc("Album Downloaded"), 40000).click()
        find(By.text("Remove Download")).click()
        find(By.desc("Download Album"), 12000)
    }
}

package org.textamp.mobile

import android.content.Intent
import android.os.Build
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.*
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class ArtistMixTest {
    @Test fun radioColumnCanAddAndRemoveArtistsBeforeLaunching() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val isolatedHandset = context.packageName != "org.textamp.mobile" &&
            InstrumentationRegistry.getArguments().getString("handsetFixture") == "true"
        assumeTrue(Build.HARDWARE in setOf("ranchu", "goldfish") || isolatedHandset)
        val device = UiDevice.getInstance(instrumentation)
        fun find(query: BySelector) = requireNotNull(device.wait(Until.findObject(query), 8000)) { "Missing $query. Visible labels: " + device.findObjects(By.clazz("android.widget.TextView")).map { it.text } }
        context.startActivity(Intent(context, PhoneActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        device.executeShellCommand("wm dismiss-keyguard")
        repeat(2) {
            if (!device.hasObject(By.desc("Switch Library"))) find(By.desc("Library")).click()
        }
        find(By.desc("Switch Library")).click()
        find(By.textStartsWith(FIXTURE_LIBRARY_PREFIX)).click()
        check(device.wait(Until.gone(By.text("Switch Library")), 8000))
        find(By.desc("Switch Library"))
        repeat(4) {
            val radio = device.findObject(By.text("Radio"))
            if (radio == null || radio.visibleBounds.height() < 36)
                device.swipe(device.displayWidth / 2, device.displayHeight * 2 / 3,
                    device.displayWidth / 2, device.displayHeight / 3, 20)
        }
        find(By.text("Radio").clazz("android.widget.TextView")).click()
        find(By.text("Artist Mix")).click()
        val field = By.clazz("android.widget.EditText")
        for (name in listOf("A Artist", "B Artist")) {
            find(field).text = name
            find(By.text(name).clazz("android.widget.TextView")).click()
            find(By.desc("Remove $name"))
            assertTrue(find(field).text.isNullOrEmpty())
        }
        find(By.desc("Remove A Artist")).click()
        assertTrue(device.wait(Until.gone(By.desc("Remove A Artist")), 5000))
        find(By.desc("Remove B Artist"))
        find(By.text("Play Mix")).click()
        find(By.text("Play Queue"))
    }
}

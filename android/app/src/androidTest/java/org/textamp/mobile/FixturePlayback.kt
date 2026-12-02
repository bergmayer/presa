package org.textamp.mobile

import android.content.Context
import android.content.Intent
import androidx.test.uiautomator.*

internal const val FIXTURE_LIBRARY_PREFIX = "Fixture Music / "

internal fun playFixtureTrack(context: Context, device: UiDevice, trackTitle: String = "A Track 1.01") {
    fun find(query: BySelector) = requireNotNull(device.wait(Until.findObject(query), 8000)) { "Missing $query" }
    context.startActivity(Intent(context, PhoneActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
    device.executeShellCommand("wm dismiss-keyguard")
    repeat(2) {
        if (!device.hasObject(By.desc("Switch Library"))) find(By.desc("Library")).click()
    }
    find(By.desc("Switch Library")).click()
    find(By.textStartsWith(FIXTURE_LIBRARY_PREFIX)).click()
    check(device.wait(Until.gone(By.text("Switch Library")), 8000))
    find(By.desc("Search")).click()
    find(By.clazz("android.widget.EditText")).text = trackTitle
    find(By.text(trackTitle).clazz("android.widget.TextView")).click()
    find(By.desc("Play Track")).click()
    find(By.desc("Minimize Now Playing"))
}

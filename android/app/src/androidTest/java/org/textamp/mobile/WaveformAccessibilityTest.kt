package org.textamp.mobile

import android.content.Intent
import android.os.Build
import android.view.accessibility.AccessibilityNodeInfo as Node
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.Until
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class WaveformAccessibilityTest {
    @Test fun waveformActionsSeekInBothDirections() {
        assumeTrue(Build.HARDWARE in setOf("ranchu", "goldfish"))
        assumeTrue(InstrumentationRegistry.getArguments().getString("waveformFixture") == "true")
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val device = UiDevice.getInstance(instrumentation)
        val automation = instrumentation.uiAutomation
        context.startActivity(Intent(context, PhoneActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))

        fun find(selector: androidx.test.uiautomator.BySelector) =
            requireNotNull(device.wait(Until.findObject(selector), 8000)) { "Missing $selector" }

        find(By.text("Albums")).click()
        find(By.text("All")).click()
        find(By.textStartsWith("A Album 1")).click()
        find(By.text("Play")).click()
        val next = find(By.desc("Next Track")).visibleBounds
        device.click(next.left / 2, next.centerY())
        find(By.desc("Pause")).click()
        val bounds = find(By.desc("Waveform Position")).visibleBounds
        assertFalse(device.hasObject(By.desc("Volume")))
        device.click(bounds.centerX(), bounds.centerY())

        fun withAction(node: Node, label: String): Node? {
            if (node.actionList.any { it.label?.toString() == label }) return node
            for (index in 0 until node.childCount) {
                node.getChild(index)?.let { withAction(it, label) }?.let { return it }
            }
            return null
        }

        fun seekFrom(time: String, label: String) {
            find(By.text(time))
            val control = requireNotNull(automation.rootInActiveWindow?.let { withAction(it, label) }) { "Missing $label" }
            val action = control.actionList.single { it.label?.toString() == label }
            assertTrue(control.performAction(action.id))
        }

        seekFrom("0:30", "Forward five seconds")
        seekFrom("0:35", "Back five seconds")
        find(By.text("0:30"))
    }
}

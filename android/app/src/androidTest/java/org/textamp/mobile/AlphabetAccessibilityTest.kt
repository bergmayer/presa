package org.textamp.mobile

import android.accessibilityservice.AccessibilityServiceInfo
import android.app.UiAutomation
import android.content.Intent
import android.os.Build
import android.os.SystemClock
import android.view.accessibility.AccessibilityManager
import android.view.accessibility.AccessibilityNodeInfo as Node
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class AlphabetAccessibilityTest {
    @Test fun catalogNavigationWorksWithTalkBackEnabled() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val handsetFixture = context.packageName == "org.textamp.mobile.handsetfixture"
        assumeTrue(handsetFixture || Build.HARDWARE in setOf("ranchu", "goldfish"))
        val automation = instrumentation.getUiAutomation(UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
        val accessibility = context.getSystemService(AccessibilityManager::class.java)
        assumeTrue(accessibility.getEnabledAccessibilityServiceList(AccessibilityServiceInfo.FEEDBACK_SPOKEN)
            .any { it.resolveInfo.serviceInfo.packageName == "com.google.android.marvin.talkback" })
        context.startActivity(Intent(context, PhoneActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
        fun descend(node: Node, predicate: (Node) -> Boolean): Node? {
            if (predicate(node)) return node
            for (i in 0 until node.childCount) node.getChild(i)?.let { descend(it, predicate) }?.let { return it }
            return null
        }
        fun waitFor(label: String, predicate: (Node) -> Boolean): Node {
            val deadline = SystemClock.uptimeMillis() + 8000
            do {
                automation.rootInActiveWindow?.let { descend(it, predicate) }?.let { return it }
                SystemClock.sleep(80)
            } while (SystemClock.uptimeMillis() < deadline)
            val visible = mutableListOf<String>()
            automation.rootInActiveWindow?.let { root -> descend(root) {
                (it.text ?: it.contentDescription)?.let { title -> visible.add(title.toString()) }
                false
            } }
            throw AssertionError("Missing $label amongst ${visible.take(30)}")
        }
        fun control(label: String, predicate: (Node) -> Boolean): Node {
            var node = waitFor(label, predicate)
            while (!node.isClickable) node = requireNotNull(node.parent)
            return node
        }
        fun click(label: String, predicate: (Node) -> Boolean) {
            assertTrue(control(label, predicate).performAction(Node.ACTION_CLICK))
        }
        if (handsetFixture) {
            click("Albums") { it.text?.toString() == "Albums" }
            click("All albums") { it.text?.toString() == "All" }
            val tile = control("first album") { it.text?.startsWith("A Album 1 (") == true }
            assertTrue(tile.isAccessibilityFocused || tile.performAction(Node.ACTION_ACCESSIBILITY_FOCUS))
            assertTrue(tile.performAction(Node.ACTION_CLICK))
            waitFor("album details") { it.contentDescription == "Album artwork" }
            click("Library tab") { it.contentDescription == "Library" }
        } else {
            click("Switch Library") { it.contentDescription == "Switch Library" }
            click("Fixture Music") { it.text?.startsWith(FIXTURE_LIBRARY_PREFIX) == true }
        }
        click("Tracks") { it.text?.toString() == "Tracks" }
        fun strip() = waitFor("Alphabet jump") { it.contentDescription == "Alphabet jump" }
        val control = strip()
        assertTrue(control.isAccessibilityFocused || control.performAction(Node.ACTION_ACCESSIBILITY_FOCUS))
        assertTrue(control.performAction(Node.ACTION_CLICK))
        click("B") { it.text?.toString() == "B" }
        waitFor("B Track") { it.text?.startsWith("B Track ") == true }
        assertEquals("B", strip().stateDescription)
        val next = strip()
        assertTrue(next.performAction(next.actionList.single { it.label?.toString() == "Next letter" }.id))
        val following = waitFor("next section") {
            it.contentDescription == "Alphabet jump" && it.stateDescription.toString() == "C"
        }
        waitFor("C Track") { it.text?.startsWith("C Track ") == true }
        assertTrue(following.performAction(following.actionList.single { it.label?.toString() == "Previous letter" }.id))
        waitFor("B Track") { it.text?.startsWith("B Track ") == true }
        assertEquals("B", strip().stateDescription)
        assertTrue(accessibility.isTouchExplorationEnabled)
    }
}

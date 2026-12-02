package org.textamp.mobile

import android.content.Intent
import android.graphics.Point
import android.os.Build
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.*
import org.json.JSONObject
import java.net.URL
import java.security.MessageDigest
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class PlaylistEditingTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val device = UiDevice.getInstance(instrumentation)
    private fun find(query: BySelector): UiObject2 = requireNotNull(device.wait(Until.findObject(query), 8000)) { "Missing $query" }
    private fun click(query: BySelector) {
        check(device.wait({
            try {
                val item = device.findObject(query) ?: return@wait false
                item.click()
                true
            } catch (_: StaleObjectException) {
                false
            }
        }, 8000)) { "Could not click $query" }
    }

    private fun fixture(endpoint: String, query: String): JSONObject {
        val token = MessageDigest.getInstance("MD5").digest("fixture-passwordandroid".toByteArray()).joinToString("") { "%02x".format(it) }
        val url = URL("http://127.0.0.1:18745/rest/$endpoint.view?u=fixture&s=android&t=$token&f=json&$query")
        val response = url.openStream().bufferedReader().use { JSONObject(it.readText()).getJSONObject("subsonic-response") }
        check(response.getString("serverVersion") == "fixture" && response.getString("status") == "ok")
        return response
    }

    private fun entries(id: String): List<String> {
        val rows = fixture("getPlaylist", "id=$id").getJSONObject("playlist").getJSONArray("entry")
        return (0 until rows.length()).map { rows.getJSONObject(it).getString("id") }
    }

    @Test fun sweepMovesAndRemovesOnlySelectedFixtureTracks() {
        val isolatedHandset = instrumentation.targetContext.packageName != "org.textamp.mobile" &&
            InstrumentationRegistry.getArguments().getString("handsetFixture") == "true"
        assumeTrue(Build.HARDWARE in setOf("ranchu", "goldfish") || isolatedHandset)
        fixture("getPlaylists", "")
        val name = "Fixture-edit-${java.util.UUID.randomUUID()}"
        val ids = listOf("song-1-0-0", "song-1-0-1", "song-1-0-2", "song-1-0-1")
        val playlist = fixture("createPlaylist", "name=$name" + ids.joinToString("") { "&songId=$it" }).getJSONObject("playlist").getString("id")
        try {
            editPlaylist(name)
            assertEquals(listOf(ids[2], ids[3]), entries(playlist))
        } finally {
            fixture("deletePlaylist", "id=$playlist")
        }
    }

    private fun editPlaylist(name: String) {
        val context = instrumentation.targetContext
        context.startActivity(Intent(context, PhoneActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
        click(By.desc("Switch Library"))
        click(By.textStartsWith(FIXTURE_LIBRARY_PREFIX))
        check(device.wait(Until.gone(By.text("Switch Library")), 8000))
        click(By.desc("Command Palette"))
        click(By.clazz("android.widget.EditText"))
        device.executeShellCommand("input text refresh")
        click(By.text("Refresh Library"))
        click(By.text("Playlists"))
        click(By.text(name))
        val first = "B Track 1.01"
        val second = "B Track 1.02"
        val third = "B Track 1.03"
        find(By.desc("Edit"))
        device.waitForIdle()
        val p = find(By.text(first)).visibleCenter
        val q = find(By.text(second)).visibleCenter
        val touch = device.findObject(UiSelector().packageName(context.packageName))
        assertTrue(touch.performTwoPointerGesture(p, Point(p.x + 65, p.y), q, Point(q.x + 65, q.y), 24))
        click(By.desc("Selected Tracks"))
        click(By.text("Move Down in Playlist"))
        assertTrue(device.wait({ find(By.text(third)).visibleCenter.y < find(By.text(first)).visibleCenter.y }, 8000))
        assertTrue(find(By.text(first)).visibleCenter.y < find(By.text(second)).visibleCenter.y)
        click(By.desc("Remove from Playlist"))
        assertTrue(device.wait(Until.gone(By.text(first)), 8000))
        assertTrue(device.hasObject(By.text(second)))
        assertTrue(device.hasObject(By.text(third)))
    }
}

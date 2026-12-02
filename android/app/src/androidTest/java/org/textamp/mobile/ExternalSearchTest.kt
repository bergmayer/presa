package org.textamp.mobile

import android.app.SearchManager
import android.content.ActivityNotFoundException
import android.content.Intent
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.*
import org.junit.Assume.assumeTrue
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class ExternalSearchTest {
    private val search = "https://music.apple.com/us/search?term=Fear%20-%20The%20Record"
    private val album = "https://music.apple.com/us/album/the-record/123456"
    private fun request(web: String, native: String = web, requiresApp: Boolean = false) =
        JSONObject().put("webURL", web).put("url", native).put("requiresApp", requiresApp)

    @Test fun appleMusicUsesTheExactAlbumBeforeAQueryAndNeverOpensABrowser() {
        val attempted = mutableListOf<Intent>()
        val destination = request(search, album, true)
        assertTrue(openExternalSearch(destination) { attempted.add(it) })
        assertEquals(album, attempted.single().dataString)
        attempted.clear()
        assertFalse(openExternalSearch(destination) {
            attempted.add(it)
            throw ActivityNotFoundException()
        })
        assertEquals(listOf(album, null), attempted.map { it.dataString })
        assertTrue(attempted.all { it.`package` == "com.apple.android.music" })
        attempted.clear()
        assertTrue(openExternalSearch(request(search, requiresApp = true)) { attempted.add(it) })
        assertEquals("Fear - The Record", attempted.single().getStringExtra(SearchManager.QUERY))
        assertEquals(Intent.ACTION_SEARCH, attempted.single().action)
        assertEquals("com.apple.android.music", attempted.single().`package`)
        assertFalse(openExternalSearch(request("https://music.apple.com/us/search?term=%20", requiresApp = true)) {
            fail("A blank query must not launch Music")
        })
    }

    @Test fun installedAppleMusicOpensTheExactAlbum() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("appleMusicInstalled") == "true")
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val device = UiDevice.getInstance(instrumentation)
        val albumUrl = "https://music.apple.com/us/album/abbey-road-remastered/1441164426"
        assertTrue(openExternalSearch(request(search, albumUrl, true), context::startActivity))
        assertTrue(device.wait(Until.hasObject(By.pkg("com.apple.android.music").text("Abbey Road (Remastered)")), 10000))
    }

    @Test fun spotifyAndYouTubeTryTheirAppsBeforeFallingBackToTheSameSearch() {
        val query = "Björk & Friends"
        val encoded = android.net.Uri.encode(query)
        val spotify = "https://open.spotify.com/search/$encoded"
        val youtube = "https://www.youtube.com/results?search_query=$encoded"
        for ((web, native, app) in listOf(Triple(spotify, "spotify:search:$encoded", "com.spotify.music"),
            Triple(youtube, youtube, "com.google.android.youtube"))) {
            val attempted = mutableListOf<Intent>()
            assertTrue(openExternalSearch(request(web, native)) {
                attempted.add(it)
                if (it.`package` != null) throw ActivityNotFoundException()
            })
            val expectedUrls = if (native == web) listOf(null, web, web) else listOf(native, web, web)
            assertEquals(expectedUrls, attempted.map { it.dataString })
            assertTrue(attempted.dropLast(1).all { it.`package` == app })
            assertNull(attempted.last().`package`)
        }
    }

    @Test fun installedYouTubeReceivesTheQueryInItsSearchField() {
        assumeTrue(android.os.Build.HARDWARE in setOf("ranchu", "goldfish"))
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val device = UiDevice.getInstance(instrumentation)
        assumeTrue(device.executeShellCommand("pm path com.google.android.youtube").startsWith("package:"))
        context.startActivity(Intent(context, PhoneActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        requireNotNull(device.wait(Until.findObject(By.desc("Library")), 8000))
        val query = "Siouxsie & the Banshees – Spellbound"
        val url = "https://www.youtube.com/results?search_query=" + android.net.Uri.encode(query)
        assertTrue(openExternalSearch(request(url), context::startActivity))
        assertTrue(device.wait(Until.hasObject(By.pkg("com.google.android.youtube").text(query)), 8000))
    }
}

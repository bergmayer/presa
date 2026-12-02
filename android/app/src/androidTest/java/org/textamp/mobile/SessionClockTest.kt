package org.textamp.mobile

import android.graphics.Color
import android.media.MediaMetadata
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.os.Build
import androidx.test.uiautomator.*
import org.junit.Assume.assumeTrue
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

@UnstableApi
@RunWith(AndroidJUnit4::class)
class SessionClockTest {
    @Test fun clampsTheAdvancingClockOnlyWhenTheTrackHasAKnownDuration() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        lateinit var player: CorePlayer
        val track = SessionTrack("track", "Title", "Artist", "Album", null, null, 60000)
        instrumentation.runOnMainSync {
            player = CorePlayer()
            player.update(SessionPlayback(track, true, 59990))
        }
        try {
            android.os.SystemClock.sleep(100)
            instrumentation.runOnMainSync {
                assertEquals(60000L, player.currentPosition)
                player.update(SessionPlayback(track.copy(key = "stream", duration = 0), true, 60000))
            }
            android.os.SystemClock.sleep(100)
            instrumentation.runOnMainSync { assertTrue(player.currentPosition > 60000L) }
        } finally {
            instrumentation.runOnMainSync { player.release() }
        }
    }

    @Test fun reportsSeeksAndPausesWithoutRebuildingTheTimelineForClockTicks() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        lateinit var player: CorePlayer
        val track = SessionTrack("track", "Title", "Artist", "Album", "Album Artist", "cover", 60000)
        val playing = SessionPlayback(track, true, 2000)
        instrumentation.runOnMainSync {
            player = CorePlayer()
            player.update(playing)
            assertEquals("Album Artist", player.mediaMetadata.albumArtist)
        }
        android.os.SystemClock.sleep(250)
        instrumentation.runOnMainSync {
            try {
                val timeline = player.currentTimeline
                assertTrue(player.currentPosition >= 2200)
                player.update(playing.copy(position = player.currentPosition))
                assertSame(timeline, player.currentTimeline)
                player.updateArt("cover", byteArrayOf(7, 2))
                assertTrue(player.currentPosition >= 2200)
                val paused = playing.copy(position = 45000, playing = false)
                player.update(paused)
                assertEquals(45000L, player.currentPosition)
                player.update(paused.copy(position = 45075))
                assertEquals(45075L, player.currentPosition)
                player.update(paused.copy(track = track.copy(key = "stream", artwork = null, duration = 0)))
                player.updateArt("cover", byteArrayOf(1))
                assertNull(player.mediaMetadata.artworkData)
                assertFalse(player.isCommandAvailable(Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM))
                player.update(null)
                assertNull(player.currentMediaItem)
            } finally {
                player.release()
            }
        }
    }

    @Test fun systemControllerCanPauseAndSeekFixtureTrackWithTheScreenOff() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val isolatedHandset = context.packageName != "org.textamp.mobile" &&
            InstrumentationRegistry.getArguments().getString("handsetFixture") == "true"
        assumeTrue(Build.HARDWARE in setOf("ranchu", "goldfish") || isolatedHandset)
        val device = UiDevice.getInstance(instrumentation)
        playFixtureTrack(context, device)
        instrumentation.uiAutomation.adoptShellPermissionIdentity(android.Manifest.permission.MEDIA_CONTENT_CONTROL)
        try {
            val sessions = context.getSystemService(MediaSessionManager::class.java)
            val controller = requireNotNull(device.wait({
                sessions.getActiveSessions(null).firstOrNull { it.packageName == context.packageName &&
                    it.playbackState?.state == PlaybackState.STATE_PLAYING }
            }, 8000))
            device.sleep()
            assertEquals("A Track 1.01", controller.metadata?.getString(MediaMetadata.METADATA_KEY_TITLE))
            if (InstrumentationRegistry.getArguments().getString("checkLargeCover") == "true") {
                assertTrue("The system media controller should receive the fixture cover", device.wait({
                    val metadata = controller.metadata
                    val artwork = metadata?.getBitmap(MediaMetadata.METADATA_KEY_ART)
                        ?: metadata?.getBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART)
                        ?: metadata?.getBitmap(MediaMetadata.METADATA_KEY_DISPLAY_ICON)
                        ?: return@wait false
                    val left = artwork.getPixel(artwork.width / 4, artwork.height / 2)
                    val right = artwork.getPixel(artwork.width * 3 / 4, artwork.height / 2)
                    Color.red(left) > Color.blue(left) + 80 && Color.blue(right) > Color.red(right) + 80
                }, 8000))
            }
            controller.transportControls.pause()
            assertTrue(device.wait({ controller.playbackState?.state == PlaybackState.STATE_PAUSED }, 8000))
            controller.transportControls.seekTo(32000)
            assertTrue(device.wait({ (controller.playbackState?.position ?: -1L) in 31800L..32200L }, 8000))
            controller.transportControls.play()
            assertTrue(device.wait({ controller.playbackState?.state == PlaybackState.STATE_PLAYING }, 8000))
            android.os.SystemClock.sleep(1800)
            controller.transportControls.pause()
            assertTrue(device.wait({ controller.playbackState?.state == PlaybackState.STATE_PAUSED &&
                (controller.playbackState?.position ?: -1L) in 33000L..39000L }, 8000))
        } finally {
            device.wakeUp()
            instrumentation.uiAutomation.dropShellPermissionIdentity()
        }
    }
}

package org.textamp.mobile

import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.os.Build
import android.os.PowerManager
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.*
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class AudioFocusTest {
    @Test fun temporaryFocusLossResumesButPermanentLossStaysPaused() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        assumeTrue(Build.HARDWARE in setOf("ranchu", "goldfish") || context.packageName == "org.textamp.mobile.focusfixture")
        val device = UiDevice.getInstance(instrumentation)
        playFixtureTrack(context, device)
        instrumentation.uiAutomation.adoptShellPermissionIdentity(android.Manifest.permission.MEDIA_CONTENT_CONTROL)
        val sessions = context.getSystemService(MediaSessionManager::class.java)
        fun reaches(state: Int, timeout: Long = 8000): Boolean = device.wait({
            sessions.getActiveSessions(null).firstOrNull { it.packageName == context.packageName }?.playbackState?.state == state
        }, timeout)
        val audio = context.getSystemService(AudioManager::class.java)
        fun interrupt(gain: Int) {
            val competing = AudioFocusRequest.Builder(gain).setAudioAttributes(
                AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ASSISTANCE_NAVIGATION_GUIDANCE)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
            ).setOnAudioFocusChangeListener { }.build()
            assertEquals(AudioManager.AUDIOFOCUS_REQUEST_GRANTED, audio.requestAudioFocus(competing))
            try {
                assertTrue(reaches(PlaybackState.STATE_PAUSED))
            } finally {
                audio.abandonAudioFocusRequest(competing)
            }
        }
        try {
            assertTrue(reaches(PlaybackState.STATE_PLAYING))
            interrupt(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
            assertTrue(reaches(PlaybackState.STATE_PLAYING))
            val power = context.getSystemService(PowerManager::class.java)
            device.executeShellCommand("input keyevent KEYCODE_SLEEP")
            try {
                assertTrue(device.wait({ !power.isInteractive }, 3000))
                interrupt(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
                assertTrue(reaches(PlaybackState.STATE_PLAYING))
                interrupt(AudioManager.AUDIOFOCUS_GAIN)
                assertFalse(reaches(PlaybackState.STATE_PLAYING, 1800))
                assertTrue(reaches(PlaybackState.STATE_PAUSED))
            } finally {
                device.executeShellCommand("input keyevent KEYCODE_WAKEUP")
                device.executeShellCommand("wm dismiss-keyguard")
            }
        } finally {
            instrumentation.uiAutomation.dropShellPermissionIdentity()
        }
    }
}

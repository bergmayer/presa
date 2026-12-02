package org.textamp.mobile

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.system.Os

internal object Core {
    init { System.loadLibrary("textamp_android") }
    private lateinit var audio: AudioManager
    val interruption = PlaybackInterruption()
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
        .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA)
            .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build())
        .setOnAudioFocusChangeListener { change ->
            val player = PhoneRuntime.player.value
            val key = player?.stringOrNull("key")?.let { player.optLong("mediaId").toString() }
            when (change) {
                AudioManager.AUDIOFOCUS_LOSS_TRANSIENT, AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK -> {
                    interruption.transientLoss(key, player?.optBoolean("playing") == true)
                    PhoneRuntime.send("""{"type":"transport","operation":"output_interrupted"}""")
                }
                AudioManager.AUDIOFOCUS_LOSS -> command("transport", "operation" to "output_interrupted")
                AudioManager.AUDIOFOCUS_GAIN -> if (interruption.regain(key)) command("transport", "operation" to "play")
            }
        }.build()

    fun initialize(context: Context) {
        audio = context.getSystemService(AudioManager::class.java)
        for (name in listOf("CONFIG", "DATA", "STATE", "CACHE")) {
            val root = if (name == "CACHE") context.cacheDir else context.filesDir
            Os.setenv("XDG_${name}_HOME", root.resolve(name.lowercase()).absolutePath, true)
        }
        context.cacheDir.resolve("playlist-imports").deleteRecursively()
        Os.setenv("TMPDIR", context.cacheDir.absolutePath, true)
        start(context.applicationContext, false)
    }

    @Suppress("unused")
    fun audioSession(active: Boolean): Boolean =
        (if (active) audio.requestAudioFocus(focus) else audio.abandonAudioFocusRequest(focus)) ==
            AudioManager.AUDIOFOCUS_REQUEST_GRANTED

    @Suppress("unused")
    fun updatesAvailable() { PhoneRuntime.signalUpdates() }

    private external fun start(context: Context, silent: Boolean)
    external fun send(command: String)
    external fun drain(): ByteArray?
    external fun resync()
    external fun activityHistory(): ByteArray
    external fun asset(id: String): ByteArray?
    external fun characterArt(pixels: IntArray, width: Int, height: Int, mode: String): ByteArray?
    external fun stop()
}

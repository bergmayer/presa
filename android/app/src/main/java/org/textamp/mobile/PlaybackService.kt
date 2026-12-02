package org.textamp.mobile

import android.app.PendingIntent
import android.content.Intent
import android.os.Looper
import android.os.SystemClock
import androidx.media3.common.*
import androidx.media3.common.util.UnstableApi
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import com.google.common.util.concurrent.Futures
import kotlinx.coroutines.*
import kotlin.math.abs
import org.json.JSONObject

@UnstableApi
class PlaybackService : MediaSessionService() {
    private lateinit var session: MediaSession
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    override fun onCreate() {
        super.onCreate()
        PhoneRuntime.start(applicationContext)
        val player = CorePlayer()
        val openPhone = PendingIntent.getActivity(this, 0, Intent(this, PhoneActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        session = MediaSession.Builder(this, player).setSessionActivity(openPhone).build()
        addSession(session)
        scope.launch {
            var requestedArtwork: String? = null
            var artworkJob: Job? = null
            PhoneRuntime.sessionPlayback.collect { playback ->
                player.update(playback)
                val id = playback?.track?.artwork
                if (id != requestedArtwork) {
                    requestedArtwork = id
                    artworkJob?.cancel()
                    artworkJob = id?.let {
                        launch {
                            val bytes = withContext(Dispatchers.IO) { Core.asset(it)?.let(::mediaSessionArtwork) }
                            if (bytes != null) player.updateArt(it, bytes)
                        }
                    }
                }
            }
        }
    }
    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo) = session
    override fun onDestroy() {
        scope.cancel()
        val player = session.player
        session.release()
        player.release()
        super.onDestroy()
    }
}

internal data class SessionTrack(val key: String, val title: String, val artist: String, val album: String,
    val albumArtist: String?, val artwork: String?, val duration: Long)

internal data class SessionPlayback(
    val track: SessionTrack, val playing: Boolean, val position: Long,
    val mediaId: Long = 0, val buffering: Boolean = false, val playWhenReady: Boolean = playing,
) {
    fun positionAfter(elapsed: Long): Long {
        val advancing = if (playing) elapsed.coerceAtLeast(0L) else 0L
        val limit = track.duration.takeIf { it > 0 } ?: Long.MAX_VALUE
        val start = position.coerceIn(0L, limit)
        return start + advancing.coerceAtMost(limit - start)
    }

    companion object {
        fun from(player: JSONObject, position: Long): SessionPlayback? {
            val key = player.stringOrNull("key") ?: return null
            val track = SessionTrack(key, player.optString("title"), player.optString("artist"),
                player.optString("album"), player.stringOrNull("albumArtist"), player.stringOrNull("artwork"),
                player.optLong("duration"))
            return SessionPlayback(track, player.optBoolean("playing"), position, player.optLong("mediaId"),
                player.optBoolean("buffering"), player.optBoolean("playWhenReady", player.optBoolean("playing")))
        }
    }
}

@UnstableApi
internal class CorePlayer : SimpleBasePlayer(Looper.getMainLooper()) {
    private var anchor: SessionPlayback? = null
    private var anchorTime = 0L
    private var art: ByteArray? = null
    private var discontinuity = false

    private fun elapsedPosition(now: Long): Long {
        val playback = anchor ?: return 0L
        return playback.positionAfter(now - anchorTime)
    }

    fun update(next: SessionPlayback?) {
        val previous = anchor
        if (previous == null && next == null) return
        val now = SystemClock.elapsedRealtime()
        val sameTrack = previous != null && next != null && previous.track.key == next.track.key &&
            previous.mediaId == next.mediaId
        val difference = if (next != null) abs(elapsedPosition(now) - next.position) else 0L
        val corrected = difference >= 500 || (next?.playing == false && previous?.playing == false && difference > 0)
        if (sameTrack && previous?.track == next?.track && previous?.playing == next?.playing &&
            previous?.buffering == next?.buffering && previous?.playWhenReady == next?.playWhenReady && !corrected) return
        if (previous?.track?.artwork != next?.track?.artwork) art = null
        anchor = next
        anchorTime = now
        discontinuity = sameTrack && corrected
        invalidateState()
        discontinuity = false
    }
    fun updateArt(id: String, bytes: ByteArray) {
        if (anchor?.track?.artwork != id) return
        art = bytes
        invalidateState()
    }

    override fun getState(): State {
        val available = Player.Commands.Builder().addAll(Player.COMMAND_GET_CURRENT_MEDIA_ITEM,
            Player.COMMAND_GET_TIMELINE, Player.COMMAND_GET_METADATA, Player.COMMAND_RELEASE)
        val playback = anchor ?: return State.Builder().setAvailableCommands(available.build()).build()
        val track = playback.track
        available.addAll(Player.COMMAND_PLAY_PAUSE, Player.COMMAND_STOP, Player.COMMAND_SEEK_TO_NEXT, Player.COMMAND_SEEK_TO_PREVIOUS)
        if (track.duration > 0) available.add(Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM)
        val metadata = MediaMetadata.Builder().setTitle(track.title).setArtist(track.artist)
            .setAlbumTitle(track.album).setAlbumArtist(track.albumArtist)
        art?.let { metadata.setArtworkData(it, MediaMetadata.PICTURE_TYPE_FRONT_COVER) }
        val item = MediaItem.Builder().setMediaId(track.key).setMediaMetadata(metadata.build()).build()
        val media = MediaItemData.Builder(track.key).setMediaItem(item).setIsSeekable(track.duration > 0)
            .setDurationUs(if (track.duration > 0) track.duration * 1000 else C.TIME_UNSET).build()
        val publishedAt = anchorTime
        val state = State.Builder().setAvailableCommands(available.build()).setPlaylist(listOf(media))
            .setPlaybackState(if (playback.buffering) Player.STATE_BUFFERING else Player.STATE_READY)
            .setPlayWhenReady(playback.playWhenReady, Player.PLAY_WHEN_READY_CHANGE_REASON_USER_REQUEST)
            .setContentPositionMs { playback.positionAfter(SystemClock.elapsedRealtime() - publishedAt) }
        if (discontinuity) state.setPositionDiscontinuity(Player.DISCONTINUITY_REASON_INTERNAL,
            playback.positionAfter(SystemClock.elapsedRealtime() - publishedAt))
        return state.build()
    }
    private fun transport(operation: String) = Futures.immediateVoidFuture().also {
        command("transport", "operation" to operation)
    }
    override fun handleSetPlayWhenReady(playWhenReady: Boolean) = transport(if (playWhenReady) "play" else "pause")
    override fun handleStop() = transport("stop")
    override fun handleRelease() = Futures.immediateVoidFuture()
    override fun handleSeek(mediaItemIndex: Int, positionMs: Long, seekCommand: Int) = when (seekCommand) {
        Player.COMMAND_SEEK_TO_NEXT -> transport("next")
        Player.COMMAND_SEEK_TO_PREVIOUS -> transport("previous")
        else -> Futures.immediateVoidFuture().also {
            anchor?.let { command("seek", "media_id" to it.mediaId, "milliseconds" to positionMs.coerceAtLeast(0)) }
        }
    }
}

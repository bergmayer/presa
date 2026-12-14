package org.presa.mobile

import android.app.ForegroundServiceStartNotAllowedException
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioManager
import android.net.ConnectivityManager
import android.net.Network
import android.os.Build
import android.os.SystemClock
import android.util.Log
import androidx.core.content.ContextCompat
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import org.json.JSONObject

internal fun mergePhoneModel(previous: JSONObject?, update: JSONObject): JSONObject? {
    update.optJSONObject("model")?.let { model ->
        val retained = update.optJSONArray("retainedSections")
        for (i in 0 until (retained?.length() ?: 0)) {
            val key = retained!!.getString(i)
            require(key == "queue" || key == "history")
            require(previous != null && previous.getLong("libraryGeneration") == model.getLong("libraryGeneration"))
            val rows = previous.getJSONArray(key)
            val changes = if (key == "queue") update.optJSONArray("queueUpdates") else null
            if (changes == null) {
                model.put(key, rows)
            } else {
                val updated = org.json.JSONArray(rows.objects())
                for (entry in changes.objects()) {
                    val offset = entry.getInt("offset")
                    val row = entry.getJSONObject("row")
                    require(rows.getJSONObject(offset).getString("id") == row.getString("id"))
                    updated.put(offset, row)
                }
                model.put(key, updated)
            }
        }
        return model
    }
    val patches = update.optJSONArray("columnUpdates") ?: return previous
    if (patches.length() == 0) return previous
    val source = requireNotNull(previous)
    fun copyObject(value: JSONObject) = JSONObject().apply {
        for (key in value.keys()) put(key, value.get(key))
    }
    val model = copyObject(source)
    val columns = org.json.JSONArray(source.getJSONArray("columns").objects())
    model.put("columns", columns)
    for (patch in patches.objects()) {
        val index = columns.objects().indexOfFirst { it.getString("id") == patch.getString("id") }
        require(index >= 0)
        val replacement = patch.optJSONObject("column")
        if (replacement != null) {
            require(replacement.getString("id") == patch.getString("id"))
            columns.put(index, replacement)
        } else {
            val column = copyObject(columns.getJSONObject(index))
            val rows = org.json.JSONArray(column.getJSONArray("rows").objects())
            column.put("rows", rows)
            columns.put(index, column)
            for (entry in patch.getJSONArray("rows").objects()) {
                val offset = entry.getInt("offset")
                require(offset in 0 until rows.length())
                val replacement = entry.getJSONObject("row")
                require(rows.getJSONObject(offset).getString("id") == replacement.getString("id"))
                rows.put(offset, replacement)
            }
        }
    }
    return model
}

internal object PhoneRuntime {
    enum class Lifecycle { Starting, Ready, Failed }
    val lifecycle = MutableStateFlow(Lifecycle.Starting)

    fun send(json: String) {
        if (lifecycle.value != Lifecycle.Ready) return
        sendToCore(json)
    }

    private fun sendToCore(json: String) {
        try {
            Core.send(json)
        } catch (failure: IllegalStateException) {
            error.value = failure.localizedMessage ?: "Presa could not accept the command"
        }
    }

    private enum class MediaServiceStart { Idle, Requested, WaitingForForeground }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    val model = MutableStateFlow<JSONObject?>(null)
    val player = MutableStateFlow<JSONObject?>(null)
    val lyrics = MutableStateFlow<JSONObject?>(null)
    val position = MutableStateFlow(0L)
    val sessionPlayback = MutableStateFlow<SessionPlayback?>(null)
    val error = MutableStateFlow<String?>(null)
    val foreground = MutableStateFlow(false)
    val visualization = MutableStateFlow<JSONObject?>(null)
    private val updates = Channel<Unit>(Channel.CONFLATED)
    private var observer: Job? = null

    fun dismissError() { error.value = null }
    fun signalUpdates() { updates.trySend(Unit) }

    @Synchronized fun start(context: Context) {
        if (observer?.isActive == true) return
        lifecycle.value = Lifecycle.Starting
        observer = scope.launch {
            val network = context.getSystemService(ConnectivityManager::class.java)
            val callback = object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) {
                    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) command("connectivity", "available" to true)
                }
                override fun onBlockedStatusChanged(network: Network, blocked: Boolean) =
                    command("connectivity", "available" to !blocked)
                override fun onLost(network: Network) = command("connectivity", "available" to false)
            }
            val outputRoute = object : BroadcastReceiver() {
                override fun onReceive(context: Context, intent: Intent) {
                    if (intent.action == AudioManager.ACTION_AUDIO_BECOMING_NOISY) {
                        command("transport", "operation" to "output_interrupted")
                    }
                }
            }
            var monitoring = false
            var monitoringOutput = false
            var visibility: Job? = null
            var sessionFailure: String? = null
            try {
                Core.initialize(context)
                ContextCompat.registerReceiver(
                    context, outputRoute, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY),
                    ContextCompat.RECEIVER_EXPORTED,
                )
                monitoringOutput = true
                visibility = launch {
                    foreground.collect {
                        command("host_visibility", "foreground" to it)
                        if (it) signalUpdates()
                    }
                }
                sendToCore(JSONObject().put("type", "connectivity").put("available", network.activeNetwork != null).toString())
                network.registerDefaultNetworkCallback(callback)
                monitoring = true
                Core.resync()
                signalUpdates()
                var lastDrain = 0L
                var modelRevision: Long? = null
                var awaitingFullModel = false
                var mediaServiceStart = MediaServiceStart.Idle
                var wasForeground = foreground.value
                while (isActive) {
                    updates.receive()
                    val interval = if (foreground.value) 80L else if (player.value?.optBoolean("playing") == true) 500L else 0L
                    val wait = lastDrain + interval - SystemClock.elapsedRealtime()
                    if (wait > 0) delay(wait)
                    lastDrain = SystemClock.elapsedRealtime()
                    Core.drain()?.let { bytes ->
                        val update = JSONObject(bytes.decodeToString())
                        if (update.optBoolean("failed")) {
                            throw IllegalStateException(update.optString("error", "Presa stopped"))
                        }
                        if (!update.isNull("modelRevision")) {
                            val full = !update.isNull("model") && update.isNull("baseRevision")
                            if (full) awaitingFullModel = false
                            if (!awaitingFullModel) {
                                try {
                                    require(update.isNull("baseRevision") || update.getLong("baseRevision") == modelRevision)
                                    model.value = mergePhoneModel(model.value, update)
                                    modelRevision = update.getLong("modelRevision")
                                } catch (badPatch: IllegalArgumentException) {
                                    awaitingFullModel = true
                                    modelRevision = null
                                    Core.resync()
                                } catch (badPatch: org.json.JSONException) {
                                    awaitingFullModel = true
                                    modelRevision = null
                                    Core.resync()
                                }
                            }
                        }
                        if (lifecycle.value == Lifecycle.Starting) {
                            if (model.value != null) {
                                lifecycle.value = Lifecycle.Ready
                                command("host_visibility", "foreground" to foreground.value)
                            } else if (!update.isNull("error")) {
                                throw IllegalStateException(update.getString("error"))
                            }
                        }
                        val nextPlayer = update.optJSONObject("player")
                        nextPlayer?.let { next ->
                            if (!next.optBoolean("playing")) mediaServiceStart = MediaServiceStart.Idle
                            else if (player.value?.optBoolean("playing") != true) mediaServiceStart = MediaServiceStart.Requested
                            player.value = next
                            position.value = next.optLong("position")
                        }
                        update.optJSONObject("visualization")?.let { visualization.value = it }
                        if (model.value?.optString("sheet") != "lyrics") lyrics.value = null
                        else {
                            val timedLyrics = update.optJSONObject("lyrics")
                            if (timedLyrics != null) lyrics.value = timedLyrics
                            else if (!update.isNull("model")) lyrics.value = model.value?.optJSONObject("lyricsView")
                        }
                        update.optJSONObject("externalSearch")?.let { request ->
                            if (!openExternalSearch(request, context::startActivity)) error.value = "Could not open " + request.getString("label") + "."
                        }
                        if (!update.isNull("browserURL")) {
                            val uri = android.net.Uri.parse(update.getString("browserURL"))
                            if (uri.scheme in listOf("https", "http")) runCatching {
                                context.startActivity(Intent(Intent.ACTION_VIEW, uri).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                            }.onFailure { error.value = "Could not open the browser." }
                        }
                        if (!update.isNull("position")) position.value = update.getLong("position")
                        if (nextPlayer != null) {
                            sessionPlayback.value = SessionPlayback.from(nextPlayer, position.value)
                        } else if (!update.isNull("position")) {
                            sessionPlayback.value = sessionPlayback.value?.copy(position = position.value)
                        }
                        if (!update.isNull("error")) error.value = update.getString("error")
                    }
                    val visible = foreground.value
                    if (mediaServiceStart == MediaServiceStart.Requested ||
                        (mediaServiceStart == MediaServiceStart.WaitingForForeground && visible && !wasForeground)
                    ) {
                        mediaServiceStart = try {
                            context.startForegroundService(Intent(context, PlaybackService::class.java))
                            MediaServiceStart.Idle
                        } catch (failure: IllegalStateException) {
                            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S ||
                                failure !is ForegroundServiceStartNotAllowedException
                            ) throw failure
                            Log.w("PresaPlayback", "Media notification service start deferred", failure)
                            MediaServiceStart.WaitingForForeground
                        }
                    }
                    wasForeground = visible
                }
            } catch (failure: Exception) {
                if (failure is CancellationException) throw failure
                sessionFailure = failure.localizedMessage ?: "Presa could not start"
            } finally {
                visibility?.cancel()
                if (monitoringOutput) context.unregisterReceiver(outputRoute)
                if (monitoring) network.unregisterNetworkCallback(callback)
                sessionFailure?.let { message ->
                    Core.stop()
                    model.value = null
                    player.value = null
                    sessionPlayback.value = null
                    synchronized(this@PhoneRuntime) {
                        observer = null
                        lifecycle.value = Lifecycle.Failed
                        error.value = message
                    }
                }
            }
        }
    }
}

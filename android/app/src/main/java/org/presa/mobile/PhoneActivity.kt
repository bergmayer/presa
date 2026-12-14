package org.presa.mobile

import android.os.Bundle
import android.view.KeyEvent
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import org.json.JSONArray
import org.json.JSONObject

internal fun JSONArray?.objects() = (0 until (this?.length() ?: 0)).map { this!!.getJSONObject(it) }
internal fun command(type: String, vararg fields: Pair<String, Any>) {
    PhoneRuntime.send(JSONObject().apply {
        put("type", type)
        fields.forEach { (key, value) -> put(key, value) }
    }.toString())
}

class PhoneActivity : ComponentActivity() {
    private var shortcut by mutableStateOf<String?>(null)

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.action == KeyEvent.ACTION_DOWN && dispatchDiscoveryShortcut(event)) return true
        return super.dispatchKeyEvent(event)
    }

    private fun dispatchDiscoveryShortcut(event: KeyEvent): Boolean {
        if ((!event.isCtrlPressed && !event.isMetaPressed) || event.isAltPressed == event.isShiftPressed) return false
        val key = event.getUnicodeChar(0).takeIf { it in 'a'.code..'z'.code }?.toChar() ?: return false
        val model = PhoneRuntime.model.value ?: return false
        val action = if (event.isShiftPressed && key == 'a') {
            model.optJSONArray("externalSearches").objects().firstOrNull {
                it.optString("controlId") == "external-search:AppleMusic"
            }
        } else {
            val shortcut = if (event.isShiftPressed) key.uppercase() else key.toString()
            model.optJSONArray("discovery").objects().firstOrNull { it.optString("shortcut") == shortcut }
        }
        if (action == null || !action.isNull("disabled")) return false
        if (event.repeatCount == 0) invoke(action)
        return true
    }

    override fun onNewIntent(intent: android.content.Intent) {
        super.onNewIntent(intent)
        shortcut = intent.action
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString("shortcut", shortcut)
    }

    override fun onStart() { super.onStart(); PhoneRuntime.foreground.value = true }
    override fun onStop() { PhoneRuntime.foreground.value = false; super.onStop() }
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        shortcut = if (savedInstanceState == null) intent.action else savedInstanceState.getString("shortcut")
        PhoneRuntime.start(applicationContext)
        setContent {
            val model by PhoneRuntime.model.collectAsState()
            val lifecycle by PhoneRuntime.lifecycle.collectAsState()
            var searchKeyboardRequested by androidx.compose.runtime.saveable.rememberSaveable { mutableStateOf(false) }
            val themeName = model?.optJSONObject("theme")?.stringOrNull("name")
            LaunchedEffect(themeName) {
                if (themeName != null) {
                    kotlinx.coroutines.delay(500)
                    kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                        updateLauncherIcon(applicationContext, themeName)
                    }
                }
            }
            LaunchedEffect(shortcut, lifecycle) {
                if (lifecycle == PhoneRuntime.Lifecycle.Ready && shortcut != null) {
                    when (shortcut) {
                        "org.presa.mobile.SEARCH" -> {
                            searchKeyboardRequested = true
                            command("sheet", "sheet" to "search")
                        }
                        "org.presa.mobile.RANDOM_ALBUM_RADIO" -> command("home_action", "action" to "random_album_radio")
                    }
                    shortcut = null
                }
            }
            val player by PhoneRuntime.player.collectAsState()
            val error by PhoneRuntime.error.collectAsState()
            PhoneTheme(model?.optJSONObject("theme"), model?.optString("artworkMode") ?: "auto") {
                Surface(Modifier.fillMaxSize()) {
                    val columns = model?.optJSONArray("columns").objects()
                    val column = columns.lastOrNull()
                    val presented = model?.takeUnless { it.isNull("sheet") }?.getString("sheet") ?: "settings".takeIf { model?.optBoolean("settingsOpen") == true }
                    val overlay = presented?.takeIf { it != "settings" }
                    val settingsOpen = presented == "settings" || model?.optBoolean("settingsOpen") == true
                    val detail = model?.optJSONObject("detail")
                    val trackDestination = model?.optBoolean("trackDetail") == true && detail != null
                    val showsDetail = trackDestination || column?.optBoolean("detail") == true
                    val parentDepth = if (trackDestination) columns.size else (columns.size - 1).coerceAtLeast(0)
                    val tab = model?.optString("tab") ?: "library"
                    var previousTab by androidx.compose.runtime.saveable.rememberSaveable { mutableStateOf("library") }
                    LaunchedEffect(tab) { if (tab != "now_playing") previousTab = tab }
                    BackHandler(settingsOpen || tab != "library" || column != null || showsDetail) {
                        when {
                            settingsOpen -> command("dismiss", "sheet" to "settings")
                            tab == "now_playing" -> command("tab", "tab" to previousTab)
                            tab != "library" -> command("tab", "tab" to "library")
                            else -> popLibrary(parentDepth, model?.stringOrNull("navigationOwner"))
                        }
                    }
                    val columnState = androidx.compose.runtime.saveable.rememberSaveableStateHolder()
                    val columnIds = columns.map { it.getString("id") }
                    var savedColumns by remember { mutableStateOf(emptySet<String>()) }
                    LaunchedEffect(columnIds) {
                        val current = columnIds.toSet()
                        (savedColumns - current).forEach(columnState::removeState)
                        savedColumns = current
                    }
                    val expanded = tab == "now_playing"
                    val libraryTab = if (expanded) previousTab else tab
                    val canPlay = player?.isNull("key") == false || (model?.optJSONArray("queue")?.length() ?: 0) > 0
                    BoxWithConstraints(Modifier.fillMaxSize().phoneCanvas().safeDrawingPadding()) {
                        val wide = maxWidth >= 820.dp && androidx.compose.ui.platform.LocalConfiguration.current.smallestScreenWidthDp >= 600
                        LaunchedEffect(wide, tab) {
                            if (wide && tab == "queue") {
                                command("dock_queue", "history" to false)
                                command("tab", "tab" to "library")
                            }
                        }
                        Column(Modifier.fillMaxSize()) {
                            if (settingsOpen && model != null) {
                                Settings(requireNotNull(model), Modifier.weight(1f)) { command("dismiss", "sheet" to "settings") }
                                ActivityStatus(model)
                            } else if (wide) {
                                TabletLibrary(model, columns, showsDetail, detail, parentDepth, columnState, expanded, player, canPlay, Modifier.weight(1f))
                            } else PlaybackWorkspace(expanded, player, canPlay, model, Modifier.weight(1f),
                                open = { command("tab", "tab" to "now_playing") },
                                close = { command("tab", "tab" to previousTab) }) {
                                if (libraryTab == "queue") PhoneQueue(model, Modifier.weight(1f))
                                else LibraryNavigation(model, columns, showsDetail, detail, parentDepth,
                                    columnState, Modifier.weight(1f))
                            }
                            if (!wide && lifecycle == PhoneRuntime.Lifecycle.Ready) BottomBar(tab, previousTab, presented, model?.stringOrNull("navigationOwner"))
                            if (lifecycle == PhoneRuntime.Lifecycle.Failed) {
                                TextButton(onClick = {
                                    PhoneRuntime.dismissError()
                                    PhoneRuntime.start(applicationContext)
                                }) { Text("Retry") }
                            }
                        }
                    }
                    if (overlay != null && model != null) key(overlay) {
                        val instance = when (overlay) {
                            "confirm" -> model?.optJSONObject("confirmation")?.getLong("instance")
                            "input", "save_playlist" -> model?.optJSONObject("input")?.getLong("instance")
                            else -> null
                        }
                        UtilitySheet(overlay, requireNotNull(model), searchKeyboardRequested, { searchKeyboardRequested = false }) {
                            if (instance == null) command("dismiss", "sheet" to overlay)
                            else command("dismiss", "sheet" to overlay, "instance" to instance)
                        }
                    }
                    error?.let { AlertDialog(onDismissRequest = { PhoneRuntime.dismissError() }, text = { Text(it) }, confirmButton = { TextButton({ PhoneRuntime.dismissError() }) { Text("OK") } }) }
                }
            }
        }
    }
}

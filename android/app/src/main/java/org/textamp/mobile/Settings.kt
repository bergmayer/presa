package org.textamp.mobile

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.input.key.*
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun Settings(model: JSONObject, modifier: Modifier, close: () -> Unit) {
    var route by rememberSaveable { mutableStateOf<String?>(null) }
    var provider by rememberSaveable { mutableStateOf<String?>(null) }
    var editToken by rememberSaveable { mutableStateOf<Long?>(null) }
    val libraries = model.optJSONArray("libraries").objects()
    val library = libraries.firstOrNull { route == "library:" + it.getString("id") }
    val groups = model.optJSONArray("settings").objects().groupBy {
        when (val section = it.optString("section")) { "Search","Audio" -> "Behavior"; else -> section }
    }
    fun back() { if (route != null) route = null else close() }
    BackHandler(provider == null) { back() }
    val rootScroll = rememberLazyListState()
    val settingsList = if (route == null) rootScroll else key(route) { rememberLazyListState() }
    provider?.let {
        ConnectionForm(it, model, editToken, modifier) { provider = null; editToken = null }
        return
    }
    Column(modifier.fillMaxWidth().padding(horizontal = 12.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (route != null) IconButton({ back() }) { Glyph(R.drawable.chevron_left, "Back") }
            Text(library?.getString("label") ?: route ?: "Settings", Modifier.weight(1f), style = MaterialTheme.typography.headlineSmall)
            TextButton(close) { Text("Done") }
        }
        if (route == "Caches") {
            val refreshSizes = { command("refresh_cache_sizes") }
            PullToRefreshBox(isRefreshing = false, onRefresh = refreshSizes, modifier = Modifier.weight(1f)) {
                LazyColumn(state = settingsList, modifier = Modifier.fillMaxSize()) {
                    for (cache in model.optJSONArray("caches").objects()) {
                        item {
                            Text(cache.getString("label"), style = MaterialTheme.typography.titleMedium)
                            Text("Metadata and analysis   " + cache.optString("metadata"))
                            Text("Downloaded artwork   " + cache.optString("artwork"))
                            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                if (cache.optBoolean("running")) CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                                Text(cache.optString("status"), style = MaterialTheme.typography.bodySmall)
                            }
                        }
                        items(cache.optJSONArray("actions").objects()) { Choice(it) }
                    }
                    item { TextButton(refreshSizes) { Text("Refresh") } }
                }
            }
            LaunchedEffect(Unit) { refreshSizes() }
            return@Column
        }
        key(route) {
            LazyColumn(state = settingsList) {
                if (route == null) {
                    item { Text("Libraries", style = MaterialTheme.typography.titleMedium) }
                    items(libraries, key = { it.getString("id") }) { lib ->
                        val refresh = lib.optJSONObject("refresh")
                        var showActions by remember { mutableStateOf(false) }
                        Box {
                            Choice(lib, onHold = refresh?.let { { showActions = true } }) {
                                route = "library:" + lib.getString("id")
                            }
                            if (refresh != null) DropdownMenu(showActions, { showActions = false }) {
                                DropdownMenuItem(text = { Text(refresh.getString("label")) },
                                    enabled = refresh.isNull("disabled"), onClick = {
                                        showActions = false
                                        invoke(refresh)
                                    })
                            }
                        }
                    }
                    for ((id,label) in listOf("navidrome" to "Navidrome","webdav" to "WebDAV")) item {
                        TextButton({ editToken = null; provider = id }) { Text("Add $label Library") }
                    }
                    for (section in groups.keys + "Caches") item {
                        Text(section, Modifier.fillMaxWidth().clickable { route = section }.padding(vertical = 14.dp))
                    }
                    item { Text("About", style = MaterialTheme.typography.titleMedium) }
                    item {
                        val mark = painterResource(R.drawable.textamp_wordmark)
                        val showLog = { route = "Activity Log" }
                        var focused by remember { mutableStateOf(false) }
                        val focusColor = if (focused) MaterialTheme.colorScheme.primary else Color.Transparent
                        Image(mark, "Textamp", Modifier.fillMaxWidth().wrapContentWidth().widthIn(max = 480.dp)
                            .fillMaxWidth().padding(vertical = 8.dp)
                            .aspectRatio(mark.intrinsicSize.width / mark.intrinsicSize.height)
                            .border(2.dp, focusColor, RoundedCornerShape(6.dp))
                            .semantics { customActions = listOf(CustomAccessibilityAction("Open Activity Log") { showLog(); true }) }
                            .onKeyEvent { event ->
                                val activation = event.key == Key.Enter || event.key == Key.NumPadEnter || event.key == Key.DirectionCenter
                                if (activation && event.type == KeyEventType.KeyUp && !event.nativeKeyEvent.isCanceled) showLog()
                                activation
                            }
                            .onFocusChanged { focused = it.isFocused }
                            .focusable()
                            .pointerInput(Unit) {
                                var last = 0L
                                var taps = 0
                                detectTapGestures {
                                    val now = android.os.SystemClock.uptimeMillis()
                                    taps = if (now - last <= viewConfiguration.doubleTapTimeoutMillis) taps + 1 else 1
                                    last = now
                                    if (taps == 4) { taps = 0; showLog() }
                                }
                            }, colorFilter = ColorFilter.tint(MaterialTheme.colorScheme.primary))
                    }
                } else if (library != null) {
                    for (page in library.optJSONArray("pages").objects()) {
                        item { Text(page.getString("title"), style = MaterialTheme.typography.titleMedium) }
                        items(page.optJSONArray("actions").objects()) { action ->
                            when (action.optString("kind")) {
                                "connection","audiomuse" -> Choice(action) {
                                    editToken = action.getLong("token")
                                    provider = if (action.optString("kind") == "audiomuse") "audiomuse" else library.getString("provider")
                                }
                                else -> Preference(action)
                            }
                        }
                    }
                } else if (route == "Activity Log") {
                    item {
                        val history by produceState("") { value = withContext(Dispatchers.IO) { Core.activityHistory().decodeToString() } }
                        SelectionContainer { Text(history) }
                    }
                } else {
                    val preferences = groups[route].orEmpty().groupBy { it.stringOrNull("group") ?: it.optString("section") }
                    for ((group, options) in preferences.entries.sortedBy { if (it.key == "Artwork") 0 else 1 }) {
                        if (options.all { it.optString("kind") == "choice" }) item {
                            Picker(group, options)
                        } else {
                            item { Text(group, style = MaterialTheme.typography.titleMedium) }
                            items(options) { Preference(it) }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun Picker(label: String, choices: List<JSONObject>, fallback: String = "") {
    var show by remember { mutableStateOf(false) }
    Box {
        ListItem(headlineContent = { Text(label) }, trailingContent = { Text(choices.firstOrNull { it.optBoolean("checked") }?.getString("label") ?: fallback) },
            modifier = Modifier.clickable(enabled = choices.any { it.isNull("disabled") }, role = Role.Button) { show = true })
        DropdownMenu(show, { show = false }) {
            choices.forEach { action ->
                val checked = action.optBoolean("checked")
                DropdownMenuItem(
                    text = { Text(action.getString("label")) },
                    modifier = Modifier.semantics { selected = checked },
                    trailingIcon = if (checked) ({ Glyph(R.drawable.check) }) else null,
                    enabled = action.isNull("disabled"),
                    onClick = { show = false; invoke(action) },
                )
            }
        }
    }
}

@Composable
private fun Preference(action: JSONObject) {
    val label = action.getString("label")
    val choices = action.optJSONArray("choices")
    val bounds = action.optJSONArray("bounds")
    when {
        choices != null -> Picker(label, choices.objects(), action.optString("value"))
        action.optString("kind") == "toggle" -> ListItem(headlineContent = { Text(label) },
            trailingContent = { Switch(action.optBoolean("checked"), null) },
            modifier = Modifier.toggleable(
                value = action.optBoolean("checked"),
                enabled = action.isNull("disabled"),
                role = Role.Switch,
                onValueChange = { invoke(action) },
            ))
        bounds?.length() == 3 -> {
            val count = bounds.getInt(0)
            val min = bounds.getInt(1)
            val max = bounds.getInt(2)
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(label, Modifier.weight(1f))
                Text(count.toString())
                IconButton(
                    { command("set_singles", "count" to count - 1) },
                    Modifier.semantics {
                        contentDescription = "Decrease Singles track limit"
                        stateDescription = count.toString()
                    },
                    enabled = count > min,
                ) { Text("−", Modifier.clearAndSetSemantics {}) }
                IconButton(
                    { command("set_singles", "count" to count + 1) },
                    Modifier.semantics {
                        contentDescription = "Increase Singles track limit"
                        stateDescription = count.toString()
                    },
                    enabled = count < max,
                ) { Text("+", Modifier.clearAndSetSemantics {}) }
            }
        }
        else -> Choice(action)
    }
}

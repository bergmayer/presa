package org.presa.mobile

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import org.json.JSONArray
import org.json.JSONObject

@Composable
internal fun PhoneQueue(model: JSONObject?, modifier: Modifier, docked: Boolean = false) {
    val player by PhoneRuntime.player.collectAsState()
    val history = model?.optString("dockedQueue") == "history"
    val array = model?.optJSONArray(if (history) "history" else "queue")
    val entries = remember(array) { array.objects() }
    val keys = remember(entries, history) { if (history) emptyList() else entries.map { it.getString("key") } }
    var edit by rememberSaveable(history, entries.isEmpty()) { mutableStateOf(false) }
    val nextScroll = rememberLazyListState()
    val historyScroll = rememberLazyListState()
    val state = if (history) historyScroll else nextScroll
    var drop by remember { mutableIntStateOf(-1) }
    fun move(from: Int, destination: Int) {
        if (destination !in entries.indices || destination == from) return
        command("queue_move", "from" to from, "to" to (if (destination > from) destination + 1 else destination),
            "keys" to JSONArray(keys))
    }
    Column(modifier.fillMaxWidth()) {
        if (docked) Row(Modifier.fillMaxWidth().background(columnHeaderColor()), verticalAlignment = Alignment.CenterVertically) {
            if (!history) IconButton({ edit = !edit }, enabled = entries.isNotEmpty()) { Glyph(if (edit) R.drawable.check else R.drawable.pencil, if (edit) "Done" else "Edit Queue") }
            Text(if (history) "History" else "Next", Modifier.padding(8.dp),style = MaterialTheme.typography.titleMedium)
        } else {
            Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                if (history) Spacer(Modifier.weight(1f))
                if (history) TextButton({ command("clear_history") }, enabled = entries.isNotEmpty()) { Text("Clear History") }
                else {
                    IconButton({ edit = !edit }, enabled = entries.isNotEmpty()) { Glyph(if (edit) R.drawable.check else R.drawable.pencil, if (edit) "Done" else "Edit Queue") }
                    Spacer(Modifier.weight(1f))
                    ActionMenu("Queue Type", model?.optJSONArray("queueModes").objects(), icon = R.drawable.list_music, value = model?.optString("queueMode"), modePicker = true)
                    ActionMenu("Queue Tools", model?.optJSONArray("tools").objects(), icon = R.drawable.clipboard_pen_line)
                }
            }
            Text("Play Queue", Modifier.padding(horizontal = 16.dp, vertical = 6.dp).semantics { heading() }, style = MaterialTheme.typography.headlineLarge)
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(horizontal = 12.dp)) {
                for ((index,label) in listOf("Next","History").withIndex()) {
                    val showHistory = index == 1
                    SegmentedButton(showHistory == history, { command("dock_queue", "history" to showHistory) },
                        SegmentedButtonDefaults.itemShape(index, 2)) { Text(label) }
                }
            }
        }
        if (entries.isEmpty()) Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            Text(if (history) "History is empty" else "Queue is empty")
        } else LazyColumn(state = state, modifier = Modifier.queueReorder(state, keys, edit && !history, { drop = it }, ::move)) {
            itemsIndexed(entries, key = { _, entry -> entry.getString("id") }) { index, entry ->
                var menu by remember { mutableStateOf(false) }
                val title = entry.getString("title")
                val enabled = entry.optBoolean("available", true)
                fun queue(type: String, vararg fields: Pair<String,Any>) =
                    command(type, "key" to entry.getString("key"), "index" to index, *fields)
                fun historyAction(operation: String) = command("history_track", "id" to entry.getString("id"), "operation" to operation)
                fun details() { if (history) historyAction("details") else entry.optJSONObject("details")?.let(::invoke) }
                SwipeRemoveRow(enabled = !history && !edit, label = "Remove $title", remove = { queue("queue_remove") }) {
                    Row(Modifier.fillMaxWidth()
                        .background(if (index == drop || entry.optBoolean("selected"))
                            MaterialTheme.colorScheme.primary.copy(alpha=.16f).compositeOver(MaterialTheme.colorScheme.surfaceContainer)
                            else libraryRowBackground(0))
                        .contextMenuKeys(enabled, activate = ::details) { menu = true }
                        .combinedClickable(enabled = enabled, onLongClick = { menu = true }, onClick = ::details)
                        .padding(horizontal = 8.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                        IconButton({ if (history) historyAction("play") else queue("queue_play") }, enabled = enabled) {
                            val current = !history && entry.optBoolean("selected")
                            Glyph(if (current && player?.optBoolean("playing") == true) R.drawable.volume_2 else R.drawable.play, "Play $title",
                                Modifier.size(22.dp).semantics { if (current) stateDescription = "Now Playing" })
                        }
                        Column(Modifier.weight(1f)) {
                            Text(title, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            Text(if (history) listOf(entry.optString("artist"),entry.optString("album")).filter(String::isNotBlank).joinToString(" · ") else entry.optString("subtitle"),
                                style = MaterialTheme.typography.bodySmall, maxLines = 2)
                        }
                        if (edit && !history) {
                            IconButton({ queue("queue_remove") }) { Text("−", Modifier.semantics { contentDescription = "Remove $title" }) }
                            if (entries.size > 1) Box {
                                var moveMenu by remember { mutableStateOf(false) }
                                val directions = listOf(index - 1 to "Move Up", index + 1 to "Move Down")
                                    .filter { (destination, _) -> destination in entries.indices }
                                IconButton({ moveMenu = true }, Modifier.size(44.dp).semantics {
                                    contentDescription = "Move $title"
                                    customActions = directions.map { (destination, label) ->
                                        CustomAccessibilityAction(label) { move(index, destination); true }
                                    }
                                }) { Text("≡", Modifier.clearAndSetSemantics {}) }
                                DropdownMenu(moveMenu, { moveMenu = false }) {
                                    for ((destination, label) in directions) {
                                        DropdownMenuItem(text = { Text(label) }, onClick = {
                                            moveMenu = false
                                            move(index, destination)
                                        })
                                    }
                                }
                            }
                        }
                    }
                    DropdownMenu(menu, { menu = false }) {
                        fun hide(action: () -> Unit) { menu = false; action() }
                        if (!history) DropdownMenuItem(text = { Text("Play") }, onClick = { hide { queue("queue_play") } })
                        if (history || entry.optJSONObject("details") != null) DropdownMenuItem(text = { Text("Track Details") }, onClick = { hide(::details) })
                        if (history) DropdownMenuItem(text = { Text("Play Next") }, onClick = { hide { historyAction("next") } })
                        else {
                            if (edit && index > 0) DropdownMenuItem(text = { Text("Move Up") }, onClick = { hide { move(index,index-1) } })
                            if (edit && index < entries.lastIndex) DropdownMenuItem(text = { Text("Move Down") }, onClick = { hide { move(index,index+1) } })
                            if (index > 0) DropdownMenuItem(text = { Text("Remove Above") }, onClick = { hide { queue("queue_remove_side","above" to true) } })
                            if (index < entries.lastIndex) DropdownMenuItem(text = { Text("Remove Below") }, onClick = { hide { queue("queue_remove_side","above" to false) } })
                            DropdownMenuItem(text = { Text("Remove") }, onClick = { hide { queue("queue_remove") } })
                        }
                    }
                }
            }
        }
    }
}

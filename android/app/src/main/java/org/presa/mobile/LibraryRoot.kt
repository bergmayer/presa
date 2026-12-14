package org.presa.mobile

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.ui.platform.LocalContext
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import org.json.JSONObject

@Composable
internal fun LibraryRoot(model: JSONObject?, modifier: Modifier, collapsed: Boolean = false) {
    var expanded by rememberSaveable { mutableStateOf(arrayListOf<String>()) }
    val roots = model?.optJSONArray("roots").objects()
    val groups = model?.optJSONArray("sidebarGroups").objects().associateBy { it.getString("label") }
    val sections = roots.groupBy { it.stringOrNull("section") }
    val context = LocalContext.current
    val startup = remember(context) { context.assets.open("library-roots.txt").bufferedReader().use { it.readLines() } }
    LazyColumn(modifier, state = rememberLazyListState()) {
        val opening = model == null || model.optBoolean("libraryLoading")
        if (model == null) {
            items(startup, key = { it }) { title ->
                LibraryMenuRow {
                    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(horizontal = 16.dp),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Glyph(libraryIcon(title, null))
                        Text(title)
                    }
                }
            }
        }
        if (!collapsed && !opening && model?.optJSONArray("libraries").objects().isEmpty()) item {
            Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 30.dp),
                horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Glyph(R.drawable.music_house, modifier = Modifier.size(48.dp))
                Text("Your Music Library", style = MaterialTheme.typography.titleLarge)
                Text("Connect to Navidrome or a WebDAV library.")
                Button({ command("sheet", "sheet" to "settings") }) { Text("Add Library") }
            }
        }
        val displayed = mutableSetOf<String>()
        for (root in roots) {
            val section = root.stringOrNull("section")
            val group = section?.let(groups::get)
            if (collapsed) {
                val item = group ?: root
                val label = section ?: root.getString("label")
                if (group == null || displayed.add(label)) item(key = item.getLong("token")) {
                    IconButton({ invoke(item) }) { Glyph(libraryIcon(label, null), label) }
                }
            } else if (section == null || group == null) item(key = root.getLong("token")) { Destination(root, false) }
            else if (displayed.add(section)) {
                item(key = section) {
                    LibraryMenuRow {
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            Row(Modifier.weight(1f).heightIn(min = 48.dp).clickable { invoke(group) }
                                .padding(horizontal = 16.dp, vertical = 6.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                Glyph(libraryIcon(section, null)); Text(section)
                            }
                            if (group.optBoolean("canExpand")) IconButton({
                                expanded = ArrayList(if (section in expanded) expanded - section else expanded + section)
                            }, modifier = Modifier.semantics { contentDescription = (if (section in expanded) "Collapse " else "Expand ") + section }) {
                                Glyph(if (section in expanded) R.drawable.chevron_down else R.drawable.chevron_right, modifier = Modifier.size(14.dp))
                            }
                        }
                    }
                }
                if (section in expanded && group.optBoolean("canExpand"))
                    items(sections[section].orEmpty(), key = { it.getLong("token") }) { Destination(it, true) }
            }
        }
    }
}

@Composable
private fun LibraryMenuRow(nested: Boolean = false, content: @Composable () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Column(Modifier.fillMaxWidth().background(libraryRowBackground(0))) {
        content()
        HorizontalDivider(Modifier.padding(start = if (nested) 70.dp else 50.dp, end = 16.dp),
            thickness = .5.dp, color = colors.outline.copy(alpha = .2f))
    }
}

@Composable
private fun Destination(item: JSONObject, nested: Boolean) {
    val context = item.optJSONArray("context").objects()
    var menu by remember { mutableStateOf(false) }
    LibraryMenuRow(nested) {
        Box {
            Row(Modifier.fillMaxWidth().contextMenuKeys(context.isNotEmpty(), activate = { invoke(item) }) { menu = true }.combinedClickable(role = Role.Button,
                onLongClickLabel = if (context.isEmpty()) null else "Playlist actions",
                onLongClick = if (context.isEmpty()) null else ({ menu = true }),
                onClick = { invoke(item) }
            ).heightIn(min = 48.dp).padding(start = if (nested) 36.dp else 16.dp, end = 12.dp),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Glyph(libraryIcon(item.getString("label"), item.stringOrNull("section")))
                Text(item.getString("label"), Modifier.padding(vertical = 10.dp))
            }
            DropdownMenu(menu, { menu = false }) {
                for (action in context) CommandMenuItem(action) { menu = false }
            }
        }
    }
}

@Composable
internal fun LibraryHeader(model: JSONObject?) {
    val stations = model?.optJSONArray("libraryStations").objects()
    val context = LocalContext.current
    val preferences = remember(context) { context.getSharedPreferences("phone-navigation", 0) }
    var preferred by remember { mutableStateOf(preferences.getString("libraryRadioStation", "randomAlbum")) }
    val station = stations.firstOrNull { it.optString("value") == preferred }
        ?: stations.firstOrNull { it.optString("value") == "randomAlbum" } ?: stations.firstOrNull()
    var choosing by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Text("Library", Modifier.weight(1f).padding(vertical = 12.dp), style = MaterialTheme.typography.headlineLarge,
            fontWeight = FontWeight.Bold)
        if (station != null) Box {
            Box(Modifier.size(48.dp).contextMenuKeys(activate = { invoke(station) }) { choosing = true }.combinedClickable(role = Role.Button, onLongClickLabel = "Choose station",
                onLongClick = { choosing = true }, onClick = { invoke(station) }).semantics {
                contentDescription = "Radio"
                stateDescription = station.getString("label")
            }, contentAlignment = Alignment.Center) { Glyph(R.drawable.radio) }
            DropdownMenu(choosing, { choosing = false }) {
                for (option in stations) DropdownMenuItem(text = { Text(option.getString("label")) },
                    trailingIcon = if (option == station) ({ Text("✓") }) else null,
                    onClick = {
                        preferred = option.getString("value")
                        preferences.edit().putString("libraryRadioStation", preferred).apply()
                        choosing = false
                    })
            }
        }
        IconButton({ command("sheet", "sheet" to "library_picker") }) { Glyph(R.drawable.library_books, "Switch Library") }
        IconButton({ command("sheet", "sheet" to "settings") }) { Glyph(R.drawable.settings, "Settings") }
    }
}

@Composable
internal fun LibraryBack(canReturn: Boolean, back: () -> Unit) {
    var menu by remember { mutableStateOf(false) }
    Box {
        Box(Modifier.size(48.dp).contextMenuKeys(activate = back) { menu = true }.combinedClickable(role = Role.Button,
            onLongClickLabel = "Navigation options", onLongClick = { menu = true }, onClick = back),
            contentAlignment = Alignment.Center) { Glyph(R.drawable.chevron_left, "Back") }
        DropdownMenu(menu, { menu = false }) {
            DropdownMenuItem(text = { Text("Up One Level") }, onClick = { menu = false; back() })
            DropdownMenuItem(text = { Text("Return to Previous Location") }, enabled = canReturn,
                onClick = { menu = false; command("return_to_previous_location") })
        }
    }
}

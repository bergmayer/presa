package org.presa.mobile

import androidx.compose.ui.input.InputMode
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.input.key.*
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import android.net.Uri
import android.provider.OpenableColumns
import java.io.File
import java.util.UUID
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.first
import org.json.JSONObject

@Composable
internal fun Choice(item: JSONObject, background: Color = MaterialTheme.colorScheme.surfaceContainer, highlighted: Boolean = false, onHold: (() -> Unit)? = null, activate: () -> Unit = { invoke(item) }) {
    val unavailable = item.stringOrNull("disabled")
    val enabled = unavailable == null
    val destructive = item.optBoolean("destructive") && enabled
    val colors = MaterialTheme.colorScheme
    val checked = item.optBoolean("checked")
    ListItem(headlineContent = { Text(item.getString("label")) },
        supportingContent = item.stringOrNull("subtitle")?.takeIf { it.isNotBlank() }?.let { { Text(it) } },
        colors = ListItemDefaults.colors(
            containerColor = background,
            headlineColor = when {
                !enabled -> colors.onSurface.copy(alpha = .38f)
                destructive -> colors.error
                else -> colors.onSurface
            },
            supportingColor = if (enabled) colors.onSurfaceVariant else colors.onSurface.copy(alpha = .38f),
            trailingIconColor = if (enabled) colors.onSurfaceVariant else colors.onSurface.copy(alpha = .38f),
        ),
        trailingContent = when {
            checked -> ({ Text("✓", Modifier.clearAndSetSemantics {}) })
            item.optBoolean("submenu") -> ({ Text("›") })
            else -> null
        }, modifier = Modifier.semantics {
            if (unavailable != null) stateDescription = unavailable
            if (highlighted || !item.isNull("checked")) selected = highlighted || checked
        }
            .contextMenuKeys(enabled && onHold != null, activate = activate) { onHold?.invoke() }
            .combinedClickable(enabled = enabled, onLongClick = onHold, onClick = activate))
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
internal fun UtilitySheet(sheet: String, model: JSONObject, searchKeyboardRequested: Boolean,
    onSearchKeyboardShown: () -> Unit, dismiss: () -> Unit) {
    val form = model.optJSONObject("input")
    val inputInstance = form?.getLong("instance")
    if (sheet == "input" && form?.stringOrNull("fileMode") != null) {
        key(inputInstance) { PlaylistDocumentPicker(form) }
        return
    }
    val dialog = model.optJSONObject("dialog")
    val journey = model.optJSONObject("journey")
    var query by rememberSaveable(sheet, inputInstance) { mutableStateOf(when (sheet) {
        "input", "save_playlist" -> form?.optString("text").orEmpty()
        else -> ""
    }) }
    val results = when (sheet) {
        "search" -> if (model.optString("searchQuery") == query) model.optJSONArray("search").objects() else emptyList()
        "palette" -> model.optJSONArray("palette").objects()
        else -> emptyList()
    }
    val palettePath = model.optJSONArray("palettePath")
    val path = palettePath?.toString()
    val choosingPlaylist = palettePath?.length() == 1 && palettePath.optString(0) == "Add to Playlist"
    var selection by rememberSaveable(query, path) { mutableIntStateOf(0) }
    val chosen = results.getOrNull(selection)
    val list = rememberLazyListState()
    LaunchedEffect(selection, path) {
        if (sheet == "palette" && selection in results.indices) list.scrollToItem(selection)
    }
    LaunchedEffect(path) {
        if (sheet == "palette" && choosingPlaylist) query = ""
    }
    LaunchedEffect(query) {
        if (sheet == "search") list.requestScrollToItem(0)
    }
    fun submit() {
        when (sheet) {
            "search" -> command("search", "query" to query, "submit" to true)
            "palette" -> chosen?.takeIf { it.isNull("disabled") }?.let(::invoke)
            "input", "save_playlist" -> if (query.isNotBlank() && inputInstance != null) command("submit_input", "instance" to inputInstance, "text" to query)
        }
    }
    val title = when (sheet) {
        "palette" -> when {
            choosingPlaylist -> "Add to Playlist"
            query.isBlank() -> palettePath?.let { it.optString(it.length() - 1) }
                ?.takeIf(String::isNotBlank) ?: "Command Palette"
            else -> "Command Palette"
        }
        "track_info" -> "Track Info"
        "related" -> "Similar Tracks"
        "save_playlist" -> "Save Playlist"
        "input" -> form?.optString("title").orEmpty()
        "confirm" -> model.optJSONObject("confirmation")?.optString("title").orEmpty()
        "library_picker" -> "Switch Library"
        "journey" -> if (journey?.optBoolean("radio") == true) "Radio" else "Journey"
        "biography", "text", "view_options", "artist_radio" -> dialog?.optString("title").orEmpty()
        else -> sheet.replaceFirstChar { it.uppercase() }
    }
    val usesTextField = sheet in setOf("search", "palette", "input", "save_playlist")
    val queryField = sheet == "search" || sheet == "palette"
    val shortWindow = LocalConfiguration.current.screenHeightDp < 480
    val sheetState = rememberModalBottomSheetState(
        skipPartiallyExpanded = sheet == "downloads" || (usesTextField && sheet != "search" && shortWindow),
    )
    val scope = rememberCoroutineScope()
    ModalBottomSheet(onDismissRequest = dismiss, sheetState = sheetState, dragHandle = null) {
        val canResize = sheetState.hasPartiallyExpandedState && !WindowInsets.isImeVisible
        val partial = sheetState.currentValue == SheetValue.PartiallyExpanded
        val grabber = if (canResize) {
            val resize: () -> Unit = {
                scope.launch { if (partial) sheetState.expand() else sheetState.partialExpand() }
            }
            Modifier.clickable(onClick = resize).clearAndSetSemantics {
                contentDescription = "Sheet Grabber"
                stateDescription = if (partial) "Half height" else "Full height"
                role = Role.Button
                onClick { resize(); true }
            }
        } else Modifier
        Box(Modifier.align(Alignment.CenterHorizontally).widthIn(min = 64.dp).then(grabber),
            contentAlignment = Alignment.Center) {
            BottomSheetDefaults.DragHandle()
        }
        if (sheet == "lyrics" || (usesTextField && WindowInsets.isImeVisible)) {
            LaunchedEffect(sheetState) {
                snapshotFlow { sheetState.currentValue }.first { it != SheetValue.Hidden }
                sheetState.expand()
            }
        }
        Column(Modifier.fillMaxWidth().heightIn(min = 240.dp).fillMaxHeight(.9f).phoneCanvas().padding(horizontal = 16.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (sheet == "biography") dialog?.optJSONObject("search")?.let { ArtistSearch(it) }
                if (sheet == "palette" && query.isEmpty()) model.optJSONObject("paletteBack")?.let { TextButton({ invoke(it) }) { Text("Back") } }
                Text(title, Modifier.weight(1f).semantics { heading() },
                    style = if (sheet == "related") MaterialTheme.typography.headlineSmall else MaterialTheme.typography.titleLarge)
                IconButton(dismiss) { Glyph(R.drawable.chevron_down, "Dismiss") }
            }
            Column(Modifier.weight(1f)) sheetBody@ {
                if (sheet == "track_info" || sheet == "related") {
                    val detail = model.optJSONObject("playingDetail")
                    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(vertical = 12.dp)) {
                        if (detail == null) CircularProgressIndicator()
                        else if (sheet == "track_info") MetadataRows(detail)
                        else RelatedMusicSection(detail, standalone = true)
                    }
                    return@sheetBody
                }
                if (sheet == "lyrics") { Lyrics(Modifier.weight(1f)); return@sheetBody }
                if (sheet == "journey") {
                    if (journey != null) JourneyForm(journey)
                    return@sheetBody
                }
                if (sheet == "artist_radio") {
                    if (dialog != null) ArtistMixPicker(dialog)
                    return@sheetBody
                }
                if (usesTextField) {
                    val hint = when (sheet) {
                        "search" -> "Search your library"
                        "palette" -> if (choosingPlaylist) "Find a playlist" else "Find a command"
                        "save_playlist" -> "Playlist Name"
                        else -> title
                    }
                    val focus = remember { FocusRequester() }
                    val keyboard = LocalSoftwareKeyboardController.current
                    val keyboardNavigation = LocalInputModeManager.current.inputMode == InputMode.Keyboard
                    LaunchedEffect(sheet, searchKeyboardRequested) {
                        if (sheet == "search" && searchKeyboardRequested) {
                            focus.requestFocus()
                            keyboard?.show()
                            onSearchKeyboardShown()
                        } else if (sheet != "search" || keyboardNavigation) focus.requestFocus()
                    }
                    OutlinedTextField(query, { value ->
                        query = value
                        when (sheet) {
                            "search","palette" -> command(sheet, "query" to value)
                            else -> inputInstance?.let { command("edit_input", "instance" to it, "text" to value) }
                        }
                    }, Modifier.fillMaxWidth().then(if (queryField) Modifier.semantics { contentDescription = hint } else Modifier)
                        .focusRequester(focus).onPreviewKeyEvent { event ->
                        if (sheet != "palette" || event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                        when (event.key) {
                            Key.DirectionUp -> selection = (selection - 1).coerceAtLeast(0)
                            Key.DirectionDown -> selection = (selection + 1).coerceAtMost(results.lastIndex.coerceAtLeast(0))
                            Key.DirectionLeft -> if (query.isEmpty()) model.optJSONObject("paletteBack")?.let(::invoke) else return@onPreviewKeyEvent false
                            Key.DirectionRight -> if (query.isEmpty() && chosen?.optBoolean("submenu") == true) invoke(chosen) else return@onPreviewKeyEvent false
                            Key.Enter, Key.NumPadEnter -> if (event.nativeKeyEvent.repeatCount == 0) submit()
                            else -> return@onPreviewKeyEvent false
                        }
                        true
                    }, singleLine = true,
                        label = if (queryField) null else ({ Text(hint) }),
                        placeholder = if (queryField) ({ Text(hint) }) else null,
                        keyboardOptions = KeyboardOptions(
                            autoCorrectEnabled = sheet !in setOf("search", "palette"),
                            imeAction = if (sheet == "search" || sheet == "palette") ImeAction.Search else ImeAction.Done,
                        ),
                        keyboardActions = KeyboardActions(onSearch = { submit() }, onDone = { submit() }),
                    )
                }
                LazyColumn(Modifier.fillMaxWidth().weight(1f), state = list) {
                    when (sheet) {
                        "input","save_playlist" -> item { Button({ submit() }, enabled = query.isNotBlank()) { Text(form?.stringOrNull("submit") ?: "Save") } }
                        "search","palette" -> {
                            itemsIndexed(results, key = { _, item -> item.getLong("token") }) { index, item ->
                                val selected = sheet == "palette" && index == selection
                                val colors = MaterialTheme.colorScheme
                                val background = when {
                                    selected -> colors.primary.copy(alpha = .15f).compositeOver(colors.surfaceContainer)
                                    sheet == "search" -> libraryRowBackground(index)
                                    else -> colors.surfaceContainer
                                }
                                if (query.isBlank() && item.has("removeRecentToken")) {
                                    val remove = { command("invoke", "token" to item.getLong("removeRecentToken")) }
                                    val dismiss = rememberSwipeToDismissBoxState()
                                    LaunchedEffect(dismiss) {
                                        snapshotFlow { dismiss.settledValue }
                                            .first { it == SwipeToDismissBoxValue.EndToStart }
                                        remove()
                                    }
                                    SwipeToDismissBox(
                                        state = dismiss,
                                        enableDismissFromStartToEnd = false,
                                        modifier = Modifier.semantics {
                                            customActions = listOf(CustomAccessibilityAction("Delete") { remove(); true })
                                        },
                                        backgroundContent = {
                                            Box(
                                                Modifier.fillMaxSize().background(colors.errorContainer).padding(horizontal = 20.dp),
                                                contentAlignment = Alignment.CenterEnd,
                                            ) {
                                                Text("Delete", color = colors.onErrorContainer)
                                            }
                                        },
                                    ) { Choice(item, background, selected) }
                                } else {
                                    Choice(item, background, selected)
                                }
                            }
                            if (query.isNotBlank() && results.isEmpty() && model.isNull("loading") &&
                                (sheet == "palette" || (model.optString("searchQuery") == query && !model.optBoolean("searchPending")))) item { Text("No matches") }
                        }
                        "confirm" -> item {
                            Text(model.optJSONObject("confirmation")?.optString("text").orEmpty())
                            model.optJSONObject("confirmation")?.let { confirmation ->
                                val instance = confirmation.getLong("instance")
                                Row {
                                    TextButton({ command("confirm", "instance" to instance, "accept" to false) }) { Text("Cancel") }
                                    TextButton({ command("confirm", "instance" to instance, "accept" to true) }) {
                                        Text(confirmation.optString("submit", "Confirm"), color = if (confirmation.optBoolean("destructive")) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary)
                                    }
                                }
                            }
                        }
                        "library_picker" -> items(model.optJSONArray("libraries").objects()) { Choice(it) }
                        "downloads" -> {
                            model.stringOrNull("lyrics")?.let { item { Text(it) } }
                            items(model.optJSONArray("downloads").objects()) { Choice(it) }
                        }
                        else -> if (dialog != null) {
                            dialog.stringOrNull("text")?.takeIf(String::isNotBlank)?.let { text ->
                                item { SelectionContainer { Text(text) } }
                            }
                            if (dialog.optBoolean("loading")) item { CircularProgressIndicator() }
                            for (group in listOf("actions","selected","choices")) items(dialog.optJSONArray(group).objects()) { Choice(it) }
                        }
                    }
                }
            }
            ActivityStatus(model, inUtilitySheet = true)
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun JourneyForm(journey: JSONObject) {
    var endpoint by rememberSaveable { mutableStateOf<String?>(null) }
    LazyColumn {
        for (field in if (journey.optBoolean("radio")) listOf("start") else listOf("start", "end")) item {
            ListItem(headlineContent = { Text(journey.optString(field).ifBlank { "Choose a track" }) },
                overlineContent = { Text(field.replaceFirstChar { it.uppercase() } + " track") },
                trailingContent = { Glyph(R.drawable.search) }, modifier = Modifier.clickable {
                    endpoint = field
                    command("journey_endpoint", "endpoint" to field)
                })
        }
        if (!journey.optBoolean("radio")) item {
            var count by rememberSaveable { mutableStateOf(journey.optString("count")) }
            OutlinedTextField(count, { count = it; command("journey_count", "count" to it) },
                singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = androidx.compose.ui.text.input.KeyboardType.Number),
                label = { Text("Maximum tracks (5–100)") })
        }
        if (journey.optBoolean("loading")) item { CircularProgressIndicator() }
        journey.stringOrNull("error")?.let { item { Text(it) } }
        items(journey.optJSONArray("actions").objects().filter { it.optString("label") != "Back" }) { action ->
            TextButton({ invoke(action) }, enabled = action.isNull("disabled") && !journey.optBoolean("loading") &&
                (journey.optBoolean("ready") || journey.optString("start").isNotBlank())) { Text(action.getString("label")) }
        }
    }
    endpoint?.let { field ->
        ModalBottomSheet(onDismissRequest = { endpoint = null }) {
            Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    if (journey.optBoolean("drilled")) IconButton({ command("journey_back") }) { Glyph(R.drawable.chevron_left, "Back") }
                    Text(field.replaceFirstChar { it.uppercase() } + " track", Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
                    TextButton({ endpoint = null }) { Text("Done") }
                }
                var query by rememberSaveable(field) { mutableStateOf("") }
                val focus = remember { FocusRequester() }
                LaunchedEffect(field) { focus.requestFocus() }
                OutlinedTextField(query, { query = it; command("journey_query", "endpoint" to field, "query" to it) },
                    Modifier.fillMaxWidth().focusRequester(focus), singleLine = true, label = { Text("Find a track") })
                if (journey.optBoolean("loading")) CircularProgressIndicator()
                LazyColumn {
                    items(journey.optJSONArray("choices").objects()) { choice ->
                        Choice(choice) { invoke(choice); if (choice.optString("kind") == "track") endpoint = null }
                    }
                }
            }
        }
    }
}

@Composable
internal fun ArtistMixPicker(dialog: JSONObject) {
    var query by rememberSaveable { mutableStateOf(dialog.optString("query")) }
    fun search(value: String) {
        query = value
        command("artist_radio_query", "query" to value)
    }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedTextField(query, ::search, modifier = Modifier.weight(1f), singleLine = true,
            label = { Text("Find artists") },
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Search),
            trailingIcon = if (query.isEmpty()) null else ({
                IconButton({ search("") }, Modifier.semantics { contentDescription = "Clear search" }) { Text("×") }
            }))
        dialog.optJSONArray("actions").objects().firstOrNull()?.let { play ->
            Button({ invoke(play) }, enabled = play.isNull("disabled")) { Text(play.getString("label")) }
        }
    }
    val selected = dialog.optJSONArray("selected").objects()
    if (selected.isNotEmpty()) LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        items(selected, key = { it.getLong("token") }) { artist ->
            val label = artist.getString("label")
            InputChip(selected = true, onClick = { invoke(artist) }, label = { Text(label) },
                trailingIcon = { Text("×") }, modifier = Modifier.semantics { contentDescription = "Remove $label" })
        }
    }
    if (query.isBlank() || query != dialog.optString("query")) return
    val choices = dialog.optJSONArray("choices").objects()
    LazyColumn {
        if (choices.isEmpty()) item { Text("No matching artists", Modifier.padding(12.dp)) }
        itemsIndexed(choices, key = { _, artist -> artist.getLong("token") }) { index, artist ->
            ListItem(headlineContent = { Text(artist.getString("label")) }, trailingContent = { Text("+") },
                colors = ListItemDefaults.colors(containerColor = libraryRowBackground(index)),
                modifier = Modifier.clickable(enabled = artist.isNull("disabled")) {
                    invoke(artist)
                    search("")
                })
        }
    }
}

@Composable
private fun PlaylistDocumentPicker(form: JSONObject) {
    val context = LocalContext.current
    val resolver = context.contentResolver
    val scope = rememberCoroutineScope()
    val generation = form.getLong("generation")
    val instance = form.getLong("instance")
    val exporting = form.getString("fileMode") == "export"
    fun complete(uri: Uri?) {
        scope.launch {
            try {
                val path = withContext(Dispatchers.IO) {
                    if (uri == null) return@withContext null
                    if (exporting) {
                        val bytes = requireNotNull(Core.asset(form.getString("asset")))
                        requireNotNull(resolver.openOutputStream(uri, "wt")).use { it.write(bytes) }
                        uri.toString()
                    } else {
                        val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
                            if (it.moveToFirst()) it.getString(0) else null
                        }?.substringAfterLast('/')?.takeUnless { it == "." || it == ".." || it.isBlank() } ?: "Playlist.m3u"
                        val directory = File(context.cacheDir, "playlist-imports/" + UUID.randomUUID())
                        check(directory.mkdirs())
                        val file = File(directory, name)
                        try {
                            requireNotNull(resolver.openInputStream(uri)).use { input ->
                                file.outputStream().use { output ->
                                    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
                                    var copied = 0
                                    while (true) {
                                        val count = input.read(buffer)
                                        if (count == -1) break
                                        copied += count
                                        require(copied <= 16 * 1024 * 1024) { "Playlist exceeds 16 MiB" }
                                        output.write(buffer, 0, count)
                                    }
                                }
                            }
                        } catch (failure: Exception) {
                            directory.deleteRecursively()
                            throw failure
                        }
                        file.absolutePath
                    }
                }
                if (path == null) command("playlist_file_picked", "instance" to instance, "generation" to generation)
                else command("playlist_file_picked", "instance" to instance, "generation" to generation, "path" to path)
            } catch (failure: java.lang.Exception) {
                if (failure is CancellationException) throw failure
                PhoneRuntime.error.value = failure.localizedMessage ?: "Could not open playlist"
                command("playlist_file_picked", "instance" to instance, "generation" to generation)
            }
        }
    }
    val export = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream"), ::complete)
    val open = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument(), ::complete)
    var launched by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(generation, form.stringOrNull("asset")) {
        if (!launched && (!exporting || !form.isNull("asset"))) {
            launched = true
            if (exporting) export.launch(File(form.getString("text")).name) else open.launch(arrayOf("*/*"))
        }
    }
}

package org.presa.mobile

import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.grid.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.composed
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.key.*
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

internal fun JSONObject.stringOrNull(key: String) = if (isNull(key)) null else getString(key)
internal fun invoke(item: JSONObject) = command("invoke", "token" to item.getLong("token"))

internal fun Modifier.contextMenuKeys(
    enabled: Boolean = true,
    activate: () -> Unit,
    open: () -> Unit,
): Modifier = if (!enabled) this else composed {
    var focused by remember { mutableStateOf(false) }
    var enterDown by remember { mutableStateOf(false) }
    var longPress by remember { mutableStateOf(false) }
    Modifier.onFocusChanged {
        focused = it.isFocused
        if (!focused) enterDown = false
    }.onPreviewKeyEvent { event ->
        if (!focused) return@onPreviewKeyEvent false
        val key = event.nativeKeyEvent
        when {
            event.key == Key.Enter || event.key == Key.NumPadEnter -> {
                if (event.type == KeyEventType.KeyDown) {
                    if (key.repeatCount == 0) {
                        enterDown = true
                        longPress = false
                    } else if (enterDown && key.isLongPress) {
                        longPress = true
                    }
                }
                if (event.type == KeyEventType.KeyUp && enterDown) {
                    enterDown = false
                    if (!key.isCanceled) {
                        val held = key.eventTime - key.downTime >= android.view.ViewConfiguration.getLongPressTimeout()
                        if (longPress || held) open() else activate()
                    }
                }
                true
            }
            event.key == Key.Menu -> {
                if (event.type == KeyEventType.KeyUp) open()
                true
            }
            event.key == Key.F10 && event.isShiftPressed -> {
                if (event.type == KeyEventType.KeyDown && key.repeatCount == 0) open()
                true
            }
            else -> false
        }
    }
}

@Composable
internal fun ActionMenu(label: String, actions: List<JSONObject>, icon: Int, value: String? = null, modePicker: Boolean = false) {
    if (actions.isEmpty()) return
    var open by remember { mutableStateOf(false) }
    Box {
        IconButton({ open = true }, Modifier.semantics { if (value != null) stateDescription = value }) {
            if (modePicker && value != null && value != "Manual Queue") BadgedBox(badge = { Badge() }) { Glyph(icon, label) }
            else Glyph(icon, label)
        }
        DropdownMenu(open, { open = false }) {
            var previous: String? = null
            for (action in actions) {
                val group = if (modePicker) action.stringOrNull("group") else action.stringOrNull("menuGroup")
                if (group != null && previous != group) Text(group, Modifier.padding(horizontal = 12.dp, vertical = 4.dp), style = MaterialTheme.typography.labelMedium)
                previous = group
                val checked = action.optBoolean("checked") || action.optBoolean("active")
                val unavailable = action.stringOrNull("disabled")
                val description = unavailable ?: action.stringOrNull("description")
                DropdownMenuItem(
                    text = { Text(action.getString("label")) },
                    enabled = unavailable == null,
                    modifier = Modifier.semantics {
                        if (checked) selected = true
                        if (!description.isNullOrBlank()) stateDescription = description
                    },
                    trailingIcon = if (checked) ({ Glyph(R.drawable.check) }) else null,
                    onClick = { open = false; if (!modePicker || !action.optBoolean("active")) invoke(action) },
                )
            }
        }
    }
}

@Composable
internal fun CommandMenuItem(action: JSONObject, dismiss: () -> Unit) {
    DropdownMenuItem(text = { Text(action.getString("label")) }, enabled = action.isNull("disabled"),
        onClick = { dismiss(); invoke(action) })
}

@Composable
internal fun ColumnAction(action: JSONObject, alternatives: List<JSONObject> = action.optJSONArray("context").objects(), prominent: Boolean = false, caption: String? = null) {
    var menu by remember { mutableStateOf(false) }
    val icon = when (action.optString("symbol")) {
        "play.fill" -> R.drawable.play
        "text.line.first.and.arrowtriangle.forward" -> R.drawable.list_start
        "text.badge.plus" -> R.drawable.list_plus
        "dot.radiowaves.left.and.right" -> R.drawable.radio
        "safari" -> R.drawable.search
        "chevron.left" -> R.drawable.chevron_left
        "chevron.right" -> R.drawable.chevron_right
        "square.and.arrow.down", "arrow.down.circle" -> R.drawable.download
        "heart" -> R.drawable.heart
        "heart.fill" -> R.drawable.heart_filled
        "trash" -> R.drawable.trash
        else -> R.drawable.list_music
    }
    Box {
        val style = MaterialTheme.colorScheme
        val enabled = action.isNull("disabled")
        val label = action.getString("label")
        val mark = action.stringOrNull("mark")
        val shape = if (caption != null) androidx.compose.foundation.shape.CircleShape else androidx.compose.foundation.shape.RoundedCornerShape(12.dp)
        val frame = if (prominent) Modifier.heightIn(min = 44.dp).widthIn(min = if (caption != null) 112.dp else 52.dp)
            .background(if (enabled) style.primary else style.onSurface.copy(alpha = .12f), shape)
        else if (mark != null || action.isNull("symbol")) Modifier.sizeIn(minWidth = 48.dp, minHeight = 48.dp)
        else Modifier.size(48.dp)
        Box(frame.contextMenuKeys(enabled && alternatives.isNotEmpty(), activate = { invoke(action) }) { menu = true }.combinedClickable(enabled = enabled, role = Role.Button,
            onLongClick = if (alternatives.isEmpty()) null else ({ menu = true }), onClick = { invoke(action) }),
            contentAlignment = Alignment.Center) {
            CompositionLocalProvider(LocalContentColor provides when {
                !enabled -> style.onSurface.copy(alpha = .38f)
                prominent -> style.onPrimary
                else -> style.primary
            }) {
                if (mark != null || action.isNull("symbol")) Text(mark ?: label, Modifier.padding(horizontal = 8.dp).semantics { contentDescription = label })
                else if (caption != null) Row(Modifier.padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Glyph(icon, label)
                    Text(caption, fontWeight = FontWeight.SemiBold)
                } else Glyph(icon, label)
            }
        }
        DropdownMenu(menu, { menu = false }) {
            for (option in alternatives) CommandMenuItem(option) { menu = false }
        }
    }
}

@Composable
internal fun LibraryColumn(column: JSONObject, canReturn: Boolean, modifier: Modifier, back: () -> Unit, showsSelection: Boolean = false, tablet: Boolean = false) {
    val owner = column.getString("id")
    val rows = remember(column) { column.optJSONArray("rows").objects().associateBy { it.optInt("position", it.getInt("index")) } }
    val letters = remember(column) {
        column.optJSONArray("sections").objects()
            .filter { it.optString("label").isNotBlank() }
            .map { it.getString("label") to it.getInt("position") }
            .sortedBy { it.first }
    }
    val edits = column.optJSONArray("playlistEditControls").objects()
    var localSelection by rememberSaveable(owner) { mutableStateOf(false) }
    val editing = column.optBoolean("playlistEditing") || localSelection
    val ranges = if (editing) emptyList() else remember(column) { column.optJSONArray("gridRanges").objects().map { it.getInt("start") until it.getInt("end") } }
    val count = column.getInt("count")
    val album = column.optJSONObject("albumPage")
    val artist = column.optJSONObject("artistHeader")
    val header = album != null || artist != null
    val inputMode = LocalInputModeManager.current
    var lastFocusedRow by rememberSaveable(owner) { mutableStateOf<String?>(null) }
    var rowToRefocus by remember(owner) {
        mutableStateOf(lastFocusedRow.takeIf { inputMode.inputMode == InputMode.Keyboard })
    }
    val returnFocus = remember(owner) { FocusRequester() }
    val selected = column.optInt("selectedPosition").coerceIn(0, (count - 1).coerceAtLeast(0))
    val state = rememberLazyGridState(initialFirstVisibleItemIndex = selected + if (header && selected > 0) 1 else 0)
    val appliedFilter = column.optString("filter")
    var previousFilter by rememberSaveable(owner) { mutableStateOf(appliedFilter) }
    LaunchedEffect(owner, appliedFilter) {
        if (previousFilter != appliedFilter) {
            state.requestScrollToItem(0)
            previousFilter = appliedFilter
        }
    }
    val gridSize = column.optInt("artworkSize")
    val scope = rememberCoroutineScope()
    val filterActive = column.optBoolean("filterActive")
    var filtering by rememberSaveable(owner) { mutableStateOf(filterActive && album == null) }
    var query by rememberSaveable(owner) { mutableStateOf(appliedFilter) }
    LaunchedEffect(owner, filterActive) {
        if (filterActive && album == null && !filtering) {
            query = appliedFilter
            filtering = true
        }
    }
    val visibleRows by remember(state) {
        derivedStateOf(structuralEqualityPolicy()) {
            state.layoutInfo.visibleItemsInfo.mapNotNull { it.key as? Int }
        }
    }
    val currentRows by rememberUpdatedState(rows)
    LaunchedEffect(owner, state) {
        val loaded = mutableMapOf<String, String>()
        var requestedViewport: IntRange? = null
        snapshotFlow {
            val positions = visibleRows
            val projected = currentRows
            val missingViewport = if (positions.any { it !in projected }) positions.min()..positions.max() else null
            val artwork = buildMap {
                for (position in positions) {
                    val row = projected[position] ?: continue
                    val image = row.stringOrNull("artwork") ?: continue
                    put(row.getString("key"), image)
                }
            }
            missingViewport to artwork
        }.collect { (viewport, artwork) ->
            if (viewport != null && viewport != requestedViewport) {
                command("viewport", "owner" to owner, "start" to viewport.first, "end" to viewport.last + 1)
            }
            requestedViewport = viewport
            loaded.keys.retainAll(artwork.keys)
            val needed = artwork.filter { (key, id) -> loaded[key] != id }
            if (needed.isNotEmpty()) {
                command("artwork", "owner" to owner, "keys" to JSONArray(needed.keys.toList()))
                loaded.putAll(needed)
            }
        }
    }
    LaunchedEffect(owner, column.stringOrNull("albumArtworkKey")) {
        column.stringOrNull("albumArtworkKey")?.let { command("artwork", "owner" to owner, "keys" to JSONArray().put(it)) }
    }
    fun selectAll() {
        if (edits.isEmpty()) localSelection = true
        command("select_all", "owner" to owner)
    }
    Column(modifier.onPreviewKeyEvent {
        if (!filtering && it.type == KeyEventType.KeyDown && it.key == Key.A && (it.isCtrlPressed || it.isMetaPressed) &&
            rows.values.any { row -> row.canMark() }) { selectAll(); true } else false
    }) {
        val headerModifier = if (tablet) Modifier.background(columnHeaderColor()) else Modifier
        Row(headerModifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            LibraryBack(canReturn, back)
            Spacer(Modifier.weight(1f))
            if (!filtering) {
                val playback = column.optJSONArray("playback").objects()
                val actions = when {
                    editing -> emptyList()
                    album != null -> playback.drop(1)
                    else -> playback
                }
                for (action in actions) ColumnAction(action)
                if (!editing && album != null) {
                    column.optJSONObject("albumFavorite")?.let { ColumnAction(it) }
                    val remove = column.optJSONObject("removeAlbumDownload")
                    if (remove != null) {
                        ActionMenu("Album Downloaded", listOf(remove), icon = R.drawable.circle_check)
                    } else {
                        album.optJSONArray("actions").objects()
                            .firstOrNull { it.optString("symbol") == "arrow.down.circle" }
                            ?.let { ColumnAction(it) }
                    }
                }
                artist?.optJSONObject("mix")?.let { mix -> IconButton({ invoke(mix) }) { Glyph(R.drawable.radio, mix.getString("label")) } }
                if (localSelection) IconButton({
                    command("clear_selection", "owner" to owner)
                    localSelection = false
                }) { Glyph(R.drawable.check, "Done") }
                edits.firstOrNull()?.let { toggle -> IconButton({ invoke(toggle) }) { Glyph(if (editing) R.drawable.check else R.drawable.pencil, toggle.getString("label")) } }
                if (editing) {
                    val remove = edits.firstOrNull { it.optString("symbol") == "trash" }
                    if (edits.isNotEmpty()) IconButton({ remove?.let(::invoke) }, enabled = remove != null) { Glyph(R.drawable.trash, "Remove from Playlist") }
                    var menu by remember { mutableStateOf(false) }
                    Box {
                        IconButton({ menu = true }) { Glyph(R.drawable.ellipsis, "Selected Tracks") }
                        DropdownMenu(menu, { menu = false }) {
                            DropdownMenuItem(text = { Text("Select All") }, onClick = { menu = false; selectAll() })
                            for (action in edits.drop(1).filter { it !== remove }) DropdownMenuItem(text = { Text(action.getString("label")) },
                                enabled = action.isNull("disabled"), onClick = { menu = false; invoke(action) })
                        }
                    }
                }
                ActionMenu("View Options", column.optJSONArray("options").objects(), icon = R.drawable.sliders_horizontal)
            }
        }
        Row(headerModifier.fillMaxWidth().padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            if (filtering) {
                val focus = remember { FocusRequester() }
                val focusManager = LocalFocusManager.current
                LaunchedEffect(focus) { focus.requestFocus() }
                OutlinedTextField(query, {
                    query = it; command("filter", "owner" to owner, "query" to it)
                }, Modifier.weight(1f).focusRequester(focus), label = { Text("Filter " + column.getString("title")) },
                    singleLine = true, keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { focusManager.clearFocus() }))
                TextButton({ filtering = false; query = ""; command("filter", "owner" to owner, "query" to "") }) { Text("Done") }
            } else if (album == null) {
                LibraryColumnHeading(
                    column.stringOrNull("compactTitle") ?: column.getString("title"),
                    namedDestination = column.optBoolean("namedDestination") || artist != null,
                    artistHeading = artist != null,
                    modifier =
                    Modifier.weight(1f).clickable(onClickLabel = "Filter") {
                        query = appliedFilter
                        filtering = true
                    },
                )
            }
        }
        if (tablet) HorizontalDivider()
        if (column.optBoolean("descriptionPrompt")) DescriptionPrompt(owner)
        Row(Modifier.weight(1f).fillMaxWidth()) {
            BoxWithConstraints(Modifier.weight(1f)) {
                val portraitColumns = (maxWidth.value / 130).toInt().coerceAtLeast(2)
                val across = (maxWidth.value / (130 + 24 * gridSize)).toInt().coerceAtLeast(if (gridSize == 0) 2 else 1)
                val showArt = column.optBoolean("showsRowArtwork", true)
                val uniformTiles = ranges.size == 1 && ranges.first() == (0 until count)
                val gridColumns = if (ranges.isEmpty()) 1 else across
                LazyVerticalGrid(GridCells.Fixed(gridColumns), state = state,
                    contentPadding = PaddingValues(horizontal = if (uniformTiles && !header) 3.dp else 0.dp),
                    modifier = Modifier.fillMaxSize().batchGesture(owner, state, rows) { marks ->
                    if (edits.isEmpty()) localSelection = true
                    command("playlist_gesture", "owner" to owner, "marks" to marks)
                }) {
                    if (header) item(key = "header", span = { GridItemSpan(maxLineSpan) }) {
                        Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            if (album != null) AlbumHeader(column, album)
                            if (artist != null) ArtistHeader(artist)
                        }
                    }
                    items(count, key = { it }, span = if (uniformTiles || gridColumns == 1) null else { i ->
                        GridItemSpan(if (ranges.any { i in it }) 1 else maxLineSpan)
                    }) { i ->
                        val row = rows[i]
                        val tile = ranges.any { i in it }
                        if (row == null) Spacer(if (tile) Modifier.fillMaxWidth().aspectRatio(.8f) else Modifier.height(52.dp))
                        else {
                            val rowId = row.getString("id")
                            val focus = if (rowToRefocus == rowId && row.isNull("pending")) {
                                LaunchedEffect(rowId) {
                                    if (inputMode.inputMode == InputMode.Keyboard) returnFocus.requestFocus()
                                    rowToRefocus = null
                                }
                                Modifier.focusRequester(returnFocus)
                            } else Modifier
                            LibraryItem(owner, row, i, tile, showArt, album != null, artist != null, gridSize,
                                column.optBoolean("bandsRows", true), editing, showsSelection && i == selected, focus.onFocusChanged {
                                    if (it.isFocused) lastFocusedRow = rowId
                                }) {
                                if (edits.isEmpty()) localSelection = true
                                command("playlist_gesture", "owner" to owner, "marks" to JSONArray().put(row.mark(!row.optBoolean("batchSelected"))))
                            }
                        }
                    }
                    val similar = album?.optJSONArray("similar").objects()
                    val related = column.optJSONArray("artistRelated").objects() + album?.optJSONArray("related").objects()
                    if (similar.isNotEmpty() || related.isNotEmpty()) item(key = "recommendations", span = { GridItemSpan(maxLineSpan) }) {
                        Column {
                            Recommendations("Similar Albums", similar, across)
                            Recommendations("Similar Artists", related.distinctBy { it.optString("label") }, portraitColumns, portraits = true)
                        }
                    }
                }
            }
            if (letters.isNotEmpty()) {
                val headerOffset = if (header) 1 else 0
                AlphabetIndex(letters) { position -> scope.launch { state.scrollToItem(position + headerOffset) } }
            }
            ColumnScrubber(state)
        }
        column.stringOrNull("summary")?.let { summary ->
            Text(
                summary,
                Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer)
                    .padding(horizontal = 12.dp, vertical = 8.dp),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
            )
        }
    }
}

@Composable
private fun LibraryColumnHeading(title: String, namedDestination: Boolean, artistHeading: Boolean, modifier: Modifier) {
    val heading = title.replaceFirstChar { it.uppercase() }
    val typography = MaterialTheme.typography
    val normalStyle = if (!namedDestination || artistHeading) {
        typography.headlineLarge.copy(fontWeight = FontWeight.Bold)
    } else typography.titleMedium.copy(fontWeight = FontWeight.SemiBold)
    val compactStyle = typography.bodyMedium.copy(
        fontWeight = if (artistHeading) FontWeight.Bold else FontWeight.SemiBold,
    )
    val measurer = rememberTextMeasurer()
    val reduceMotion = rememberCoroutineScope().coroutineContext[MotionDurationScale]?.scaleFactor == 0f
    BoxWithConstraints(
        modifier.heightIn(min = 44.dp).padding(horizontal = 8.dp).semantics { heading() },
        contentAlignment = Alignment.CenterStart,
    ) {
        val fits = namedDestination && measurer.measure(heading, style = normalStyle, maxLines = 1,
            softWrap = false).size.width <= constraints.maxWidth
        val style = if (namedDestination && !fits) compactStyle else normalStyle
        val motion = if (reduceMotion || fits) Modifier else Modifier.basicMarquee(
            iterations = Int.MAX_VALUE, initialDelayMillis = 10_000, repeatDelayMillis = 10_000,
            velocity = 30.dp,
        )
        Text(heading, Modifier.fillMaxWidth().then(motion), style = style, maxLines = 1, softWrap = false,
            overflow = TextOverflow.MiddleEllipsis)
    }
}

@Composable
private fun DescriptionPrompt(owner: String) {
    var query by rememberSaveable(owner) { mutableStateOf("") }
    val focus = LocalFocusManager.current
    fun submit() {
        val term = query.trim()
        if (term.isEmpty()) return
        focus.clearFocus()
        command("describe", "query" to term)
    }
    Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically) {
        OutlinedTextField(query, { query = it }, Modifier.weight(1f), label = { Text("Describe Music") },
            singleLine = true, keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { submit() }))
        IconButton(onClick = ::submit, enabled = query.isNotBlank()) {
            Glyph(R.drawable.search, "Search description")
        }
    }
}

@Composable
internal fun MetadataRows(details: JSONObject) {
    val pairs = details.optJSONArray("rows") ?: JSONArray()
    val links = details.optJSONArray("links").objects()
    val values = (0 until pairs.length()).mapNotNull { pairs.optJSONArray(it)?.optString(1) }.toSet()
    for (i in 0 until pairs.length()) {
        val pair = pairs.optJSONArray(i) ?: continue
        Row(Modifier.fillMaxWidth().padding(vertical = 3.dp)) {
            Text(pair.optString(0), Modifier.weight(.35f), color = MaterialTheme.colorScheme.onSurfaceVariant)
            val value = pair.optString(1)
            val link = links.firstOrNull { it.optString("label") == value && (!it.has("section") || it.optString("section") == pair.optString(0)) }
            if (link == null) androidx.compose.foundation.text.selection.SelectionContainer(Modifier.weight(.65f)) { Text(value) }
            else Text(value, Modifier.weight(.65f).clickable(role = Role.Button) { invoke(link) }, color = MaterialTheme.colorScheme.primary)
        }
    }
    for (link in links.filter { it.getString("label") !in values }) {
        TextButton({ invoke(link) }) { Text(link.getString("label")) }
    }
}

@Composable
private fun LibraryItem(owner: String, row: JSONObject, index: Int, tile: Boolean, showArt: Boolean, albumPage: Boolean, artistPage: Boolean, size: Int, band: Boolean, editing: Boolean, pathSelected: Boolean, modifier: Modifier, beginSelection: () -> Unit) {
    var menu by remember(row.getString("key")) { mutableStateOf(false) }
    val context = row.optJSONArray("context").objects()
    val style = MaterialTheme.colorScheme
    val marked = row.optBoolean("batchSelected")
    val base = if (tile) Color.Transparent else libraryRowBackground(if (band) index else 0)
    val highlighted = (marked || pathSelected) && !editing
    val background = when {
        highlighted -> style.primary
        marked -> style.primary.copy(alpha = .18f).compositeOver(base)
        else -> base
    }
    val textColor = if (highlighted) style.onPrimary else style.onSurface
    val subtitleColor = if (highlighted) style.onPrimary else style.onSurfaceVariant
    val kind = row.optString("kind")
    val title = row.getString("title") + (if (kind == "album") row.stringOrNull("year")?.let { " ($it)" }.orEmpty() else "")
    val image = row.stringOrNull("artwork")
    val cancel = row.optJSONObject("cancel")
    fun activate() {
        if (editing && row.canMark()) command("playlist_mark", "owner" to owner, "key" to row.getString("key"),
            "index" to row.getInt("index"), "selected" to !marked)
        else if (!row.isNull("activation")) command("invoke", "token" to row.getLong("activation"))
        else command("select", "owner" to owner, "key" to row.getString("key"), "index" to row.getInt("index"))
    }
    val enabled = row.isNull("pending")
    val hasMenu = context.isNotEmpty() || row.canMark()
    val remove = context.firstOrNull { it.optString("kind") == "removeDescription" && it.isNull("disabled") }
    key(row.getString("id")) {
        SwipeRemoveRow(enabled = enabled && !tile && !editing && remove != null,
            label = remove?.optString("label").orEmpty(), remove = { remove?.let(::invoke) }) {
            Box(modifier.fillMaxWidth().background(background).semantics {
                if (row.canMark() || pathSelected) selected = marked || pathSelected
            }.contextMenuKeys(enabled && hasMenu, activate = ::activate) { menu = true }
                .combinedClickable(enabled = enabled,
                    onLongClick = if (hasMenu) ({ menu = true }) else null,
                    onClick = ::activate)) {
                val caption: @Composable () -> Unit = {
                    LibraryRowCaption(title,
                        row.stringOrNull("pending") ?: row.stringOrNull("subtitle")?.takeUnless { tile && artistPage },
                        tile, textColor, subtitleColor)
                }
                if (tile) Column(Modifier.fillMaxWidth().padding(5.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    if (showArt) Artwork(image, Modifier.fillMaxWidth().aspectRatio(1f))
                    caption()
                } else Row(Modifier.fillMaxWidth().heightIn(min = 44.dp).padding(horizontal = 16.dp, vertical = 6.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (editing && row.canMark()) Checkbox(marked, onCheckedChange = null)
                    CompositionLocalProvider(LocalContentColor provides subtitleColor) {
                        if (!albumPage) {
                            if (showArt && image != null) {
                                Artwork(image, Modifier.size((52 + 8 * size).dp))
                            } else {
                                val icon = when (kind) {
                                    "category" -> libraryIcon(title, null)
                                    "artist" -> R.drawable.user_round
                                    "track" -> R.drawable.music
                                    else -> R.drawable.folder
                                }
                                Glyph(icon)
                            }
                        }
                        Box(Modifier.weight(1f)) { caption() }
                        if (highlighted) Glyph(R.drawable.check)
                        when {
                            cancel != null -> TextButton({ invoke(cancel) }) { Text("Cancel") }
                            !row.isNull("disclosure") -> IconButton(
                                { command("invoke", "token" to row.getLong("disclosure")) },
                                modifier = Modifier.semantics { contentDescription = "Details" },
                            ) { Glyph(R.drawable.chevron_right) }
                            enabled -> Glyph(R.drawable.chevron_right, modifier = Modifier.size(14.dp))
                        }
                    }
                }
                DropdownMenu(menu, { menu = false }) {
                    if (!editing && row.canMark()) DropdownMenuItem(text = { Text("Select Items") },
                        onClick = { menu = false; beginSelection() })
                    for (action in context) CommandMenuItem(action) { menu = false }
                }
            }
        }
    }
}

@Composable
private fun AlphabetIndex(labels: List<Pair<String, Int>>, jump: (Int) -> Unit) {
    val latestJump by rememberUpdatedState(jump)
    var selected by remember(labels) { mutableIntStateOf(-1) }
    var choosing by remember(labels) { mutableStateOf(false) }
    var focused by remember { mutableStateOf(false) }
    val tint = MaterialTheme.colorScheme.primary
    fun select(index: Int, repeatJump: Boolean = false): Boolean {
        if (index !in labels.indices || (selected == index && !repeatJump)) return false
        selected = index
        latestJump(labels[index].second)
        return true
    }
    BoxWithConstraints(Modifier.width(24.dp).fillMaxHeight().semantics {
        contentDescription = "Alphabet jump"
        onClick("Choose letter") { choosing = true; true }
        if (selected >= 0) stateDescription = labels[selected].first
        if (labels.size > 1) {
            progressBarRangeInfo = ProgressBarRangeInfo(selected.coerceAtLeast(0).toFloat(), 0f..labels.lastIndex.toFloat(), labels.size - 2)
            setProgress { select(Math.round(it).coerceIn(labels.indices), repeatJump = true) }
        }
        customActions = listOf(CustomAccessibilityAction("Next letter") { select(selected + 1) },
            CustomAccessibilityAction("Previous letter") { select(if (selected < 0) labels.lastIndex else selected - 1) })
    }.onFocusChanged { focused = it.isFocused }.onKeyEvent {
        if (it.key in listOf(Key.Enter, Key.NumPadEnter, Key.Spacebar, Key.DirectionCenter)) {
            if (it.type == KeyEventType.KeyUp) choosing = true
            true
        } else if (it.type != KeyEventType.KeyDown) false else when (it.key) {
            Key.DirectionDown -> { select((selected + 1).coerceAtMost(labels.lastIndex)); true }
            Key.DirectionUp -> { select(if (selected < 0) labels.lastIndex else (selected - 1).coerceAtLeast(0)); true }
            else -> false
        }
    }.focusable().pointerInput(labels) {
        awaitEachGesture {
            val height = minOf(size.height.toFloat(), labels.size * 22.dp.toPx()).coerceAtLeast(1f)
            val top = (size.height - height) / 2
            fun at(y: Float) = (((y - top) / height) * labels.size).toInt().coerceIn(labels.indices)
            val down = awaitFirstDown()
            selected = -1
            select(at(down.position.y))
            down.consume()
            do {
                val point = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                if (point.pressed) select(at(point.position.y))
                point.consume()
            } while (point.pressed)
        }
    }, contentAlignment = Alignment.Center) {
        DropdownMenu(expanded = choosing, onDismissRequest = { choosing = false }) {
            labels.forEachIndexed { index, (label, _) ->
                DropdownMenuItem(text = { Text(label) }, onClick = {
                    choosing = false
                    select(index, repeatJump = true)
                })
            }
        }
        val outline = if (focused) Modifier.border(1.dp, tint, RoundedCornerShape(4.dp)) else Modifier
        Column(Modifier.height(minOf(maxHeight, (labels.size * 22).dp)).then(outline).clearAndSetSemantics {}) {
            labels.forEachIndexed { index, (label, _) ->
                Box(Modifier.weight(1f).fillMaxWidth().background(if (index == selected) tint.copy(alpha = .16f) else Color.Transparent),
                    contentAlignment = Alignment.Center) {
                    Text(label, style = MaterialTheme.typography.labelSmall, color = tint, maxLines = 1)
                }
            }
        }
    }
}

@Composable
internal fun LibraryRowCaption(title: String, subtitle: String?, tile: Boolean,
    textColor: androidx.compose.ui.graphics.Color, subtitleColor: androidx.compose.ui.graphics.Color,
    modifier: Modifier = Modifier) {
    Column(modifier) {
        Text(title, maxLines = if (tile) 3 else 2, overflow = TextOverflow.Ellipsis,
            style = if (tile) MaterialTheme.typography.bodyMedium else MaterialTheme.typography.bodyLarge,
            color = textColor)
        if (!subtitle.isNullOrBlank()) Text(subtitle, maxLines = 1, overflow = TextOverflow.Ellipsis,
            style = MaterialTheme.typography.bodySmall, color = subtitleColor)
    }
}

package org.presa.mobile

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedContentTransitionScope.SlideDirection
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.ui.Alignment
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.saveable.SaveableStateHolder
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.LayoutDirection
import org.json.JSONObject

private data class LibraryDestination(
    val model: JSONObject?,
    val column: JSONObject?,
    val showsDetail: Boolean,
    val detail: JSONObject?,
    val depth: Int,
    val parentDepth: Int,
) {
    val columnId = column?.getString("id") ?: "root"
    val key = if (showsDetail) "detail:$columnId:${detail?.stringOrNull("id")}" else columnId
    val root = model?.stringOrNull("libraryNavigationId")
}

@Composable
internal fun LibraryNavigation(
    model: JSONObject?,
    columns: List<JSONObject>,
    showsDetail: Boolean,
    detail: JSONObject?,
    parentDepth: Int,
    state: SaveableStateHolder,
    modifier: Modifier,
) {
    val destination = LibraryDestination(model, columns.lastOrNull(), showsDetail, detail,
        columns.size + if (showsDetail && parentDepth == columns.size) 1 else 0, parentDepth)
    val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
    AnimatedContent(
        targetState = destination,
        modifier = modifier.fillMaxSize().clipToBounds(),
        contentKey = { it.key },
        transitionSpec = {
            val from = initialState.depth
            val to = targetState.depth
            if (from == to || (from != 0 && to != 0 && initialState.root != targetState.root)) {
                EnterTransition.None togetherWith ExitTransition.None
            } else {
                val forward = to > from
                val direction = if (forward != rtl) SlideDirection.Left else SlideDirection.Right
                val duration = 230
                val enter = slideIntoContainer(direction, tween(duration)) { offset ->
                    if (forward) offset else offset / 4
                }
                val exit = slideOutOfContainer(direction, tween(duration)) { offset ->
                    if (forward) offset / 4 else offset
                }
                (enter togetherWith exit).apply { targetContentZIndex = if (forward) 1f else -1f }
            }
        },
        label = "Library navigation",
    ) { page ->
        val inactive = if (page.key != destination.key) {
            Modifier.clearAndSetSemantics {}
                .focusProperties { onEnter = { cancelFocusChange() } }
                .focusGroup()
                .pointerInput(Unit) {
                    awaitEachGesture {
                        do {
                            val event = awaitPointerEvent(PointerEventPass.Initial)
                            event.changes.forEach { it.consume() }
                        } while (event.changes.any { it.pressed })
                    }
                }
        } else Modifier
        val back = { popLibrary(page.parentDepth, page.model?.stringOrNull("navigationOwner")) }
        val canReturn = page.model?.optBoolean("canReturn") == true
        Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background).phoneCanvas().then(inactive)) {
            when {
                page.showsDetail -> TrackPage(page.detail, canReturn, Modifier.weight(1f), back)
                page.column == null -> {
                    LibraryHeader(page.model)
                    state.SaveableStateProvider("root") {
                        key(page.model?.optLong("viewResetGeneration") ?: 0L) {
                            LibraryRoot(page.model, Modifier.weight(1f))
                        }
                    }
                }
                else -> state.SaveableStateProvider(page.columnId) {
                    if (page.column.optBoolean("radio")) {
                        RadioColumn(page.column, requireNotNull(page.model), Modifier.weight(1f), back)
                    } else LibraryColumn(page.column, canReturn, Modifier.weight(1f), back)
                }
            }
        }
    }
}

/** The compact and wide shells render the same Rust-owned column chain. */
@Composable
internal fun TabletLibrary(model: JSONObject?, columns: List<JSONObject>, showsDetail: Boolean,
    detail: JSONObject?, parentDepth: Int, state: SaveableStateHolder, expanded: Boolean, player: JSONObject?, canPlay: Boolean, modifier: Modifier) {
    var libraryOpen by rememberSaveable { mutableStateOf(true) }
    val queueOpen = model?.stringOrNull("dockedQueue") in listOf("next", "history")
    val owner = model?.stringOrNull("navigationOwner")
    BoxWithConstraints(modifier.fillMaxSize()) {
        val dockWidth = (maxWidth * .21f).coerceIn(215.dp, 280.dp)
        Row(Modifier.fillMaxSize()) {
            Column(Modifier.width(if (libraryOpen) dockWidth else 48.dp)) {
                IconButton({ libraryOpen = !libraryOpen }, Modifier.semantics { selected = libraryOpen }) {
                    Glyph(if (libraryOpen) R.drawable.pane_sidebar_open else R.drawable.pane_sidebar_closed,
                        if (libraryOpen) "Hide Library" else "Show Library")
                }
                if (libraryOpen) Box(Modifier.background(columnHeaderColor())) { LibraryHeader(model) }
                HorizontalDivider()
                state.SaveableStateProvider("root") { LibraryRoot(model, Modifier.fillMaxSize(), collapsed = !libraryOpen) }
            }
            VerticalDivider()
            PlaybackWorkspace(expanded, player, canPlay, model, Modifier.weight(1f),
                open = { command("tab","tab" to "now_playing") }, close = { command("tab","tab" to "library") }) {
                BoxWithConstraints(Modifier.weight(1f).fillMaxSize()) {
                    val extraDetail = showsDetail && parentDepth == columns.size
                    val count = columns.size + if (extraDetail) 1 else 0
                    if (count == 0) {
                        PresaWordmark(Modifier.fillMaxSize().padding(16.dp))
                    } else {
                        val slots = (maxWidth / 300.dp).toInt().coerceIn(1, count)
                        val width = maxWidth / slots
                        val widths = remember { mutableStateMapOf<String, Dp>() }
                        val limit = maxWidth
                        val density = LocalDensity.current
                        val scroll = rememberLazyListState()
                        val ids = columns.map { it.getString("id") } + if (extraDetail) listOf("detail:" + detail?.stringOrNull("id")) else emptyList()
                        LaunchedEffect(ids, slots) { scroll.scrollToItem((count - slots).coerceAtLeast(0)) }
                        LazyRow(state = scroll, modifier = Modifier.fillMaxSize()) {
                            items(count, key = { ids[it] }) { index ->
                                val column = columns.getOrNull(index)
                                val back = { popLibrary(index, owner) }
                                val paneWidth = (widths[ids[index]] ?: width).coerceAtMost(limit)
                                Row(Modifier.width(paneWidth).fillMaxHeight()) {
                                    state.SaveableStateProvider(ids[index]) {
                                        val pane = Modifier.weight(1f).fillMaxHeight()
                                        when {
                                            showsDetail && index == count - 1 -> TrackPage(detail, model?.optBoolean("canReturn") == true, pane, back, tablet = true)
                                            column?.optBoolean("radio") == true && model != null -> RadioColumn(column, model, pane, back, tablet = true)
                                            column != null -> LibraryColumn(column, model?.optBoolean("canReturn") == true, pane, back, showsSelection = index < count - 1, tablet = true)
                                        }
                                    }
                                    if (index + 1 < count) {
                                        val next = ids[index + 1]
                                        Box(Modifier.width(20.dp).fillMaxHeight().draggable(
                                            rememberDraggableState { pixels ->
                                                val left = (widths[ids[index]] ?: width).coerceAtMost(limit)
                                                val right = (widths[next] ?: width).coerceAtMost(limit)
                                                val minimum = minOf(180.dp, width)
                                                val lower = maxOf(minimum - left, right - limit)
                                                val upper = minOf(right - minimum, limit - left)
                                                val delta = with(density) { pixels.toDp() }.coerceIn(lower, upper)
                                                widths[ids[index]] = left + delta
                                                widths[next] = right - delta
                                            }, Orientation.Horizontal
                                        ), contentAlignment = Alignment.CenterEnd) { VerticalDivider() }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Row(Modifier.width(if (queueOpen) dockWidth else 48.dp)) {
                if (queueOpen) PhoneQueue(model, Modifier.weight(1f), docked = true)
                Column(Modifier.width(48.dp).fillMaxHeight()) {
                    val history = model?.optString("dockedQueue") == "history"
                    for (showHistory in listOf(false, true)) {
                        val active = queueOpen && history == showHistory
                        IconButton({
                            if (active) command("dock_queue")
                            else command("dock_queue", "history" to showHistory)
                        }, Modifier.semantics { selected = active }) {
                            val icon = when {
                                showHistory && active -> R.drawable.pane_history_open
                                showHistory -> R.drawable.pane_history_closed
                                active -> R.drawable.pane_queue_open
                                else -> R.drawable.pane_queue_closed
                            }
                            Glyph(icon,
                                if (showHistory) "Listening History" else "Playing Next")
                        }
                    }
                    HorizontalDivider()
                    IconButton({ command("sheet","sheet" to "settings") }) { Glyph(R.drawable.settings, "Settings") }
                    IconButton({ command("sheet","sheet" to "search") }) { Glyph(R.drawable.search, "Search") }
                    IconButton({ command("sheet","sheet" to "palette") }) { Glyph(R.drawable.command, "Command Palette") }
                    IconButton({ command("sheet","sheet" to "library_picker") }) { Glyph(R.drawable.library_books, "Switch Library") }
                    ActionMenu("Radio", model?.optJSONArray("libraryStations").objects(), icon = R.drawable.radio)
                    Spacer(Modifier.weight(1f))
                    ActionMenu("Queue Type", model?.optJSONArray("queueModes").objects(), icon = R.drawable.list_music, value = model?.optString("queueMode"), modePicker = true)
                    val tools = model?.optJSONArray("tools").objects()
                    ActionMenu("Queue Tools", tools, icon = R.drawable.clipboard_pen_line)
                    if (queueOpen) {
                        val clear = tools.find { it.optString("controlId") == "queue-tool:ClearQueue" }
                        val enabled = if (history) model?.optJSONArray("history").objects().isNotEmpty() else clear != null && clear.isNull("disabled")
                        IconButton({ if (history) command("clear_history") else clear?.let(::invoke) }, enabled = enabled) {
                            Glyph(R.drawable.trash, if (history) "Clear History" else "Clear Queue")
                        }
                    }
                }
            }
        }
    }
}

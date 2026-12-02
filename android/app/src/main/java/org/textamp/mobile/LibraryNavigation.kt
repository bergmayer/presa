package org.textamp.mobile

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedContentTransitionScope.SlideDirection
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.runtime.saveable.SaveableStateHolder
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalLayoutDirection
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

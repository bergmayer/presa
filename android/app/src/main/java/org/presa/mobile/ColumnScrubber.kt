package org.presa.mobile

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.*
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.key.*
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

// A partially visible grid line contributes the same fraction of each tile in the line.
internal data class ScrollWindow(val start: Float, val visible: Float, val count: Int) {
    val extent get() = (count - visible).coerceAtLeast(0f)
    val fraction get() = if (extent > 0f) (start / extent).coerceIn(0f, 1f) else 0f
    val hasThumb get() = visible > 0f && count > visible * 1.5f
}

private fun LazyGridState.scrollWindow(): ScrollWindow {
    val layout = layoutInfo
    val first = layout.visibleItemsInfo.firstOrNull() ?: return ScrollWindow(0f, 0f, 0)
    var hidden = 0f
    var visible = 0f
    for (item in layout.visibleItemsInfo) {
        val height = item.size.height.coerceAtLeast(1)
        val top = item.offset.y
        val clipped = (layout.viewportStartOffset - top).coerceIn(0, height)
        hidden += clipped.toFloat() / height
        val bottom = minOf(top + height, layout.viewportEndOffset)
        visible += (bottom - top - clipped).coerceIn(0, height).toFloat() / height
    }
    return ScrollWindow(first.index + hidden, visible, layout.totalItemsCount)
}

@Composable
internal fun ColumnScrubber(state: LazyGridState) {
    val window by remember(state) { derivedStateOf { state.scrollWindow() } }
    val visible by remember(state) { derivedStateOf { window.hasThumb } }
    val lane = Modifier.fillMaxHeight().width(28.dp)
    if (!visible) {
        Spacer(lane)
        return
    }
    val tint = MaterialTheme.colorScheme.primary
    val scope = rememberCoroutineScope()
    var focused by remember { mutableStateOf(false) }
    var held by remember { mutableStateOf(false) }
    var drag by remember { mutableStateOf<Float?>(null) }
    fun seek(fraction: Float) {
        val info = state.layoutInfo
        val item = fraction.coerceIn(0f, 1f) * window.extent
        if (fraction >= 1f) {
            state.requestScrollToItem(info.totalItemsCount - 1, Int.MAX_VALUE / 4)
        } else {
            val top = item.toInt()
            val sample = info.visibleItemsInfo.firstOrNull { it.index == top } ?: info.visibleItemsInfo.firstOrNull()
            val line = sample?.let { row -> info.visibleItemsInfo.count { it.row == row.row } } ?: 1
            state.requestScrollToItem(top, (((item - top) / line) * (sample?.size?.height ?: 0)).roundToInt())
        }
    }
    fun page(direction: Int) {
        scope.launch { state.scrollBy(direction * state.layoutInfo.viewportSize.height.toFloat()) }
    }
    Canvas(lane.semantics {
        contentDescription = "Scroll position"
        progressBarRangeInfo = ProgressBarRangeInfo(window.fraction, 0f..1f)
        setProgress { seek(it); true }
        customActions = listOf(CustomAccessibilityAction("Page up") { page(-1); true },
            CustomAccessibilityAction("Page down") { page(1); true })
    }.onKeyEvent {
        if (it.type != KeyEventType.KeyDown) false else when (it.key) {
            Key.DirectionUp, Key.PageUp -> { page(-1); true }
            Key.DirectionDown, Key.PageDown -> { page(1); true }
            else -> false
        }
    }.onFocusChanged { focused = it.isFocused }.focusable().pointerInput(state) {
        awaitEachGesture {
            val down = awaitFirstDown()
            val length = (size.height * window.visible / window.count).coerceIn(minOf(36.dp.toPx(), size.height.toFloat()), size.height.toFloat())
            val travel = (size.height - length).coerceAtLeast(1f)
            val thumbTop = window.fraction * travel
            val grab = if (down.position.y in thumbTop..(thumbTop + length)) down.position.y - thumbTop else length / 2
            fun move(y: Float) {
                val position = ((y - grab) / travel).coerceIn(0f, 1f)
                if (drag != position) { drag = position; seek(position) }
            }
            val holdTimer = scope.launch { delay(250); held = true }
            try {
                if (down.position.y !in thumbTop..(thumbTop + length)) move(down.position.y)
                down.consume()
                do {
                    val touch = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                    if (touch.pressed && touch.position != touch.previousPosition) move(touch.position.y)
                    touch.consume()
                } while (touch.pressed)
            } finally { holdTimer.cancel(); held = false; drag = null }
        }
    }) {
        val height = (size.height * window.visible / window.count).coerceIn(minOf(36.dp.toPx(), size.height), size.height)
        val width = (if (held || focused) 12.dp else 6.dp).toPx()
        drawRoundRect(tint, Offset((size.width - width) / 2, (size.height - height) * (drag ?: window.fraction)),
            Size(width, height), CornerRadius(width / 2))
    }
}

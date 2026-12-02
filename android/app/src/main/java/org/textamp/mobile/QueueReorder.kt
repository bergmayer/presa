package org.textamp.mobile

import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlin.math.abs

@Composable
internal fun Modifier.queueReorder(state: LazyListState, keys: List<String>, enabled: Boolean,
    highlight: (Int) -> Unit, move: (Int, Int) -> Unit): Modifier {
    if (!enabled) return this
    val setDestination by rememberUpdatedState(highlight)
    val finish by rememberUpdatedState(move)
    val direction = androidx.compose.ui.platform.LocalLayoutDirection.current
    return pointerInput(state, keys, direction) {
        val edge = 44.dp.toPx()
        coroutineScope {
            val dragScope = this
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                val trailingDistance = if (direction == LayoutDirection.Rtl) down.position.x else size.width - down.position.x
                if (trailingDistance !in 8.dp.toPx()..52.dp.toPx()) return@awaitEachGesture
                val first = state.layoutInfo.visibleItemsInfo.firstOrNull {
                    down.position.y >= it.offset && down.position.y < it.offset + it.size
                } ?: return@awaitEachGesture
                var y = down.position.y
                do {
                    val pointer = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id && it.pressed } ?: return@awaitEachGesture
                    y = pointer.position.y
                    if (abs(y - down.position.y) > viewConfiguration.touchSlop) { pointer.consume(); break }
                } while (true)
                var target = first.index
                fun update() {
                    val row = state.layoutInfo.visibleItemsInfo.minByOrNull { abs(it.offset + it.size / 2f - y) }
                    if (row != null) target = row.index
                    setDestination(target)
                }
                update()
                val autoScroll = dragScope.launch {
                    var previous = withFrameNanos { it }
                    while (true) {
                        val now = withFrameNanos { it }
                        val seconds = (now - previous).coerceAtMost(50_000_000L) / 1_000_000_000f
                        previous = now
                        val height = state.layoutInfo.viewportSize.height
                        val speed = when {
                            y < edge -> ((y - edge) / edge).coerceAtLeast(-1f)
                            y > height - edge -> ((y - height + edge) / edge).coerceAtMost(1f)
                            else -> 0f
                        }
                        if (speed != 0f && state.scrollBy(speed * edge * 12 * seconds) != 0f) update()
                    }
                }
                try {
                    while (true) {
                        val pointer = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: break
                        y = pointer.position.y
                        update()
                        pointer.consume()
                        if (!pointer.pressed) { finish(first.index, target); break }
                    }
                } finally { autoScroll.cancel(); setDestination(-1) }
            }
        }
    }
}

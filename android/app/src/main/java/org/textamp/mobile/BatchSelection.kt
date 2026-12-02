package org.textamp.mobile

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import org.json.JSONArray
import org.json.JSONObject

internal fun JSONObject.canMark() = !isNull("batchSelected") && isNull("pending")
internal fun JSONObject.mark(selected: Boolean) = JSONObject().put("index", getInt("index"))
    .put("key", getString("key")).put("selected", selected)

@Composable
internal fun Modifier.batchGesture(owner: String, state: LazyGridState, rows: Map<Int, JSONObject>,
    submit: (JSONArray) -> Unit): Modifier {
    val currentRows by rememberUpdatedState(rows)
    val finish by rememberUpdatedState(submit)
    return pointerInput(owner, state) {
        fun position(point: Offset): Int? = state.layoutInfo.visibleItemsInfo.firstOrNull {
            point.x >= it.offset.x && point.x < it.offset.x + it.size.width &&
                point.y >= it.offset.y && point.y < it.offset.y + it.size.height
        }?.key as? Int
        awaitEachGesture {
            val first = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            val start = position(first.position) ?: return@awaitEachGesture
            val anchor = currentRows[start]?.takeIf { it.canMark() } ?: return@awaitEachGesture
            val selected = !anchor.optBoolean("batchSelected")
            do {
                val event = awaitPointerEvent(PointerEventPass.Initial)
                val lead = event.changes.firstOrNull { it.id == first.id && it.pressed } ?: return@awaitEachGesture
                if (event.changes.count { it.pressed } >= 2) {
                    event.changes.forEach { it.consume() }
                    break
                }
                if ((lead.position - first.position).getDistance() > viewConfiguration.touchSlop) return@awaitEachGesture
            } while (true)
            var end = start
            do {
                val event = awaitPointerEvent(PointerEventPass.Initial)
                event.changes.firstOrNull { it.id == first.id }?.let { position(it.position)?.let { row -> end = row } }
                event.changes.forEach { it.consume() }
            } while (event.changes.any { it.pressed })
            val marks = JSONArray()
            for (index in minOf(start,end)..maxOf(start,end)) currentRows[index]?.takeIf { it.canMark() }?.let { marks.put(it.mark(selected)) }
            if (marks.length() > 0) finish(marks)
        }
    }
}

package org.textamp.mobile

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.*
import kotlin.math.roundToInt

@Composable
internal fun SwipeRemoveRow(enabled: Boolean, label: String, remove: () -> Unit, content: @Composable () -> Unit) {
    if (!enabled) {
        content()
        return
    }
    val reveal = with(LocalDensity.current) { 80.dp.toPx() }
    var width by remember { mutableIntStateOf(0) }
    var open by remember { mutableStateOf(false) }
    var drag by remember { mutableStateOf<Float?>(null) }
    val settled by animateFloatAsState(if (open) reveal else 0f, label = "Swipe to remove")
    val distance = drag ?: settled
    val currentRemove by rememberUpdatedState(remove)
    val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
    Box(Modifier.fillMaxWidth().onSizeChanged { width = it.width }.clipToBounds()) {
        if (distance > 0f) Box(Modifier.matchParentSize(),
            contentAlignment = Alignment.CenterEnd) {
            Box(Modifier.width(with(LocalDensity.current) { distance.toDp() }).fillMaxHeight()
                .clipToBounds().background(MaterialTheme.colorScheme.error), contentAlignment = Alignment.CenterEnd) {
                Box(Modifier.width(80.dp).fillMaxHeight().clickable(role = Role.Button) { open = false; remove() },
                    contentAlignment = Alignment.Center) {
                    Icon(androidx.compose.ui.res.painterResource(R.drawable.trash), label, tint = MaterialTheme.colorScheme.onError)
                }
            }
        }
        Box(Modifier.offset { IntOffset(-distance.roundToInt(), 0) }.pointerInput(rtl, reveal) {
            val tracker = VelocityTracker()
            var travel = 0f
            detectHorizontalDragGestures(
                onDragStart = { tracker.resetTracking(); travel = 0f; drag = settled },
                onDragCancel = { drag = null },
                onDragEnd = {
                    val end = drag ?: settled
                    val velocity = tracker.calculateVelocity().x * (if (rtl) 1 else -1)
                    drag = null
                    if (end >= width * .75f && end > reveal) { open = false; currentRemove() }
                    else open = when {
                        velocity > reveal * 5 -> true
                        velocity < -reveal * 5 -> false
                        else -> end >= reveal / 2
                    }
                }
            ) { change, delta ->
                travel += delta
                tracker.addPosition(change.uptimeMillis, androidx.compose.ui.geometry.Offset(travel, 0f))
                change.consume()
                drag = ((drag ?: settled) + delta * (if (rtl) 1 else -1)).coerceIn(0f, width.toFloat())
            }
        }) { content() }
    }
}

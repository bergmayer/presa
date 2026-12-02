package org.textamp.mobile

import androidx.compose.animation.core.*
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.*
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.unit.toSize
import androidx.compose.foundation.focusGroup
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.nestedscroll.*
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import org.json.JSONObject

internal enum class TransportPart { Cover, Title, Artist, Play, Next, LowerControls }

internal typealias TransportPlacement = (TransportPart) -> Modifier
internal val LocalTransportPlacement = staticCompositionLocalOf<TransportPlacement> { { Modifier } }

private class TransportEndpoint(val layer: GraphicsLayer) {
    var frame by mutableStateOf(Rect.Zero)
}

private fun Modifier.measureFrame(update: (Rect) -> Unit) = onGloballyPositioned {
    update(Rect(it.positionInRoot(), it.size.toSize()))
}

@Composable
internal fun PlaybackWorkspace(expanded: Boolean, player: JSONObject?, canPlay: Boolean, model: JSONObject?,
    modifier: Modifier, open: () -> Unit, close: () -> Unit, browser: @Composable ColumnScope.() -> Unit) {
    val rim = if (LocalMetalTexture.current != null) {
        Modifier.padding(horizontal = 2.dp, vertical = 1.dp)
            .border(1.dp, MaterialTheme.colorScheme.outline)
    } else Modifier
    Column(modifier.fillMaxWidth().then(rim)) {
        PlaybackPresentation(expanded, player, canPlay, model, Modifier.weight(1f), open, close, browser)
        ActivityStatus(model)
    }
}

@Composable
private fun PlaybackPresentation(expanded: Boolean, player: JSONObject?, canPlay: Boolean, model: JSONObject?,
    modifier: Modifier, open: () -> Unit, close: () -> Unit, browser: @Composable ColumnScope.() -> Unit) {
    BoxWithConstraints(modifier.fillMaxWidth().clipToBounds()) {
        val reduceMotion = rememberCoroutineScope().coroutineContext[MotionDurationScale]?.scaleFactor == 0f
        val miniPlayerFocus = remember { FocusRequester() }
        val inputMode = LocalInputModeManager.current.inputMode
        var restoreMiniPlayerFocus by remember { mutableStateOf(false) }
        LaunchedEffect(expanded) {
            if (expanded) restoreMiniPlayerFocus = true
            else if (restoreMiniPlayerFocus) {
                restoreMiniPlayerFocus = false
                if (inputMode == InputMode.Keyboard) miniPlayerFocus.requestFocus()
            }
        }
        val density = LocalDensity.current
        val height = with(density) { maxHeight.toPx().coerceAtLeast(1f) }
        val threshold = with(density) { (if (expanded) 40.dp else 30.dp).toPx() }
        val speed = with(density) { 520.dp.toPx() }
        var travel by remember(expanded) { mutableFloatStateOf(0f) }
        var animated by remember { mutableFloatStateOf(if (expanded) 1f else 0f) }
        val scope = rememberCoroutineScope()
        var settling by remember { mutableStateOf<Job?>(null) }
        fun animateTo(opened: Boolean) {
            settling?.cancel()
            val end = if (opened) 1f else 0f
            if (animated != end) settling = scope.launch {
                val fullDuration = if (!opened || animated == 0f) 280 else 550
                val duration = (fullDuration * kotlin.math.abs(end - animated)).toInt().coerceAtLeast(120)
                animate(animated, end, animationSpec = tween(duration, easing = Easing { t -> t * t * (3 - 2 * t) })) { value, _ ->
                    animated = value
                }
            }
        }
        fun move(delta: Float) {
            settling?.cancel()
            val next = (travel + delta).coerceIn(if (expanded) 0f else -height, if (expanded) height else 0f)
            animated = (animated - (next - travel) / height).coerceIn(0f, 1f)
            travel = next
        }
        fun settle(velocity: Float) {
            when {
                expanded && travel > threshold && (travel > height * .35f || velocity > speed) -> close()
                !expanded && -travel > threshold -> open()
                else -> animateTo(expanded)
            }
            travel = 0f
        }
        val drag = Modifier.draggable(
            key(expanded, height) { rememberDraggableState { delta -> move(delta) } },
            Orientation.Vertical, onDragStopped = { settle(it) })
        val active by remember { derivedStateOf { animated > 0f } }
        val settled by remember { derivedStateOf { animated >= 1f } }
        var origin by remember { mutableStateOf(Offset.Zero) }
        var bar by remember { mutableStateOf(Rect.Zero) }
        val compact = remember { mutableStateMapOf<TransportPart, Rect>() }
        val endpoints = TransportPart.entries.associateWith {
            val layer = rememberGraphicsLayer()
            remember(layer) { TransportEndpoint(layer) }
        }
        val ready = bar != Rect.Zero && endpoints.getValue(TransportPart.Cover).frame != Rect.Zero &&
            endpoints.getValue(TransportPart.LowerControls).frame != Rect.Zero
        LaunchedEffect(expanded, expanded && ready) {
            if (!expanded || reduceMotion || ready) animateTo(expanded)
        }
        val miniPlacement: TransportPlacement = remember { { part ->
            Modifier.measureFrame { compact[part] = it }
        } }
        val fullPlacement: TransportPlacement = remember(reduceMotion) { { part ->
            val endpoint = endpoints.getValue(part)
            Modifier.measureFrame { endpoint.frame = it }.drawWithContent {
                if (reduceMotion || settled || (part != TransportPart.LowerControls && compact[part] == null)) drawContent()
                else endpoint.layer.record { this@drawWithContent.drawContent() }
            }
        } }
        Column(Modifier.fillMaxSize().onGloballyPositioned { origin = it.positionInRoot() }
            .focusProperties { onEnter = { if (expanded) cancelFocusChange() } }
            .focusGroup()
            .then(if (expanded) Modifier.clearAndSetSemantics {} else Modifier)) {
            browser()
            Box(if (!expanded) drag else Modifier) {
                CompositionLocalProvider(LocalTransportPlacement provides miniPlacement) {
                    MiniPlayer(player, canPlay, model?.stringOrNull("queueMode"),
                        Modifier.measureFrame { bar = it }.graphicsLayer {
                            alpha = if (!reduceMotion && animated > 0f && bar != Rect.Zero) 0f else 1f
                        }, Modifier.focusRequester(miniPlayerFocus), open)
                }
            }
        }
        if (expanded || active) {
            DisposableEffect(Unit) {
                onDispose { endpoints.values.forEach { it.frame = Rect.Zero } }
            }
            val minimizeFocus = remember { FocusRequester() }
            var minimizeFocused by remember { mutableStateOf(false) }
            LaunchedEffect(expanded, inputMode) {
                if (expanded && inputMode == InputMode.Keyboard) minimizeFocus.requestFocus()
            }
            val nested = remember(expanded, height, threshold, speed) {
                object : NestedScrollConnection {
                    override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
                        if (travel <= 0f || available.y >= 0f) return Offset.Zero
                        val used = available.y.coerceAtLeast(-travel)
                        move(used)
                        return Offset(0f, used)
                    }
                    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
                        if (!expanded || source != NestedScrollSource.UserInput || available.y <= 0f) return Offset.Zero
                        move(available.y)
                        return Offset(0f, available.y)
                    }
                    override suspend fun onPreFling(available: Velocity): Velocity {
                        if (travel <= 0f) return Velocity.Zero
                        settle(available.y)
                        return Velocity(0f, available.y)
                    }
                }
            }
            val backdrop = MaterialTheme.colorScheme.surfaceContainer
            val mask = remember { Path() }
            Surface(Modifier.fillMaxSize().graphicsLayer {
                alpha = if (reduceMotion || bar == Rect.Zero) animated else 1f
            }.drawWithContent {
                val p = animated
                if (reduceMotion || bar == Rect.Zero || p >= 1f) {
                    drawContent()
                } else {
                    val frame = lerp(bar.translate(-origin), Rect(Offset.Zero, size), p)
                    mask.reset()
                    mask.addRoundRect(RoundRect(frame, CornerRadius(22.dp.toPx() * (1f - p))))
                    clipPath(mask) {
                        this@drawWithContent.drawContent()
                        drawRect(backdrop, alpha = ((1f - p) * 4f).coerceIn(0f, 1f))
                        for ((part, endpoint) in endpoints) {
                            val end = endpoint.frame
                            if (end.isEmpty || endpoint.layer.size.width == 0) continue
                            val start = if (part == TransportPart.LowerControls)
                                end.translate(0f, (bar.bottom - end.top).coerceAtLeast(0f))
                            else compact[part] ?: continue
                            val rect = lerp(start, end, p).translate(-origin)
                            val scale = if (part == TransportPart.Cover) rect.width / end.width
                                else rect.height / end.height
                            withTransform({
                                translate(rect.center.x, rect.center.y)
                                scale(scale, scale, Offset.Zero)
                                translate(-end.width / 2, -end.height / 2)
                            }) { drawLayer(endpoint.layer) }
                        }
                    }
                }
            }) {
                Column(Modifier.phoneCanvas()
                    .windowInsetsPadding(WindowInsets.mandatorySystemGestures.only(WindowInsetsSides.Top))
                    .focusGroup(), horizontalAlignment = Alignment.CenterHorizontally) {
                    val minimizeOutline = if (minimizeFocused) MaterialTheme.colorScheme.primary else Color.Transparent
                    Box(Modifier.fillMaxWidth().height(24.dp).then(drag)
                        .border(1.dp, minimizeOutline, RoundedCornerShape(6.dp))
                        .focusRequester(minimizeFocus)
                        .onFocusChanged { minimizeFocused = it.isFocused }
                        .clickable(onClick = close)
                        .semantics { contentDescription = "Minimize Now Playing" }, contentAlignment = Alignment.Center) {
                        Spacer(Modifier.size(36.dp, 5.dp).background(MaterialTheme.colorScheme.onSurfaceVariant, RoundedCornerShape(3.dp)))
                    }
                    Text("Now Playing", Modifier.then(drag), style = MaterialTheme.typography.titleMedium)
                    CompositionLocalProvider(LocalTransportPlacement provides fullPlacement) {
                        NowPlaying(player, canPlay, model, Modifier.weight(1f).nestedScroll(nested))
                    }
                }
            }
        }
    }
}

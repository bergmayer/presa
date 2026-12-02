package org.textamp.mobile

import androidx.compose.animation.core.tween
import androidx.compose.foundation.border
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.input.key.*
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.json.JSONObject
import kotlin.math.roundToInt

@Composable
internal fun Lyrics(modifier: Modifier) {
    val lyrics = PhoneRuntime.lyrics.collectAsState().value
    if (lyrics == null) { Box(modifier, contentAlignment = Alignment.Center) { CircularProgressIndicator() }; return }

    val languages = lyrics.getJSONArray("languages")
    val language = lyrics.optInt("language")
    val follows = lyrics.optBoolean("follow")
    val synced = lyrics.optBoolean("synced")
    Column(modifier.fillMaxWidth()) {
        Column(Modifier.fillMaxWidth().padding(16.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            Text(lyrics.getString("title"), Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium,
                textAlign = TextAlign.Center)
            if (languages.length() > 1) {
                var choose by remember { mutableStateOf(false) }
                Box {
                    val currentLanguage = languages.getString(language)
                    TextButton({ choose = true }, Modifier.semantics {
                        contentDescription = "Language"
                        stateDescription = currentLanguage
                    }) { Text(currentLanguage) }
                    DropdownMenu(choose, { choose = false }) {
                        repeat(languages.length()) { index ->
                            DropdownMenuItem(text = { Text(languages.getString(index)) }, onClick = {
                                choose = false; command("lyrics_language", "index" to index)
                            })
                        }
                    }
                }
            }
            Row(Modifier.fillMaxWidth().toggleable(value = follows, enabled = synced, role = Role.Switch,
                onValueChange = { command("lyrics_follow") }).heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("Follow playback", Modifier.weight(1f))
                Switch(follows, onCheckedChange = null, enabled = synced)
            }
        }
        key(lyrics.getString("track"), language) { LyricLines(lyrics, follows, synced) }
    }
}

@Composable
@OptIn(androidx.compose.ui.ExperimentalComposeUiApi::class)
private fun LyricLines(lyrics: JSONObject, follows: Boolean, synced: Boolean) {
    val list = rememberLazyListState()
    val lines = lyrics.optJSONArray("lines").objects()
    val active = lyrics.optInt("active", -1)
    val message = lyrics.stringOrNull("message")
    val colors = MaterialTheme.colorScheme
    val headline = MaterialTheme.typography.headlineSmall
    val activeStyle = headline.copy(fontSize = headline.fontSize * 1.5f, lineHeight = headline.lineHeight * 1.5f)
    var viewport by remember { mutableIntStateOf(0) }
    var focused by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    val step = with(density) { 64.dp.toPx() }
    val verticalInset = if (synced) with(density) { (viewport / 2).toDp() } else 24.dp
    LazyColumn(state = list, modifier = Modifier.fillMaxSize()
        .border(1.dp, if (focused) colors.primary else Color.Transparent, MaterialTheme.shapes.small)
        .onFocusChanged { focused = it.isFocused }
        .onKeyEvent { event ->
            if (!focused || event.type != KeyEventType.KeyDown) return@onKeyEvent false
            val page = (viewport - step).coerceAtLeast(step)
            val distance = when (event.key) {
                Key.DirectionUp -> -step
                Key.DirectionDown -> step
                Key.PageUp -> -page
                Key.PageDown -> page
                else -> return@onKeyEvent false
            }
            val canScroll = if (distance < 0) list.canScrollBackward else list.canScrollForward
            if (canScroll) scope.launch { list.scrollBy(distance) }
            canScroll
        }.focusable(lines.isNotEmpty())
        .semantics { testTagsAsResourceId = true }.testTag("lyrics-scroll").onGloballyPositioned {
            viewport = it.boundsInWindow().height.roundToInt()
        }, contentPadding = PaddingValues(start = 8.dp, end = 8.dp, top = 8.dp, bottom = verticalInset),
        verticalArrangement = Arrangement.spacedBy(16.dp)) {
        if (message != null) item {
            Column {
                Text(message, color = colors.onSurfaceVariant)
                if (!lyrics.optBoolean("loading")) {
                    TextButton({ command("lyrics_retry") }) { Text("Reload Lyrics") }
                    TextButton({ command("lyrics_search") }) { Text("Search Lyrics on the Web") }
                }
            }
        }
        items(lines) { line ->
            val current = line.optBoolean("active")
            SelectionContainer {
                Text(buildAnnotatedString {
                    val spans = line.optJSONArray("spans").objects()
                    if (spans.isEmpty()) append(line.optString("value"))
                    for (span in spans) if (span.optBoolean("active")) {
                        withStyle(SpanStyle(color = colors.primary, fontWeight = FontWeight.Bold)) { append(span.getString("text")) }
                    } else append(span.getString("text"))
                }, modifier = Modifier.fillMaxWidth().then(if (current) Modifier.testTag("lyrics-active-line").semantics { stateDescription = "Current line" } else Modifier),
                    color = if (current) lerp(colors.onSurface, colors.primary, .4f) else colors.onSurface,
                    style = if (current) activeStyle else MaterialTheme.typography.titleLarge,
                    fontWeight = if (current) FontWeight.SemiBold else FontWeight.Normal)
            }
        }
    }
    LaunchedEffect(follows, active, viewport, message) {
        if (viewport <= 0 || !follows || active !in lines.indices) return@LaunchedEffect
        val index = active + if (message == null) 0 else 1
        if (list.layoutInfo.visibleItemsInfo.none { it.index == index }) list.scrollToItem(index)
        val layout = list.layoutInfo
        val row = layout.visibleItemsInfo.firstOrNull { it.index == index } ?: return@LaunchedEffect
        val centerOffset = row.offset + row.size / 2f - layout.viewportStartOffset - viewport / 2f
        list.animateScrollBy(centerOffset, tween(durationMillis = 220))
    }
}

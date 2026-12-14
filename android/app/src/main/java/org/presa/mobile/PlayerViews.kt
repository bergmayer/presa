package org.presa.mobile

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.key.*
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import org.json.JSONObject

@Composable
private fun TransportButton(operation: String, resource: Int, label: String, enabled: Boolean, placement: Modifier = Modifier,
    size: Dp = 48.dp, glyphSize: Dp = 22.dp) {
    IconButton(onClick = { command("transport", "operation" to operation) }, enabled = enabled,
        modifier = Modifier.size(size).semantics { contentDescription = label }) {
        Glyph(resource, modifier = Modifier.size(glyphSize).then(placement))
    }
}

@Composable
internal fun MiniPlayer(
    player: JSONObject?, canPlay: Boolean, queueMode: String?, surface: Modifier,
    titleFocus: Modifier, open: () -> Unit,
) {
    val playing = player?.optBoolean("playing") == true
    Surface(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp).then(surface),
        shape = RoundedCornerShape(22.dp), color = MaterialTheme.colorScheme.surfaceContainer,
        border = BorderStroke(0.5.dp, MaterialTheme.colorScheme.outline.copy(alpha = .3f))) {
        Row(Modifier.phoneCanvas().padding(horizontal = 12.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(Modifier.weight(1f).then(titleFocus).clickable(onClickLabel = "Now Playing", onClick = open),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Artwork(player?.stringOrNull("artwork"), Modifier.size(40.dp).then(LocalTransportPlacement.current(TransportPart.Cover)))
                Column {
                    Text(player?.optString("title") ?: "Nothing playing", LocalTransportPlacement.current(TransportPart.Title),
                        style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Bold, maxLines = 1,
                        overflow = TextOverflow.Ellipsis)
                    val artist = player?.optString("artist").orEmpty()
                    if (artist.isNotBlank()) Text(artist, LocalTransportPlacement.current(TransportPart.Artist),
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1, overflow = TextOverflow.Ellipsis)
                    PlaybackMode(player, queueMode)
                }
            }
            TransportButton("play_pause", if (playing) R.drawable.pause else R.drawable.play,
                if (playing) "Pause" else "Play", canPlay, LocalTransportPlacement.current(TransportPart.Play), size = 44.dp, glyphSize = 20.dp)
            TransportButton("next", R.drawable.skip_forward, "Next Track", canPlay,
                LocalTransportPlacement.current(TransportPart.Next), size = 44.dp, glyphSize = 20.dp)
        }
    }
}

@Composable
private fun PlaybackMode(player: JSONObject?, queueMode: String?) {
    if (player?.optBoolean("autoMix") == true) PlaybackModeLabel(R.drawable.link, "Auto-Mix")
    if (queueMode != null && queueMode != "Manual Queue") PlaybackModeLabel(R.drawable.radio, queueMode)
}

@Composable
private fun PlaybackModeLabel(icon: Int, label: String) {
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        CompositionLocalProvider(LocalContentColor provides muted) { Glyph(icon, modifier = Modifier.size(12.dp)) }
        Text(label, color = muted, style = MaterialTheme.typography.labelSmall, maxLines = 1,
            overflow = TextOverflow.Ellipsis)
    }
}

private fun timeLabel(ms: Long): String {
    val seconds = ms.coerceAtLeast(0) / 1000
    return if (seconds >= 3600) "%d:%02d:%02d".format(seconds / 3600, seconds / 60 % 60, seconds % 60)
        else "%d:%02d".format(seconds / 60, seconds % 60)
}

@Composable
internal fun NowPlaying(player: JSONObject?, canPlay: Boolean, model: JSONObject?, modifier: Modifier) {
    var showVisualizer by rememberSaveable { mutableStateOf(false) }
    if (showVisualizer) Visualizer { showVisualizer = false }
    val scroll = rememberScrollState()
    Column(modifier) {
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
            val largeText = LocalDensity.current.fontScale >= 1.5f
            val wide = !largeText && maxWidth - 48.dp >= 500.dp && maxWidth > maxHeight * 1.3f
            val viewportHeight = maxHeight
            Column(Modifier.fillMaxWidth().verticalScroll(scroll), horizontalAlignment = Alignment.CenterHorizontally) {
                Layout(content = {
                    Artwork(player?.stringOrNull("artwork"), LocalTransportPlacement.current(TransportPart.Cover).clip(RoundedCornerShape(14.dp))
                        .semantics { contentDescription = "Album artwork" })
                    PlayerControls(player, canPlay, model, largeText, wide, Modifier.fillMaxWidth()) { showVisualizer = true }
                }, modifier = Modifier.widthIn(max = if (wide) 1200.dp else 720.dp).fillMaxWidth()
                    .heightIn(min = viewportHeight).padding(horizontal = 16.dp, vertical = 8.dp)) { items, constraints ->
                    val width = constraints.maxWidth
                    val height = (viewportHeight - 16.dp).roundToPx().coerceAtLeast(0)
                    val gap = (if (wide) 32.dp else 12.dp).roundToPx()
                    val wideSide = minOf(height, (width * .52f).toInt(), (width - gap - 264.dp.roundToPx()).coerceAtLeast(0))
                    val controls = items[1].measure(Constraints.fixedWidth(if (wide) width - wideSide - gap else width))
                    val side = if (wide) wideSide else minOf(width, maxOf((height * .48f).toInt(), height - controls.height - gap))
                    val cover = items[0].measure(Constraints.fixed(side, side))
                    val sectionHeight = if (wide) maxOf(side, controls.height) else side + gap + controls.height
                    layout(width, maxOf(constraints.minHeight, sectionHeight)) {
                        cover.placeRelative(if (wide) 0 else (width - side) / 2, 0)
                        controls.placeRelative(if (wide) side + gap else 0, if (wide) 0 else side + gap)
                    }
                }

            }
        }

    }
}

@Composable
private fun PlayerControls(player: JSONObject?, canPlay: Boolean, model: JSONObject?, largeText: Boolean, wide: Boolean, modifier: Modifier, openVisualizer: () -> Unit) {
    val playing = player?.optBoolean("playing") == true
    val gap = if (wide) 4.dp else 12.dp
    Column(modifier, horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(gap)) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Text(player?.optString("title") ?: "Nothing playing",
                Modifier.clickable(enabled = player?.isNull("key") == false) { command("metadata", "target" to "track") }
                    .heightIn(min = 44.dp).wrapContentHeight(Alignment.CenterVertically)
                    .then(LocalTransportPlacement.current(TransportPart.Title)), textAlign = TextAlign.Center, fontWeight = FontWeight.Bold,
                style = MaterialTheme.typography.headlineSmall)
            val links = listOf("artist", "album").filter { !player?.stringOrNull(it).isNullOrBlank() }
            if (links.isNotEmpty()) {
                val link: @Composable (String, Modifier) -> Unit = { field, placement ->
                    TextButton({ command("metadata", "target" to field) }, modifier = placement, colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.onSurfaceVariant), contentPadding = PaddingValues(horizontal = 4.dp)) {
                        Text(player!!.getString(field), if (field == "artist") LocalTransportPlacement.current(TransportPart.Artist) else Modifier, maxLines = if (largeText) Int.MAX_VALUE else 1, overflow = TextOverflow.Ellipsis)
                    }
                }
                if (largeText) Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    links.forEach { link(it, Modifier) }
                } else Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
                    links.forEachIndexed { index, field ->
                        if (index > 0) Text("·", Modifier.clearAndSetSemantics {})
                        link(field, Modifier.weight(1f, fill = false))
                    }
                }
            }
            player?.stringOrNull("albumArtist")?.let { Text("Album Artist: $it", style = MaterialTheme.typography.bodySmall) }
        }
        BoxWithConstraints(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
            val gap = ((maxWidth - 168.dp) / 2).coerceIn(0.dp, 48.dp)
            Row(horizontalArrangement = Arrangement.spacedBy(gap), verticalAlignment = Alignment.CenterVertically) {
                TransportButton("previous", R.drawable.skip_back, "Previous Track", canPlay, size = if (wide) 48.dp else 52.dp, glyphSize = 28.dp)
                TransportButton("play_pause", if (playing) R.drawable.pause else R.drawable.play,
                    if (playing) "Pause" else "Play", canPlay, LocalTransportPlacement.current(TransportPart.Play), size = if (wide) 48.dp else 64.dp, glyphSize = 42.dp)
                TransportButton("next", R.drawable.skip_forward, "Next Track", canPlay,
                    LocalTransportPlacement.current(TransportPart.Next), size = if (wide) 48.dp else 52.dp, glyphSize = 28.dp)
            }
        }
        Column(Modifier.fillMaxWidth().then(LocalTransportPlacement.current(TransportPart.LowerControls)),
            horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(gap)) {
            PlaybackMode(player, model?.stringOrNull("queueMode"))
            PlaybackPosition(player, wide)
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), verticalAlignment = Alignment.CenterVertically) {
                val currentTrack = player?.isNull("key") == false
                IconButton({ command("sheet", "sheet" to "lyrics") }, enabled = player?.optBoolean("lyricsAvailable", currentTrack) == true) { Glyph(R.drawable.lyrics, "Lyrics") }
                val favorite = player?.takeUnless { it.isNull("favorite") }?.optBoolean("favorite")
                IconButton({
                    if (favorite != null) {
                        command("favorite_playing", "media_id" to player.getLong("mediaId"), "starred" to !favorite)
                    }
                }, enabled = favorite != null && player?.optBoolean("favoriteBusy") != true) {
                    Glyph(if (favorite == true) R.drawable.heart_filled else R.drawable.heart,
                        if (favorite == true) "Unfavorite Track" else "Favorite Track")
                }
                IconButton(openVisualizer, enabled = currentTrack) { Glyph(R.drawable.visualizer, "Visualizer") }
                IconButton({ command("sheet", "sheet" to "track_info") }, enabled = currentTrack) { Glyph(R.drawable.info, "Track Info") }
                IconButton({ command("sheet", "sheet" to "related") }, enabled = currentTrack) { Glyph(R.drawable.similar_tracks, "Similar Tracks") }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PlaybackPosition(player: JSONObject?, wide: Boolean) {
    val position by PhoneRuntime.position.collectAsState()
    val duration = player?.optLong("duration") ?: 0L
    val mediaId = player?.optLong("mediaId")
    var scrub by remember(mediaId) { mutableStateOf<Float?>(null) }
    val fraction = scrub ?: (position.toFloat() / duration.coerceAtLeast(1)).coerceIn(0f, 1f)
    val waveform = player?.optJSONArray("waveform")
    val amplitudes = remember(waveform) {
        if (waveform == null) FloatArray(0) else FloatArray(waveform.length()) { index ->
            waveform.optDouble(index, 0.0).toFloat().coerceIn(0f, 1f)
        }
    }
    val canSeek = player?.isNull("key") == false && duration > 0
    val elapsed = (duration * fraction).toLong()
    var seekFocused by remember { mutableStateOf(false) }
    fun seek(milliseconds: Long) {
        if (mediaId != null) command("seek", "media_id" to mediaId, "milliseconds" to milliseconds.coerceIn(0, duration))
    }
    val tint = MaterialTheme.colorScheme.primary
    val muted = MaterialTheme.colorScheme.outline
    val thumbSize = 12.dp
    val sliderColors = if (amplitudes.isEmpty()) SliderDefaults.colors()
        else SliderDefaults.colors(
            activeTrackColor = Color.Transparent,
            inactiveTrackColor = Color.Transparent,
            disabledActiveTrackColor = Color.Transparent,
            disabledInactiveTrackColor = Color.Transparent,
        )
    Column {
        Box(
            Modifier.fillMaxWidth().height(if (wide) 48.dp else 64.dp)
                .border(1.dp, if (seekFocused) tint else Color.Transparent, RoundedCornerShape(6.dp))
                .onFocusChanged { seekFocused = it.isFocused }
                .onKeyEvent { event ->
                    val delta = when (event.key) {
                        Key.DirectionLeft -> -5_000L
                        Key.DirectionRight -> 5_000L
                        else -> return@onKeyEvent false
                    }
                    if (event.type == KeyEventType.KeyUp) seek(position + delta)
                    true
                }.focusable(canSeek),
            contentAlignment = Alignment.Center,
        ) {
            if (amplitudes.isNotEmpty()) Canvas(Modifier.fillMaxSize()) {
                val inset = thumbSize.toPx() / 2
                val width = (size.width - inset * 2).coerceAtLeast(0f) / amplitudes.size
                for (i in amplitudes.indices) {
                    val amplitude = (amplitudes[i] * size.height).coerceAtLeast(1f) / 2
                    val bin = i + .5f
                    val offset = inset + width * bin
                    val x = if (layoutDirection == LayoutDirection.Rtl) size.width - offset else offset
                    drawLine(if (bin <= amplitudes.size * fraction) tint else muted,
                        Offset(x, center.y - amplitude), Offset(x, center.y + amplitude),
                        (width - 1f).coerceAtLeast(1f))
                }
            }
            Slider(fraction, { next ->
                scrub = next
                seek((next.toDouble() * duration).toLong())
            }, enabled = canSeek,
                colors = sliderColors,
                thumb = { Box(Modifier.size(thumbSize).background(if (canSeek) tint else muted, CircleShape)) },
                modifier = Modifier.fillMaxSize().focusProperties { canFocus = false }.semantics {
                    contentDescription = "Waveform Position"
                    stateDescription = player?.stringOrNull("waveformMessage") ?: timeLabel(elapsed)
                    if (canSeek) customActions = listOf(
                        CustomAccessibilityAction("Back five seconds") { seek(position - 5_000); true },
                        CustomAccessibilityAction("Forward five seconds") { seek(position + 5_000); true },
                    )
                },
                onValueChangeFinished = {
                    scrub = null
                })
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text(timeLabel(elapsed), style = MaterialTheme.typography.labelSmall)
            Text("−" + timeLabel((duration * (1 - fraction)).toLong()), style = MaterialTheme.typography.labelSmall)
        }
    }
}

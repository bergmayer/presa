package org.presa.mobile

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import org.json.JSONObject

@Composable
internal fun ArtistSearch(action: JSONObject, showLabel: Boolean = false) {
    val label = action.getString("label")
    val icon = if (action.optString("mark") == "DuckDuckGo") R.drawable.duckduckgo else R.drawable.google
    val image: @Composable () -> Unit = {
        Image(androidx.compose.ui.res.painterResource(icon), if (showLabel) null else label, Modifier.size(24.dp))
    }
    if (showLabel) TextButton({ invoke(action) }) {
        image()
        Spacer(Modifier.width(8.dp))
        Text(label)
    } else IconButton({ invoke(action) }) { image() }
}

@Composable
internal fun ArtistHeader(info: JSONObject) {
    Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(14.dp)) {
        Artwork(info.stringOrNull("artwork"), Modifier.widthIn(max = 220.dp).fillMaxWidth().aspectRatio(1f).clip(CircleShape))
        val search = info.optJSONObject("search")
        if (search != null) ArtistSearch(search, showLabel = true)
        else {
            Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.End) {
                Text(info.optString("text"), Modifier.fillMaxWidth(), maxLines = 3, overflow = TextOverflow.Ellipsis)
                info.optJSONObject("reader")?.let { reader ->
                    TextButton({ invoke(reader) }, Modifier.semantics { contentDescription = reader.getString("label") }) {
                        Text(if (info.optBoolean("loading")) "Artist Biography" else "…more")
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun AlbumHeader(column: JSONObject, detail: JSONObject) {
    val playback = column.optJSONArray("playback").objects()
    var notes by rememberSaveable(detail.getString("id")) { mutableStateOf(false) }
    val review = detail.optJSONArray("review").objects()
    val source = detail.stringOrNull("albumURL")
    val metadata = detail.optJSONArray("rows")
    val summary = listOf("Genres", "Year").mapNotNull { name ->
        (0 until (metadata?.length() ?: 0)).mapNotNull { metadata?.optJSONArray(it) }.firstOrNull { it.optString(0) == name }?.optString(1)
    }.joinToString(" · ")
    Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Artwork(column.stringOrNull("albumDetailsArtwork") ?: detail.stringOrNull("artwork"),
            Modifier.widthIn(max = 340.dp).fillMaxWidth().aspectRatio(1f).semantics { contentDescription = "Album artwork" })
        Text(detail.getString("title"), style = MaterialTheme.typography.titleLarge, fontWeight = androidx.compose.ui.text.font.FontWeight.Bold, textAlign = TextAlign.Center)
        val artist = detail.optJSONObject("albumArtist")
        if (artist != null) Text(artist.getString("label"), Modifier.clickable(role = Role.Button) { invoke(artist) }, style = MaterialTheme.typography.titleMedium)
        else detail.stringOrNull("subtitle")?.takeIf(String::isNotBlank)?.let { Text(it) }
        if (summary.isNotEmpty()) Text(summary, style = MaterialTheme.typography.bodySmall)
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            val bio = detail.optJSONObject("artistBio")
            if (bio != null && !bio.isNull("mark")) ArtistSearch(bio)
            else if (bio != null) IconButton({ invoke(bio) }, Modifier.size(52.dp)) { Glyph(R.drawable.user_round, bio.getString("label"), Modifier.size(28.dp)) }
            else Spacer(Modifier.width(52.dp))
            playback.firstOrNull()?.let { play ->
                ColumnAction(play, alternatives = playback.flatMap { listOf(it) + it.optJSONArray("context").objects() },
                    prominent = true, caption = "Play")
            }
            if (review.isNotEmpty() || source != null) IconButton({ notes = true }, Modifier.size(52.dp)) { Glyph(R.drawable.optical_disc, "Album Info", Modifier.size(28.dp)) }
            else Spacer(Modifier.width(52.dp))
        }
    }
    if (notes) ModalBottomSheet({ notes = false }, sheetState = rememberModalBottomSheetState()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("Album Info", Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.titleMedium)
            TextButton({ notes = false }) { Text("Done") }
        }
        Column(Modifier.fillMaxWidth().fillMaxHeight(.9f).verticalScroll(rememberScrollState()).padding(20.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
            Text(detail.getString("title"), style = MaterialTheme.typography.headlineSmall)
            SelectionContainer {
                Text(buildAnnotatedString {
                    for (passage in review) withStyle(SpanStyle(fontStyle = if (passage.optBoolean("italic")) FontStyle.Italic else FontStyle.Normal)) {
                        append(passage.optString("text"))
                    }
                })
            }
            val opener = LocalUriHandler.current
            if (source != null) TextButton({ runCatching { opener.openUri(source) }.onFailure { PhoneRuntime.error.value = "Could not open the browser." } }) {
                Text(android.net.Uri.parse(source).host ?: source)
            }
        }
    }
}

@Composable
internal fun Recommendations(title: String, entries: List<JSONObject>, across: Int, portraits: Boolean = false) {
    if (entries.isEmpty()) return
    Column(Modifier.fillMaxWidth().padding(8.dp)) {
        Text(title, Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium)
        for (group in entries.chunked(across)) Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalAlignment = Alignment.Top
        ) {
            for (entry in group) Column(Modifier.weight(1f).clickable { invoke(entry) }.padding(vertical = 6.dp),
                horizontalAlignment = if (portraits) Alignment.CenterHorizontally else Alignment.Start,
                verticalArrangement = Arrangement.spacedBy(5.dp)) {
                Artwork(entry.stringOrNull("artwork"), Modifier.fillMaxWidth().aspectRatio(1f).then(if (portraits) Modifier.clip(CircleShape) else Modifier))
                Text(entry.stringOrNull("subtitle") ?: entry.getString("label"), maxLines = 2, overflow = TextOverflow.Ellipsis,
                    textAlign = if (portraits) TextAlign.Center else TextAlign.Start, style = MaterialTheme.typography.bodyMedium)
                entry.stringOrNull("description")?.let { Text(it, style = MaterialTheme.typography.bodySmall, maxLines = 1) }
            }
            repeat(across - group.size) { Spacer(Modifier.weight(1f)) }
        }
    }
}

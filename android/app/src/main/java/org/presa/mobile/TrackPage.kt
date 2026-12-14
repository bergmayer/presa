package org.presa.mobile

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import org.json.JSONObject

@Composable
internal fun TrackPage(detail: JSONObject?, canReturn: Boolean, modifier: Modifier, back: () -> Unit, tablet: Boolean = false) {
    Column(modifier) {
        val header = if (tablet) Modifier.fillMaxWidth().background(columnHeaderColor()) else Modifier
        Box(header.padding(horizontal = 8.dp)) { LibraryBack(canReturn, back) }
        Text("Details", header.padding(horizontal = 16.dp, vertical = 6.dp).semantics { heading() }, style = MaterialTheme.typography.titleMedium)
        if (detail == null) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
            return
        }
        key(detail.getString("id")) {
            LazyColumn(contentPadding = PaddingValues(20.dp)) {
                detail.stringOrNull("artwork")?.let { id -> item {
                    Box(Modifier.fillMaxWidth().padding(bottom = 20.dp), contentAlignment = Alignment.Center) {
                        Artwork(id, Modifier.widthIn(max = 340.dp).fillMaxWidth().aspectRatio(1f))
                    }
                } }
                item {
                    SelectionContainer { Text(detail.getString("title"), style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold) }
                    if (detail.optString("kind") == "album") {
                        val artist = detail.optJSONObject("albumArtist")
                        if (artist != null) TextButton({ invoke(artist) }) { Text(artist.getString("label")) }
                        else detail.stringOrNull("subtitle")?.takeIf(String::isNotBlank)?.let { Text(it) }
                    }
                }
                item { DetailActions(detail) }
                item { TrackMetadataContent(detail, Modifier.padding(top = 12.dp)) }
            }
        }
    }
}

@Composable
internal fun TrackMetadataContent(detail: JSONObject, modifier: Modifier = Modifier) {
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        Column { MetadataRows(detail) }
        detail.stringOrNull("text")?.takeIf(String::isNotBlank)?.let {
            SelectionContainer { Text(it) }
        }
        if (detail.optBoolean("loading")) CircularProgressIndicator()
        detail.stringOrNull("lyrics")?.takeIf(String::isNotBlank)?.let {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Lyrics", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium)
                SelectionContainer { Text(it) }
            }
        }
        RelatedMusicSection(detail)
    }
}

@Composable
internal fun RelatedMusicSection(detail: JSONObject, standalone: Boolean = false) {
    Column(Modifier.fillMaxWidth()) {
        val entries = detail.optJSONArray("related").objects() + detail.optJSONArray("similar").objects()
        val message = detail.optString("message")
        if (entries.isNotEmpty() || message.isNotBlank()) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (!standalone) Text(detail.getString("relatedTitle"), Modifier.semantics { heading() },
                    style = if (detail.optString("kind") == "track") MaterialTheme.typography.headlineSmall
                        else MaterialTheme.typography.titleMedium)
                Column {
                    entries.forEachIndexed { index, action ->
                        val row = Modifier.fillMaxWidth().background(libraryRowBackground(index))
                            .clickable(role = Role.Button) { invoke(action) }
                        val title = action.stringOrNull("trackTitle")
                        if (title != null) Row(row.heightIn(min = 44.dp).padding(horizontal = 16.dp, vertical = 6.dp),
                            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            LibraryRowCaption(title, action.stringOrNull("subtitle"), false,
                                MaterialTheme.colorScheme.onSurface, MaterialTheme.colorScheme.onSurfaceVariant,
                                Modifier.weight(1f))
                            Glyph(R.drawable.chevron_right, modifier = Modifier.size(14.dp))
                        } else Text(action.getString("label"), row.padding(6.dp),
                            style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.primary)
                    }
                }
                if (message.isNotBlank()) Text(message, style = MaterialTheme.typography.bodySmall)
            }
        } else if (standalone) Text("No similar tracks")
    }
}

@Composable
private fun DetailActions(detail: JSONObject) {
    val actions = detail.optJSONArray("actions").objects()
    if (actions.isEmpty()) return
    val compact = detail.optString("kind") == "artist"
    val next = actions.firstOrNull { it.optString("symbol") == "text.line.first.and.arrowtriangle.forward" }
    val primary = actions.filterIndexed { index, action ->
        compact || index < 3 && action !== next || action.optString("symbol") in setOf("square.and.arrow.down", "arrow.down.circle", "trash")
    }
    FlowRow(Modifier.fillMaxWidth().padding(top = 20.dp), horizontalArrangement = Arrangement.Center,
        verticalArrangement = Arrangement.spacedBy(6.dp)) {
        for (action in primary) {
            val context = action.optJSONArray("context").objects()
            val alternates = if (action.optString("symbol") == "play.fill") context + listOfNotNull(action, next) + next?.optJSONArray("context").objects() else context
            Box(Modifier.padding(horizontal = 3.dp)) { ColumnAction(action, alternates, prominent = !compact) }
        }
        ActionMenu("More", actions.filter { it !in primary && it !== next }, icon = R.drawable.ellipsis)
    }
}

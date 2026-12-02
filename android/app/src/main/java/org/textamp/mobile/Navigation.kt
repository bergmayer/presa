package org.textamp.mobile

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp

@Composable
internal fun Glyph(resource: Int, label: String? = null, modifier: Modifier = Modifier.size(22.dp)) {
    Icon(painterResource(resource), label, modifier)
}

internal fun libraryIcon(title: String, section: String?) = when {
    section == "Playlists" -> R.drawable.list_music
    else -> when (title) {
        "Artists", "Favorite artists" -> R.drawable.mic_vocal
        "Albums", "All", "Compilations" -> R.drawable.layers
        "Playlists" -> R.drawable.list_music
        "Downloads" -> R.drawable.download
        "Folders" -> R.drawable.folder
        "Genres", "Artist genres" -> R.drawable.guitar
        "Decades", "Years", "Recently Played" -> R.drawable.calendar
        "Radio" -> R.drawable.radio
        "AI" -> R.drawable.sparkles
        "Random" -> R.drawable.shuffle
        "Favourites", "Favorite tracks" -> R.drawable.heart
        "Top Rated" -> R.drawable.star
        "Recently Added" -> R.drawable.circle_plus
        "Most Played" -> R.drawable.chart_no_axes_column
        "Singles" -> R.drawable.album
        else -> R.drawable.music
    }
}

@Composable
internal fun BottomBar(tab: String, selected: String, sheet: String?, navigationOwner: String?) {
    HorizontalDivider(thickness = .5.dp)
    Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 5.dp), verticalAlignment = Alignment.CenterVertically) {
        for ((destination, icon) in listOf("library" to R.drawable.layers, "search" to R.drawable.search,
            "palette" to R.drawable.command, "queue" to R.drawable.list_music)) {
            val active = selected == destination
            val ink = if (active) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant
            val label = when (destination) { "palette" -> "Command Palette"; "queue" -> "Play Queue"; else -> destination.replaceFirstChar { it.uppercase() } }
            Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
                Surface(onClick = {
                    if (destination == "queue" || destination == "library") {
                        command("tab", "tab" to destination)
                        if (tab == "library" && destination == "library" && sheet == null) popLibrary(0, navigationOwner)
                    } else command("sheet", "sheet" to destination)
                }, shape = RoundedCornerShape(14.dp), contentColor = ink,
                    color = if (active) ink.copy(alpha = .14f) else Color.Transparent,
                    modifier = Modifier.size(56.dp, 44.dp).semantics { this.selected = active }) {
                    Box(contentAlignment = Alignment.Center) { Glyph(icon, label) }
                }
            }
        }
    }
}

internal fun popLibrary(depth: Int, owner: String?) {
    if (owner != null) command("pop", "depth" to depth, "owner" to owner)
}

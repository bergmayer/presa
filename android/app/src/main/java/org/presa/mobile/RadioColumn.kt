package org.presa.mobile

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import org.json.JSONObject

@Composable
internal fun RadioColumn(column: JSONObject, model: JSONObject, modifier: Modifier, back: () -> Unit, tablet: Boolean = false) {
    val detail = column.optJSONObject("stationDetails")
    Column(modifier.fillMaxWidth()) {
        val header = if (tablet) Modifier.fillMaxWidth().background(columnHeaderColor()) else Modifier
        Box(header.padding(horizontal = 8.dp)) { LibraryBack(model.optBoolean("canReturn"), back) }
        Text(column.getString("title"), header.padding(horizontal = 16.dp, vertical = 6.dp).semantics { heading() },
            style = MaterialTheme.typography.titleLarge)
        when (detail?.stringOrNull("input")) {
            "artists" -> Column(Modifier.fillMaxWidth().padding(horizontal = 12.dp)) {
                model.optJSONObject("dialog")?.let { ArtistMixPicker(it) }
            }
            "track" -> Column(Modifier.fillMaxWidth().padding(horizontal = 12.dp)) {
                Text(detail.getString("text"), Modifier.padding(vertical = 8.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
                model.optJSONObject("journey")?.let { JourneyForm(it) }
            }
            else -> LazyColumn {
                if (detail != null) {
                    items(detail.optJSONArray("actions").objects()) { action ->
                        Button({ invoke(action) }, Modifier.padding(horizontal = 16.dp), enabled = action.isNull("disabled")) {
                            Text(action.getString("label"))
                        }
                    }
                }
                val description = detail?.stringOrNull("text") ?: column.stringOrNull("stationDescription")
                if (!description.isNullOrBlank()) item {
                    Text(description, Modifier.padding(16.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                itemsIndexed(column.optJSONArray("rows").objects(), key = { _, row -> row.getString("key") }) { index, row ->
                    val title = row.getString("title")
                    Row(Modifier.fillMaxWidth().background(libraryRowBackground(index)), verticalAlignment = Alignment.CenterVertically) {
                        Row(Modifier.weight(1f).clickable(role = Role.Button) {
                            command("invoke", "token" to row.getLong("activation"))
                        }.heightIn(min = 48.dp).padding(horizontal = 16.dp, vertical = 8.dp),
                            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                            Glyph(R.drawable.radio)
                            Text(title)
                        }
                        if (!row.isNull("disclosure")) IconButton({ command("invoke", "token" to row.getLong("disclosure")) }) {
                            Glyph(R.drawable.chevron_right, "About $title", Modifier.size(18.dp))
                        }
                    }
                }
            }
        }
    }
}

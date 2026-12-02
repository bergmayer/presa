package org.textamp.mobile

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import org.json.JSONObject

@Composable
internal fun ActivityStatus(model: JSONObject?, inUtilitySheet: Boolean = false) {
    if (model == null) return
    val sheet = model.stringOrNull("sheet")
    if (sheet == "palette" || inUtilitySheet != (sheet != null && sheet != "settings")) return
    if (model.optBoolean("offline")) Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
        Box(Modifier.fillMaxWidth().padding(8.dp), contentAlignment = Alignment.Center) { Text("Offline") }
    }
    val notice = model.optJSONObject("notice")
    val message = notice?.stringOrNull("message") ?: model.stringOrNull("loading") ?: return
    val token = if (notice == null) model.optLong("activityAction") else notice.optLong("action")
    val label = notice?.stringOrNull("actionLabel")
    var expanded by remember(message) { mutableStateOf(false) }
    val accessibility = LocalAccessibilityManager.current
    LaunchedEffect(message, label, notice?.optString("kind")) {
        if (notice != null && label == null) {
            val timeout = if (notice.optString("kind") == "error") 8000L else 4000L
            delay(accessibility?.calculateRecommendedTimeoutMillis(timeout, containsText = true, containsControls = true) ?: timeout)
            command("dismiss_notice", "message" to message)
        }
    }
    Surface(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
        shape = RoundedCornerShape(14.dp), color = MaterialTheme.colorScheme.surfaceContainer) {
        Row(Modifier.padding(start = 14.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (notice == null) CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
            Text(message, Modifier.weight(1f).clickable {
                if (token != 0L) command("invoke", "token" to token) else expanded = !expanded
            }.padding(vertical = 8.dp).semantics { liveRegion = LiveRegionMode.Polite },
                maxLines = if (expanded) Int.MAX_VALUE else 2, overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.bodySmall)
            if (label != null && token != 0L) TextButton({ command("invoke", "token" to token) }) { Text(label) }
            if (notice != null) IconButton({ command("dismiss_notice", "message" to message) },
                modifier = Modifier.semantics { contentDescription = "Dismiss Status" }) { Text("×") }
        }
    }
}

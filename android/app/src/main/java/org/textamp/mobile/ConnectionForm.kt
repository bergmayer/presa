package org.textamp.mobile

import androidx.activity.compose.BackHandler
import androidx.compose.ui.Alignment
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import org.json.JSONArray
import org.json.JSONObject

@Composable
internal fun ConnectionForm(provider: String, model: JSONObject, editToken: Long?, modifier: Modifier, close: () -> Unit) {
    val labels = listOf("Server URL", "Username", "Password", if (provider == "audiomuse") "Music-server name" else "Name (optional)") +
        if (provider == "navidrome") listOf("AudioMuse URL", "AudioMuse username", "AudioMuse password", "Music-server name") else emptyList()
    val fields = remember(provider) { mutableStateListOf<String>().apply { repeat(labels.size) { add(if (it == 7) "Navidrome" else "") } } }
    var submitted by remember { mutableStateOf(false) }
    val ids = model.optJSONArray("libraries").objects().map { it.getString("id") }
    var initial by remember { mutableStateOf(emptySet<String>()) }
    val connection = model.optJSONObject("connection")
    var owner by remember { mutableStateOf<String?>(null) }
    var initialized by remember { mutableStateOf(editToken == null) }
    LaunchedEffect(editToken) { if (editToken != null) command("invoke", "token" to editToken) }
    LaunchedEffect(connection) {
        if (connection != null && connection.optString("provider") == provider) {
            owner = connection.getString("owner")
            if (!initialized && connection.optBoolean("editing")) {
                val saved = connection.getJSONArray("fields")
                fields.indices.forEach { fields[it] = saved.optString(it) }
                initialized = true
            }
            if (!connection.isNull("error")) submitted = false
        } else if (connection == null && submitted && owner != null) close()
    }
    LaunchedEffect(ids, connection) {
        if (submitted && editToken == null && connection == null && ids.any { it !in initial }) close()
    }
    val active by rememberUpdatedState(connection)
    DisposableEffect(Unit) { onDispose {
        owner?.takeIf { active?.optString("owner") == it }?.let { command("cancel_connection", "owner" to it) }
    } }
    BackHandler(onBack = close)
    Column(modifier.fillMaxWidth().imePadding().padding(horizontal = 12.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            IconButton(close) { Glyph(R.drawable.chevron_left, "Back") }
            Text(when (provider) {
                "navidrome" -> "Navidrome"
                "audiomuse" -> "AudioMuse"
                else -> "WebDAV"
            }, style = MaterialTheme.typography.headlineSmall)
        }
        LazyColumn(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            items(labels.size) { i ->
                if (i == 4) Text("AudioMuse (optional)", style = MaterialTheme.typography.titleSmall)
                val inputType = when (i) {
                    0, 4 -> KeyboardType.Uri
                    2, 6 -> KeyboardType.Password
                    else -> KeyboardType.Text
                }
                OutlinedTextField(fields[i], { fields[i] = it }, label = { Text(labels[i]) },
                    modifier = Modifier.fillMaxWidth(), singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = inputType, autoCorrectEnabled = false,
                        imeAction = if (i == labels.lastIndex) ImeAction.Done else ImeAction.Next),
                    visualTransformation = if (inputType == KeyboardType.Password) PasswordVisualTransformation() else VisualTransformation.None)
            }
        }
        if (connection != null && !connection.isNull("error"))
            Text(connection.getString("error"), color = MaterialTheme.colorScheme.error)
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (connection?.optBoolean("busy") == true)
                CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
            TextButton(enabled = initialized && fields[0].isNotBlank() && connection?.optBoolean("busy") != true,
                onClick = {
                    initial = ids.toSet()
                    submitted = true
                    val request = JSONObject().put("type", "connect").put("provider", provider).put("fields", JSONArray(fields.toList()))
                    owner?.let { request.put("owner", it) }
                    PhoneRuntime.send(request.toString())
                }) { Text(if (editToken == null) "Connect" else "Save") }
        }
    }
}

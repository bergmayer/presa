package org.textamp.mobile

import android.app.SearchManager
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import org.json.JSONObject

internal fun openExternalSearch(request: JSONObject, startActivity: (Intent) -> Unit): Boolean {
    val native = Uri.parse(request.getString("url"))
    val web = Uri.parse(request.getString("webURL"))
    if (web.scheme != "https") return false

    fun launch(intent: Intent): Boolean {
        return try {
            startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            true
        } catch (_: ActivityNotFoundException) {
            false
        } catch (_: SecurityException) {
            false
        }
    }

    fun open(uri: Uri, app: String? = null) = launch(Intent(Intent.ACTION_VIEW, uri).setPackage(app))
    fun search(term: String, app: String) = launch(Intent(Intent.ACTION_SEARCH).setPackage(app).putExtra(SearchManager.QUERY, term))

    if (request.optBoolean("requiresApp")) {
        if (web.host != "music.apple.com" || web.lastPathSegment != "search") return false
        val term = web.getQueryParameter("term")?.takeIf(String::isNotBlank) ?: return false
        val music = "com.apple.android.music"
        if (native != web && native.scheme == "https" && native.host == web.host && open(native, music)) return true
        return search(term, music)
    }

    when (web.host) {
        "open.spotify.com" -> {
            val spotify = "com.spotify.music"
            if (native.scheme == "spotify" && open(native, spotify)) return true
            if (open(web, spotify)) return true
        }
        "www.youtube.com" -> {
            val youtube = "com.google.android.youtube"
            val term = web.getQueryParameter("search_query")
            if (!term.isNullOrBlank() && search(term, youtube)) return true
            if (open(web, youtube)) return true
        }
    }
    return open(web)
}

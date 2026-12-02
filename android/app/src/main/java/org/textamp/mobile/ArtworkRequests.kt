package org.textamp.mobile

import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.withContext

internal class ArtworkRequests<T : Any>(
    private val dispatcher: CoroutineDispatcher,
    private val cached: (Pair<String, String>) -> T?,
    private val decodeAndCache: (Pair<String, String>) -> T?,
) {
    private val loading = ConcurrentHashMap<Pair<String, String>, CompletableDeferred<T?>>()

    suspend fun image(key: Pair<String, String>): T? = withContext(dispatcher) {
        cached(key)?.let { return@withContext it }
        val result = CompletableDeferred<T?>()
        val existing = loading.putIfAbsent(key, result)
        if (existing != null) return@withContext existing.await()

        try {
            // Another request can finish between the first cache lookup and registration.
            (cached(key) ?: decodeAndCache(key)).also { result.complete(it) }
        } catch (failure: Throwable) {
            result.completeExceptionally(failure)
            throw failure
        } finally {
            loading.remove(key, result)
        }
    }
}

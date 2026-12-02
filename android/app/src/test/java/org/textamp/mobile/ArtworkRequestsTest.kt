package org.textamp.mobile

import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.*
import org.junit.Assert.*
import org.junit.Test

class ArtworkRequestsTest {
    @OptIn(ExperimentalCoroutinesApi::class)
    @Test fun simultaneousRowsShareTheirDecodeAndOtherModesCanFinishIndependently() = runBlocking {
        val cache = ConcurrentHashMap<Pair<String, String>, Any>()
        val entered = CountDownLatch(1)
        val release = CountDownLatch(1)
        val reads = AtomicInteger()
        val decodes = AtomicInteger()
        val key = "cover" to "auto"
        val requests = ArtworkRequests(Dispatchers.Default.limitedParallelism(2), {
            if (it == key) reads.incrementAndGet()
            cache[it]
        }) {
            decodes.incrementAndGet()
            if (it == key) {
                entered.countDown()
                check(release.await(5, TimeUnit.SECONDS))
            }
            Any().also { image -> cache[it] = image }
        }
        val first = async { requests.image(key) }
        yield()
        try {
            assertTrue(entered.await(5, TimeUnit.SECONDS))
            val duplicate = async { requests.image(key) }
            val other = async { requests.image("cover" to "braille") }
            val alternate = withTimeout(5000) { other.await() }
            withTimeout(5000) { while (reads.get() < 3) yield() }
            release.countDown()
            assertSame(first.await(), duplicate.await())
            assertNotSame(alternate, first.await())
            assertSame(first.await(), requests.image(key))
            assertEquals(2, decodes.get())
        } finally {
            release.countDown()
        }
    }

    @Test fun missingOrFailedAssetMayBeRequestedAgain() = runBlocking {
        var attempts = 0
        val key = "cover" to "auto"
        val requests = ArtworkRequests(Dispatchers.Default, { null }) {
            when (++attempts) {
                1 -> null
                2 -> error("decode failed")
                else -> "rendered"
            }
        }
        assertNull(requests.image(key))
        assertTrue(runCatching { requests.image(key) }.exceptionOrNull() is IllegalStateException)
        assertEquals("rendered", requests.image(key))
    }
}

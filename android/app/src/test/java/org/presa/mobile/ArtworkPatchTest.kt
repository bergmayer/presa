package org.presa.mobile

import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class ArtworkPatchTest {
    private fun initial() = JSONObject("""{"columns":[{"id":"albums","rows":[{"id":"a","artwork":"placeholder-album"},{"id":"b"}]}]}""")
    private fun patch(id: String) = JSONObject("""{"columnUpdates":[{"id":"albums","rows":[{"offset":0,"row":{"id":"$id","artwork":"cover"}}]}]}""")
    private fun rows(model: JSONObject) = model.getJSONArray("columns").getJSONObject(0).getJSONArray("rows")

    @Test fun coverArrivalUpdatesOnlyItsRowAndPreservesPublishedSnapshot() {
        val previous = initial()
        val updated = requireNotNull(mergePhoneModel(previous, patch("a")))
        assertEquals("cover", rows(updated).getJSONObject(0).getString("artwork"))
        assertEquals("placeholder-album", rows(previous).getJSONObject(0).getString("artwork"))
        assertSame(rows(previous).getJSONObject(1), rows(updated).getJSONObject(1))
    }

    @Test fun staleCoverOffsetIsRejectedAfterRowsChange() {
        val previous = initial()
        assertThrows(IllegalArgumentException::class.java) { mergePhoneModel(previous, patch("b")) }
        assertEquals("placeholder-album", rows(previous).getJSONObject(0).getString("artwork"))
    }

    @Test fun queueUpdatesPreserveOtherOccurrencesAndRejectStaleIds() {
        val original = JSONObject("""{"libraryGeneration":4,"queue":[{"id":"song:0"},{"id":"song:1"}]}""")
        fun update(id: String) = JSONObject("""{"model":{"libraryGeneration":4,"queue":[]},"retainedSections":["queue"],"queueUpdates":[{"offset":1,"row":{"id":"$id","selected":true}}]}""")
        val result = requireNotNull(mergePhoneModel(original, update("song:1")))
        assertTrue(result.getJSONArray("queue").getJSONObject(1).getBoolean("selected"))
        assertFalse(original.getJSONArray("queue").getJSONObject(1).has("selected"))
        assertThrows(IllegalArgumentException::class.java) { mergePhoneModel(original, update("song:0")) }
    }

    @Test fun aDifferentLibraryCannotInheritPreviousQueue() {
        val previous = JSONObject("""{"libraryGeneration":4,"queue":[{"id":"sample"}]}""")
        val update = JSONObject("""{"model":{"libraryGeneration":5,"queue":[]},"retainedSections":["queue"]}""")
        assertThrows(IllegalArgumentException::class.java) { mergePhoneModel(previous, update) }
    }
}

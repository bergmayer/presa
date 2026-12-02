package org.textamp.mobile

import org.junit.Assert.*
import org.junit.Test

class ScrollWindowTest {
    @Test fun reservesSpaceOnlyWhenContentExceedsOneAndAHalfScreens() {
        assertFalse(ScrollWindow(0f, 0f, 0).hasThumb)
        assertFalse(ScrollWindow(0f, 10f, 15).hasThumb)
        assertTrue(ScrollWindow(0f, 9.9f, 15).hasThumb)
    }

    @Test fun partialRowsReachBothEndsOfLargeGrid() {
        assertEquals(0f, ScrollWindow(0f, 6.5f, 50000).fraction)
        assertEquals(1f, ScrollWindow(49993.5f, 6.5f, 50000).fraction)
        assertEquals(.5f, ScrollWindow(24996.75f, 6.5f, 50000).fraction)
    }
}

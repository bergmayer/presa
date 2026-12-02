package org.textamp.mobile

import org.junit.Assert.*
import org.junit.Test

class PlaybackInterruptionTest {
    private val interruption = PlaybackInterruption()

    @Test fun repeatedTransientLossResumesOnceAfterThePausedSnapshot() {
        interruption.transientLoss("track", true)
        interruption.playerChanged("track")
        interruption.transientLoss("track", false)
        assertTrue(interruption.regain("track"))
        assertFalse(interruption.regain("track"))
    }

    @Test fun changingTrackAndReturningCannotResumeTheOldInterruption() {
        interruption.transientLoss("first", true)
        interruption.playerChanged("second")
        interruption.playerChanged("first")
        assertFalse(interruption.regain("first"))
    }

    @Test fun explicitTransportOrOutputLossCancelsResume() {
        interruption.transientLoss("track", true)
        interruption.cancel()
        assertFalse(interruption.regain("track"))
        interruption.transientLoss("track", false)
        assertFalse(interruption.regain("track"))
    }
}

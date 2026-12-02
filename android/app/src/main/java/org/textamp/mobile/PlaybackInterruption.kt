package org.textamp.mobile

internal class PlaybackInterruption {
    private var resumeKey: String? = null

    @Synchronized fun transientLoss(key: String?, playing: Boolean) {
        if (playing) resumeKey = key
    }

    @Synchronized fun playerChanged(key: String?) {
        if (key != resumeKey) resumeKey = null
    }

    @Synchronized fun regain(key: String?): Boolean {
        val resume = key != null && resumeKey == key
        resumeKey = null
        return resume
    }

    @Synchronized fun cancel() { resumeKey = null }
}

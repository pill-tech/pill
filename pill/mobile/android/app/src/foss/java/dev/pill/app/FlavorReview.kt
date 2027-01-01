package dev.pill.app

import android.app.Activity

/** No store to rate this build in: nothing is asked, and nothing is drawn. */
internal object FlavorReview : ReviewBridge {
    override fun request(activity: Activity?, inFront: () -> Boolean, done: (requested: Boolean) -> Unit) = done(false)
}

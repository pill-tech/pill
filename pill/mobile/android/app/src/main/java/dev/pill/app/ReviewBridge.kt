package dev.pill.app

import android.app.Activity

/**
 * The store's own rating sheet, as [PillNativePlugin] asks for it. Each flavor has its own `FlavorReview`: Google Play's in
 * `src/play`, none in `src/foss` (F-Droid and stores without Google services), so no Google Play class is compiled into a
 * foss build.
 */
internal interface ReviewBridge {
    /**
     * Asks the store for its sheet over `activity`, on the main thread. `inFront` says whether the activity is in front
     * now: read before the store is asked and again before its sheet is opened, as the member may leave in between. `done`
     * runs once: true when the store took the request and its flow is over, false when there is no store, no activity in
     * front, or it failed. Never throws.
     */
    fun request(activity: Activity?, inFront: () -> Boolean, done: (requested: Boolean) -> Unit)
}

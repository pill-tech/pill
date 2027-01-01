package dev.pill.app

import android.app.Activity
import com.google.android.play.core.review.ReviewManagerFactory

/**
 * Google Play's own rating sheet. Play decides whether it is drawn, and says neither that nor what the member did, so
 * `done(true)` is only that Play took the request. Its errors stay here.
 */
internal object FlavorReview : ReviewBridge {
    override fun request(activity: Activity?, inFront: () -> Boolean, done: (requested: Boolean) -> Unit) {
        if (activity == null || !inFront() || activity.isFinishing || activity.isDestroyed) return done(false)
        try {
            val manager = ReviewManagerFactory.create(activity)
            manager.requestReviewFlow().addOnCompleteListener { asked ->
                if (!asked.isSuccessful || !inFront() || activity.isFinishing || activity.isDestroyed) return@addOnCompleteListener done(false)
                val flow = try {
                    manager.launchReviewFlow(activity, asked.result)
                } catch (_: Exception) {
                    return@addOnCompleteListener done(false)
                }
                flow.addOnCompleteListener { done(it.isSuccessful) }
            }
        } catch (_: Exception) {
            done(false)
        }
    }
}

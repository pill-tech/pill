package dev.pill.app

import android.app.Activity
import android.content.Context
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Test

/** The play build carries Google Play's rating sheet, and asks for none with no screen in front to put it over. */
class FlavorReviewTest {
    @Test
    fun carriesGooglePlaysReview() {
        for (name in listOf("com.google.android.play.core.review.ReviewManagerFactory", "com.google.android.play.core.review.ReviewInfo")) {
            assertNotNull(Class.forName(name, false, javaClass.classLoader))
        }
    }

    @Test
    fun saysNothingWasAskedWithNoActivity() {
        val said = mutableListOf<Boolean>()
        FlavorReview.request(null, { true }) { said += it }
        assertEquals(listOf(false), said)
    }

    /** A screen neither closing nor closed, which says when Play is reached: making its manager reads the app's context. */
    private class Screen : Activity() {
        var reached = 0

        override fun isFinishing() = false

        override fun isDestroyed() = false

        override fun getApplicationContext(): Context {
            reached++
            throw IllegalStateException("no Play here")
        }
    }

    @Test
    fun neverReachesPlayWhileItIsNotInFront() {
        val screen = Screen()
        val said = mutableListOf<Boolean>()
        var read = 0
        FlavorReview.request(screen, { read++; false }) { said += it }
        assertEquals(listOf(false), said)
        assertEquals("whether it is in front was read", 1, read)
        assertEquals("Play was not reached", 0, screen.reached)

        // The same screen in front does reach it, or the count above proves nothing.
        said.clear()
        FlavorReview.request(screen, { true }) { said += it }
        assertEquals("Play was reached", 1, screen.reached)
        assertEquals("and failing there is said once", listOf(false), said)
    }
}

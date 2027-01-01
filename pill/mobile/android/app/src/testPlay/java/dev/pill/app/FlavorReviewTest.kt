package dev.pill.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Test

/** The play build carries Google Play's rating sheet, and asks for none with no screen to put it over. */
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
}

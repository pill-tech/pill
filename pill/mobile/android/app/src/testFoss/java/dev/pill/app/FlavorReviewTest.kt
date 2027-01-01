package dev.pill.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

/** The foss build has no store to be rated in, and nothing of Google Play's to ask one with. */
class FlavorReviewTest {
    @Test
    fun carriesNothingOfGooglePlays() {
        for (name in listOf(
            "com.google.android.play.core.review.ReviewManagerFactory",
            "com.google.android.play.core.review.ReviewManager",
            "com.google.android.play.core.review.ReviewInfo",
            "com.google.android.play.core.common.PlayCoreDialogWrapperActivity",
        )) {
            assertThrows(name, ClassNotFoundException::class.java) { Class.forName(name, false, javaClass.classLoader) }
        }
    }

    @Test
    fun saysNothingWasAskedOnce() {
        for (inFront in listOf(true, false)) {
            val said = mutableListOf<Boolean>()
            FlavorReview.request(null, { inFront }) { said += it }
            assertEquals(listOf(false), said)
        }
    }
}

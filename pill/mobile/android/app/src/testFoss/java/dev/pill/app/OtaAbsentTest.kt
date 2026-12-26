package dev.pill.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** The foss build has no in-app updater, no root to trust one by, and says so to the page. */
class OtaAbsentTest {
    @Test
    fun carriesNoUpdater() {
        for (name in listOf("OtaManager", "OtaVerifier", "OtaZip", "OtaBundle", "OtaRoot", "OtaUrls", "OtaHttpFetcher", "OtaFetcher")) {
            assertThrows(name, ClassNotFoundException::class.java) { Class.forName("dev.pill.app.$name", false, javaClass.classLoader) }
        }
        assertThrows("the updater's HTTP client", ClassNotFoundException::class.java) { Class.forName("okhttp3.OkHttpClient", false, javaClass.classLoader) }
        assertFalse(BuildConfig.PILL_OTA_ENABLED)
        assertEquals(listOf("PILL_OTA_ENABLED"), BuildConfig::class.java.fields.map { it.name }.filter { "OTA" in it })
    }

    @Test
    fun tellsThePageThereAreNoUpdates() {
        val state = PillOta.none("1.0.1")
        assertFalse(state.getBoolean("enabled"))
        assertEquals("1.0.1", state.getString("activeVersion"))
        // Every field the page reads, as the play build answers.
        val fields = setOf("enabled", "channel", "nativeVersion", "bundledVersion", "activeVersion", "usingOta", "checking", "staged", "lastCheckedAt", "lastError", "rolledBackFrom")
        assertEquals(fields, state.keys().asSequence().toSet())
        assertTrue(state.isNull("channel") && state.isNull("staged"))
    }
}

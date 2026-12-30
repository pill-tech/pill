package dev.pill.app

import android.view.WindowManager
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * UX-31: the cold launch's theme read back from the page's last one, and the keyboard's animation length and grace.
 * Wave C2: the keys over the WebView from Android 11 on, and every step of the IME animation latch.
 */
class AppearanceAndKeyboardTest {
    @Test
    fun coldLaunchKeepsThePagesLastTheme() {
        assertTrue(appearanceIsLight("paper", followsSystem = false, systemNight = true))
        assertFalse(appearanceIsLight("ink", followsSystem = false, systemNight = false))
    }

    @Test
    fun systemFollowsThePhonesSchemeAtLaunch() {
        assertTrue(appearanceIsLight("ink", followsSystem = true, systemNight = false))
        assertFalse(appearanceIsLight("paper", followsSystem = true, systemNight = true))
    }

    @Test
    fun darkUntilThePageHasEverSaid() {
        assertFalse(appearanceIsLight(null, followsSystem = false, systemNight = false))
        assertFalse(appearanceIsLight("sepia", followsSystem = true, systemNight = false))
    }

    @Test
    fun keyboardDurationIsClampedAsOnIos() {
        assertEquals(0, imeDurationMs(-5))
        assertEquals(285, imeDurationMs(285))
        assertEquals(1000, imeDurationMs(60_000))
    }

    @Test
    fun aCancelledAnimationIsLetGoWithinHalfASecond() {
        assertEquals(500L, IME_START_GRACE_MS)
    }

    @Test
    fun prefsKeyMatchesIos() {
        assertEquals("pill.appearance", APPEARANCE_PREFS)
    }

    @Test
    fun aColorIsAHashAndSixHexDigits() {
        assertEquals(0xFF1E1E2E.toInt(), parseHexColor("#1E1E2E"))
        assertEquals(0xFFEFF1F5.toInt(), parseHexColor("#eff1f5"))
        assertEquals(0xFF000000.toInt(), parseHexColor("#000000"))
        for (bad in listOf(null, "", "#", "1E1E2E", "#1E1E2", "#1E1E2E0", "#FF1E1E2E", "#1E1E2G", "#+1E1E2", " #1E1E2E", "#1E1E2E\n", "red")) {
            assertEquals(bad, null, parseHexColor(bad))
        }
    }

    private val dark = 0xFF121311.toInt()
    private val light = 0xFFF4F4F1.toInt()

    /** What is painted at a cold launch or a repaint, from what one call left kept. */
    private fun painted(mode: String, follows: Boolean, night: Boolean, kept: Pair<String?, String?>): Int =
        appearanceBackground(appearanceIsLight(mode, follows, night), kept.first, kept.second, dark, light)

    @Test
    fun aPalettesGroundIsPaintedInTheModeChosen() {
        val dusk = appearanceGrounds("ink", "#1E1E2E", "#1E1E2E", "#EFF1F5")
        assertEquals("#1E1E2E" to "#EFF1F5", dusk)
        assertEquals(0xFF1E1E2E.toInt(), painted("ink", follows = false, night = false, kept = dusk))
        assertEquals(0xFFEFF1F5.toInt(), painted("paper", follows = false, night = true, kept = dusk))
    }

    @Test
    fun onSystemTheGroundTurnsWithThePhone() {
        val kept = appearanceGrounds("ink", "#1E1E2E", "#1E1E2E", "#EFF1F5")
        assertEquals(0xFF1E1E2E.toInt(), painted("ink", follows = true, night = true, kept = kept))
        assertEquals("the phone went Light since", 0xFFEFF1F5.toInt(), painted("ink", follows = true, night = false, kept = kept))
    }

    @Test
    fun aGroundSaidAloneIsItsOwnModesOnly() {
        val kept = appearanceGrounds("ink", "#1E1E2E", null, null)
        assertEquals("#1E1E2E" to null, kept)
        assertEquals("never a Dark ground in Light", light, painted("ink", follows = true, night = false, kept = kept))
        assertEquals(null to "#EFF1F5", appearanceGrounds("paper", "#EFF1F5", null, null))
    }

    @Test
    fun pillDefaultKeepsNoGroundAndNoColorIsPillDefaults() {
        assertEquals(null to null, appearanceGrounds("ink", null, null, null))
        assertEquals(null to null, appearanceGrounds("ink", "red", "#FFF", "url(x)"))
        assertEquals("#1E1E2E" to null, appearanceGrounds("ink", "red", "#1E1E2E", null))
        val reset: Pair<String?, String?> = null to null
        assertEquals(dark, painted("ink", follows = false, night = false, kept = reset))
        assertEquals(light, painted("paper", follows = false, night = true, kept = reset))
        assertEquals("kept by something else: read as not there", dark, appearanceBackground(false, "#12", null, dark, light))
    }

    /** The bars' icons at a cold launch or a repaint, from what one call left kept: true, the dark ones. */
    private fun darkIcons(mode: String, follows: Boolean, night: Boolean, kept: Pair<String?, String?>): Boolean =
        barIconsDark(appearanceIsLight(mode, follows, night), painted(mode, follows, night, kept))

    @Test
    fun theBarsIconsAreTheThemesOwnWhereTheyRead() {
        val none: Pair<String?, String?> = null to null
        val dusk: Pair<String?, String?> = "#1E1E2E" to "#EFF1F5"
        for (kept in listOf(none, dusk)) for (follows in listOf(false, true)) {
            assertFalse(darkIcons("ink", follows, night = true, kept = kept))
            assertTrue(darkIcons("paper", follows, night = false, kept = kept))
        }
        // A middle ground both read on (3:1 or more) keeps the theme's own.
        val middle = parseHexColor("#777777")!!
        assertTrue(barIconsDark(true, middle))
        assertFalse(barIconsDark(false, middle))
    }

    /** As `appearance-inverted-tone.test.mjs` holds the page's `toneOf` to: the bars turn on the same grey the page does. */
    @Test
    fun atTheEdgeTheBarsTurnWhereThePageDoes() {
        fun grey(v: Int) = 0xFF000000.toInt() or (v shl 16) or (v shl 8) or v
        // Black still has 3:1 on the first seven and white on the others; Pill's own inks do not.
        for (v in 0x5A..0x60) assertFalse("Light on ${v.toString(16)}", barIconsDark(true, grey(v)))
        for (v in 0x8E..0x94) assertTrue("Dark on ${v.toString(16)}", barIconsDark(false, grey(v)))
        // Every grey: one turn for each theme, at 61 for Light and at 8E for Dark.
        for (v in 0..255) {
            assertEquals("Light on ${v.toString(16)}", v >= 0x61, barIconsDark(true, grey(v)))
            assertEquals("Dark on ${v.toString(16)}", v >= 0x8E, barIconsDark(false, grey(v)))
        }
    }

    /** A grey is as light whichever channel has which weight; a pure red, green or blue is not. */
    @Test
    fun eachChannelHasItsOwnWeight() {
        val (red, green, blue) = listOf("#FF0000", "#00FF00", "#0000FF").map { parseHexColor(it)!! }
        assertTrue("Light on red", barIconsDark(true, red))
        assertFalse("Light on blue", barIconsDark(true, blue))
        assertFalse("Dark on red", barIconsDark(false, red))
        assertTrue("Dark on green", barIconsDark(false, green))
    }

    /** The grounds in `appearance/palettes.ts`. */
    @Test
    fun everyPresetKeepsItsThemesOwnIcons() {
        val darks = listOf(
            "#121311", "#1E1E2E", "#1A1B26", "#282828", "#2E3440", "#191724", "#282A36", "#002B36",
            "#0D1117", "#282C34", "#000000",
        )
        val lights = listOf(
            "#F4F4F1", "#EFF1F5", "#E1E2E7", "#FBF1C7", "#ECEFF4", "#FAF4ED", "#FFFBEB", "#FDF6E3",
            "#FFFFFF", "#FAFAFA",
        )
        for (ground in darks) assertFalse(ground, barIconsDark(false, parseHexColor(ground)!!))
        for (ground in lights) assertTrue(ground, barIconsDark(true, parseHexColor(ground)!!))
    }

    @Test
    fun onSystemTheBarsIconsReadOnAThemeDarkForLightOrLightForDark() {
        val swapped: Pair<String?, String?> = "#F4F4F1" to "#121311"
        assertFalse("white on a dark page for Light", darkIcons("paper", follows = true, night = false, kept = swapped))
        assertTrue("dark on a light page for Dark", darkIcons("ink", follows = true, night = true, kept = swapped))
        assertFalse("the phone went Light since", darkIcons("ink", follows = true, night = false, kept = swapped))
    }

    @Test
    fun aModeThePageAlreadyTurnedIsNotTurnedBack() {
        // Light chosen on a dark page for it: `theme.ts` says `ink`, on that ground.
        val kept = appearanceGrounds("ink", "#121311", "#F4F4F1", "#121311")
        assertFalse(darkIcons("ink", follows = false, night = false, kept = kept))
    }

    // ------------------------------------------------------------------ the keys over the WebView (Wave C2)

    @Test
    fun theKeysOverlayFromAndroid11AndResizeBefore() {
        val nothing = WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING
        val resize = WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE
        val mask = WindowManager.LayoutParams.SOFT_INPUT_MASK_ADJUST
        assertFalse(keyboardOverlaysWebView(29))
        assertTrue(keyboardOverlaysWebView(30))
        assertTrue(keyboardOverlaysWebView(36))
        assertEquals(nothing, softInputModeFor(35, nothing))
        assertEquals(resize, softInputModeFor(29, nothing) and mask)
        assertEquals(resize, softInputModeFor(26, nothing) and mask)
        // The state part the manifest may say is kept; only the adjust part changes.
        val hidden = WindowManager.LayoutParams.SOFT_INPUT_STATE_HIDDEN
        assertEquals(hidden or resize, softInputModeFor(29, hidden or nothing))
    }

    // ------------------------------------------------------------------------------- the IME animation latch

    /** The view's message queue stood in: runnables posted with their delay, run by hand, taken off by identity. */
    private class Queue {
        val pending = mutableListOf<Pair<Runnable, Long>>()
        var settled = 0
        val latch = ImeAnimationLatch(
            post = { r, ms -> pending += r to ms },
            unpost = { r -> pending.removeAll { it.first === r } },
            settle = { settled++ },
        )

        fun runAll() {
            val now = pending.toList()
            pending.clear()
            now.forEach { it.first.run() }
        }
    }

    @Test
    fun aShowStartsWithItsLengthAndSettlesAtItsEnd() {
        val q = Queue()
        val show = Any()
        q.latch.prepare(show)
        assertTrue(q.latch.animating)
        assertFalse(q.latch.started)
        assertEquals(1, q.pending.size)
        assertEquals(IME_START_GRACE_MS, q.pending.single().second)
        assertTrue("onStart tells the page, with the length", q.latch.start(show))
        assertTrue(q.latch.started)
        assertTrue("the fallback taken off at onStart", q.pending.isEmpty())
        assertTrue("onEnd tells the rest, duration 0", q.latch.end(show))
        assertFalse(q.latch.animating)
        assertFalse(q.latch.started)
        assertEquals(0, q.settled)
    }

    @Test
    fun aHideRightAfterAShowKeepsItsOwnLength() {
        val q = Queue()
        val show = Any()
        val hide = Any()
        q.latch.prepare(show)
        q.latch.start(show)
        // The keys sent away before they arrive: the hide prepared before the show's end.
        q.latch.prepare(hide)
        assertEquals("one fallback at a time", 1, q.pending.size)
        assertFalse("the show's late end lets go of nothing", q.latch.end(show))
        assertTrue("still muted for the hide", q.latch.animating)
        assertTrue("the hide's start sends its length", q.latch.start(hide))
        assertTrue(q.latch.end(hide))
        assertFalse(q.latch.animating)
        q.runAll()
        assertEquals(0, q.settled)
    }

    @Test
    fun anEarlierFallbackNeverFiresBetweenALaterPrepareAndStart() {
        val q = Queue()
        val first = Any()
        val second = Any()
        q.latch.prepare(first)
        val stale = q.pending.single().first
        q.latch.end(first)
        q.latch.prepare(second)
        // Even run by hand (a queue that kept it), the earlier post finds the second prepared and is taken off already.
        assertEquals(1, q.pending.size)
        assertTrue(q.pending.single().first === stale)
        assertTrue(q.latch.start(second))
        assertTrue(q.pending.isEmpty())
        stale.run()
        assertTrue("a started animation is never let go of by the fallback", q.latch.animating)
        assertEquals(0, q.settled)
    }

    @Test
    fun anAnimationCancelledBeforeItStartsIsLetGoAfterTheGrace() {
        val q = Queue()
        val cancelled = Any()
        q.latch.prepare(cancelled)
        // Android 11: no onStart, no onEnd. The grace runs out.
        q.runAll()
        assertFalse(q.latch.animating)
        assertEquals("the keys' rest read and told", 1, q.settled)
        // Its start never comes; the next animation is followed as any other.
        val next = Any()
        q.latch.prepare(next)
        assertTrue(q.latch.start(next))
        assertTrue(q.latch.end(next))
        assertEquals(1, q.settled)
    }

    @Test
    fun aStaleFallbackNeverFiresAfterStartOrEnd() {
        val q = Queue()
        val a = Any()
        q.latch.prepare(a)
        val fallback = q.pending.single().first
        q.latch.start(a)
        fallback.run()
        assertTrue("after onStart: still animating", q.latch.animating)
        q.latch.end(a)
        fallback.run()
        assertFalse(q.latch.animating)
        assertEquals("never settled by the fallback", 0, q.settled)
    }

    @Test
    fun aStartAfterTheGraceLapsedIsStillTold() {
        val q = Queue()
        val late = Any()
        // Prepared, let go by the grace (no start within 500ms), then started after all: still told its length.
        q.latch.prepare(late)
        q.runAll()
        assertTrue(q.latch.start(late))
        assertTrue(q.latch.end(late))
        assertFalse(q.latch.animating)
    }
}

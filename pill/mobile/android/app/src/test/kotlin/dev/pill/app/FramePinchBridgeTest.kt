package dev.pill.app

import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** A pinch over an HTML file's frame, as the page is told of it (`deliverables/pinch.ts`). */
class FramePinchBridgeTest {
    @Test
    fun aStepCarriesItsPhaseScaleAndPoint() {
        val script = framePinchScript("change", 1.5f, 120.25f, 300f)
        assertTrue(script.contains("p=\"change\""))
        assertTrue(script.contains("new CustomEvent(\"pill:trackpad-pinch\",{bubbles:true,cancelable:true,detail:{phase:p,scale:1.5000,clientX:x,clientY:y}})"))
        assertTrue(script.contains("x=120.2500,y=300.0000"))
        assertTrue(script.endsWith("return ev.defaultPrevented;})()"))
    }

    @Test
    fun onlyAStartInsideTheFramesViewHasATarget() {
        val script = framePinchScript("start", 1f, 0f, 0f)
        assertTrue(script.contains("h.closest(\"[data-pinch-iframe]\")?h:null"))
        assertTrue(script.contains("if(!el||!el.isConnected)return false;"))
        assertFalse("never the trackpad's fallback to whatever is under it", script.contains("document.body"))
    }

    @Test
    fun figuresAreAlwaysFiniteAndWrittenWithAPoint() {
        val was = Locale.getDefault()
        try {
            Locale.setDefault(Locale.GERMANY)
            assertTrue(framePinchScript("change", 1.25f, 1.5f, 2.5f).contains("x=1.5000,y=2.5000"))
        } finally {
            Locale.setDefault(was)
        }
        val broken = framePinchScript("change", Float.NaN, Float.POSITIVE_INFINITY, Float.NaN)
        assertTrue(broken.contains("x=0,y=0"))
        assertTrue(broken.contains("scale:1,"))
        assertEquals("a pinch never scales to nothing", true, framePinchScript("change", 0f, 0f, 0f).contains("scale:1,"))
    }
}

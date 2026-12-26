package dev.pill.app

import android.annotation.SuppressLint
import android.view.ScaleGestureDetector
import android.webkit.WebView
import java.util.Locale

/** The page's event for a pinch the shell hands it (`TRACKPAD_PINCH_EVENT` in `deliverables/pinch.ts`), as iOS sends it. */
internal const val FRAME_PINCH_EVENT = "pill:trackpad-pinch"

/** The view of an HTML file's sandboxed frame (`PINCH_FRAME_ATTR` there): the only place a pinch is handed on from. */
internal const val FRAME_PINCH_SELECTOR = "[data-pinch-iframe]"

/**
 * The page's side of one step of a pinch, the same as iOS's (`TrackpadPinchBridge.script`): a start inside
 * [FRAME_PINCH_SELECTOR] is kept as the pinch's target, and nothing is sent without one; answers whether the page took it.
 * Every figure is written as a finite number with a point, whatever the phone's language.
 */
internal fun framePinchScript(phase: String, scale: Float, x: Float, y: Float): String {
    fun n(v: Float, or: String = "0"): String = if (v.isFinite()) String.format(Locale.ROOT, "%.4f", v) else or
    val s = if (scale > 0f) n(scale, "1") else "1"
    return "(function(){var x=${n(x)},y=${n(y)},p=\"$phase\",w=window;" +
        "var h=p===\"start\"?document.elementFromPoint(x,y):null;" +
        "if(p===\"start\")w.__pillFramePinchEl=h&&h.closest(\"$FRAME_PINCH_SELECTOR\")?h:null;" +
        "var el=w.__pillFramePinchEl;if(p===\"end\")w.__pillFramePinchEl=null;if(!el||!el.isConnected)return false;" +
        "var ev=new CustomEvent(\"$FRAME_PINCH_EVENT\",{bubbles:true,cancelable:true,detail:{phase:p,scale:$s,clientX:x,clientY:y}});" +
        "el.dispatchEvent(ev);return ev.defaultPrevented;})()"
}

/**
 * Two fingers' pinch over a web page's Preview handed to the page. The Preview's frame is an origin of its own, so the
 * touches on it go to its own document and Pill's page never hears them; a picture or a PDF is pinched by the page's own
 * pointer events, which this leaves alone (a pinch that starts outside [FRAME_PINCH_SELECTOR] sends nothing more). It
 * only watches: every touch still goes to the WebView, whose own zoom Capacitor keeps off. Main thread only.
 */
class FramePinchBridge(private val webView: WebView) : ScaleGestureDetector.SimpleOnScaleGestureListener() {
    /** The scale since the pinch began: the detector says each step's alone. */
    private var scale = 1f
    /** The page did not take this pinch: the rest of it is not sent. */
    private var refused = false
    /** Which pinch an answer is for: a late one never refuses the next. */
    private var turn = 0

    @SuppressLint("ClickableViewAccessibility") // Watches only: false, so the WebView handles every touch and click itself.
    fun install() {
        val detector = ScaleGestureDetector(webView.context, this)
        // Two fingers only: a double tap and drag, or a stylus's button, stays the page's.
        detector.isQuickScaleEnabled = false
        detector.isStylusScaleEnabled = false
        webView.setOnTouchListener { _, event ->
            detector.onTouchEvent(event)
            false
        }
    }

    override fun onScaleBegin(detector: ScaleGestureDetector): Boolean {
        scale = 1f
        refused = false
        val mine = ++turn
        send("start", detector) { took -> if (mine == turn && !took) refused = true }
        return true
    }

    override fun onScale(detector: ScaleGestureDetector): Boolean {
        scale *= detector.scaleFactor
        if (!refused) send("change", detector)
        return true
    }

    override fun onScaleEnd(detector: ScaleGestureDetector) = send("end", detector)

    /** The page is drawn at the screen's density with no zoom of its own, so its pixels are the view's over that. */
    private fun send(phase: String, at: ScaleGestureDetector, answered: ((Boolean) -> Unit)? = null) {
        val density = webView.resources.displayMetrics.density
        val script = framePinchScript(phase, scale, at.focusX / density, at.focusY / density)
        webView.evaluateJavascript(script, answered?.let { tell -> { result: String? -> tell(result == "true") } })
    }
}

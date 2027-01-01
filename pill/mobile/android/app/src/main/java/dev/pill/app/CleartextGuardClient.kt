package dev.pill.app

import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import com.getcapacitor.Bridge
import com.getcapacitor.BridgeWebViewClient
import java.io.ByteArrayInputStream

/**
 * Capacitor's web view client, with two guards before it. A plain `http` request to anywhere but this phone itself is
 * answered here with an empty 403 and never leaves it. The network security config and the web view's mixed-content
 * setting refuse the same (and plain `ws`, which no client is asked about); a hub on the local network or the tailnet
 * is reached through [LoopbackHubBridge]. And a frame of the page never has an address opened in another app, nor the
 * sandbox host page without its policy ([SandboxedFrames]). Everything else goes to Capacitor as before.
 */
class CleartextGuardClient(bridge: Bridge) : BridgeWebViewClient(bridge) {
    override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
        val url = request.url
        if (!AllowedCleartextHosts.allowsWebView(url.scheme, url.host)) return refused()
        val response = super.shouldInterceptRequest(view, request) ?: return null
        if (url.path == SandboxedFrames.PAGE) response.responseHeaders = SandboxedFrames.headersFor(url.path, response.responseHeaders)
        return response
    }

    /**
     * True: the web view goes no further with it. Capacitor's own answer (`Bridge.launchIntent`) opens what it does not know
     * in another app and never looks at which frame asked, so it is asked about the page itself alone. The older call with
     * an address in place of a request is never made on the Android versions the app runs on (8.0 and later).
     */
    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
        if (!request.isForMainFrame) return !SandboxedFrames.mayLoad(request.url.scheme, request.url.path)
        return super.shouldOverrideUrlLoading(view, request)
    }

    private fun refused(): WebResourceResponse =
        WebResourceResponse("text/plain", "utf-8", 403, "Forbidden", emptyMap(), ByteArrayInputStream(ByteArray(0)))
}

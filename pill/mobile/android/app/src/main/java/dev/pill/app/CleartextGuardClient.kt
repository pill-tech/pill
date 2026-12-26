package dev.pill.app

import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import com.getcapacitor.Bridge
import com.getcapacitor.BridgeWebViewClient
import java.io.ByteArrayInputStream

/**
 * Capacitor's web view client, with one guard before it: a plain `http` request to anywhere but this phone itself is
 * answered here with an empty 403 and never leaves it. The network security config and the web view's mixed-content
 * setting refuse the same (and plain `ws`, which no client is asked about); a hub on the local network or the tailnet
 * is reached through [LoopbackHubBridge]. Everything else goes to Capacitor as before.
 */
class CleartextGuardClient(bridge: Bridge) : BridgeWebViewClient(bridge) {
    override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
        val url = request.url
        if (!AllowedCleartextHosts.allowsWebView(url.scheme, url.host)) return refused()
        return super.shouldInterceptRequest(view, request)
    }

    private fun refused(): WebResourceResponse =
        WebResourceResponse("text/plain", "utf-8", 403, "Forbidden", emptyMap(), ByteArrayInputStream(ByteArray(0)))
}

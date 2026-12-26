package dev.pill.app

import android.content.Intent
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.os.Build
import android.os.Bundle
import android.view.ActionMode
import android.view.Menu
import android.view.WindowManager
import android.webkit.WebSettings
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.content.ContextCompat
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import com.getcapacitor.BridgeActivity
import com.getcapacitor.ServerPath
import com.getcapacitor.plugin.WebView as CapacitorWebView
import dev.pill.app.share.ShareTargetActivity

/**
 * The keyboard overlays the WebView (the manifest's `adjustNothing`) from Android 11 on, where the IME's insets and its
 * animation reach the app whatever the window does. Before it, the compat animation reads the IME from the insets the
 * WebView is handed, which SystemBars empties under `adjustNothing`: there the window is resized above the keys instead.
 */
internal fun keyboardOverlaysWebView(sdk: Int): Boolean = sdk >= Build.VERSION_CODES.R

/**
 * The window's soft input mode for this release: its adjust part `adjustResize` where the keys cannot overlay
 * (deprecated from Android 11, the release from which it is never used here).
 */
@Suppress("DEPRECATION")
internal fun softInputModeFor(sdk: Int, declared: Int): Int =
    if (keyboardOverlaysWebView(sdk)) declared
    else (declared and WindowManager.LayoutParams.SOFT_INPUT_MASK_ADJUST.inv()) or WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE

class MainActivity : BridgeActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        // Before super.onCreate: the splash hands over to AppTheme.NoActionBar, and Capacitor builds its bridge (with
        // every registered plugin) inside super.onCreate.
        installSplashScreen()
        applyOrientationLock()
        // Before SystemBars reads it (its insets listener, set up in super.onCreate).
        window.setSoftInputMode(softInputModeFor(Build.VERSION.SDK_INT, window.attributes.softInputMode))
        registerPlugin(PillNativePlugin::class.java)
        // Debug builds only: the share sheet's visual preview, taken off the launch intent before the page could see it.
        val preview = if (BuildConfig.DEBUG) debugSharePreviewTheme(intent) else null
        if (BuildConfig.DEBUG && preview != null) intent = withoutLink(intent)
        // An in-app UI update in use: the first page loads from its folder. Capacitor would otherwise take any folder kept
        // in its own settings, and those can be written from the page.
        getSharedPreferences(CapacitorWebView.WEBVIEW_PREFS_NAME, MODE_PRIVATE).edit().remove(CapacitorWebView.CAP_SERVER_PATH).apply()
        PillOta.firstFolder(this)?.let { bridgeBuilder.setServerPath(ServerPath(ServerPath.PathType.BASE_PATH, it)) }
        super.onCreate(savedInstanceState)
        getBridge()?.let(PillOta::attach)
        if (BuildConfig.DEBUG && preview != null) openDebugSharePreview(preview)
        // The page is https://localhost and loads nothing in the clear but from this phone itself: a hub at
        // http://100.x.y.z:7420 (its web sockets too) is reached through LoopbackHubBridge, on 127.0.0.1, which
        // Chromium does not count as mixed content.
        getBridge()?.let { bridge ->
            bridge.setWebViewClient(CleartextGuardClient(bridge))
            bridge.webView.settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
        }
        // Until the page says, the theme it last gave (Pill's Dark before it ever has; the phone's own scheme when that
        // was System) dresses the bars and the ground, as iOS does from UserDefaults: a Light theme never opens on Dark
        // bars, and nothing flashes before the page paints.
        val light = savedAppearanceIsLight()
        val bars = if (light) SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT) else SystemBarStyle.dark(Color.TRANSPARENT)
        enableEdgeToEdge(statusBarStyle = bars, navigationBarStyle = bars)
        val ground = ContextCompat.getColor(this, if (light) R.color.pill_background_light else R.color.pill_background)
        window.setBackgroundDrawable(ColorDrawable(ground))
        getBridge()?.webView?.setBackgroundColor(ground)
        // No native focus rectangle over the page from a keyboard or D-pad (minSdk 26): the app draws no focus rings.
        getBridge()?.webView?.defaultFocusHighlightEnabled = false
        // Two fingers over an HTML file's sandboxed frame: its page keeps those touches, so the shell hands the pinch on.
        getBridge()?.webView?.let { FramePinchBridge(it).install() }
        PillNotifications.ensureChannels(this)
    }

    override fun onStart() {
        super.onStart()
        PillOta.enteredForeground(this)
    }

    override fun onStop() {
        super.onStop()
        PillOta.enteredBackground(this)
    }

    /** The page's items in the toolbar over selected words; `PillNative.setSelectionActions` says which. */
    internal val selectionToolbar = SelectionToolbar { PillNativePlugin.onSelectionAction(it) }

    private var selectionMode: ActionMode? = null

    override fun onActionModeStarted(mode: ActionMode?) {
        super.onActionModeStarted(mode)
        if (mode == null || mode.type != ActionMode.TYPE_FLOATING) return
        selectionMode = mode
        selectionToolbar.started(object : SelectionToolbar.Mode {
            override val menu: Menu get() = mode.menu
            override fun invalidate() = mode.invalidate()
            override fun finish() = mode.finish()
        })
    }

    override fun onActionModeFinished(mode: ActionMode?) {
        super.onActionModeFinished(mode)
        // An earlier one's end, told after the next has started, takes nothing from it.
        if (mode == null || mode !== selectionMode) return
        selectionMode = null
        selectionToolbar.finished()
    }

    private fun savedAppearanceIsLight(): Boolean {
        val prefs = getSharedPreferences(APPEARANCE_PREFS, MODE_PRIVATE)
        val night = (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES
        return appearanceIsLight(prefs.getString(APPEARANCE_MODE, null), prefs.getBoolean(APPEARANCE_FOLLOWS_SYSTEM, false), night)
    }

    override fun onNewIntent(intent: Intent) {
        // Debug builds only: the share sheet's visual preview, never forwarded to the page (`PillNativePlugin`).
        val preview = if (BuildConfig.DEBUG) debugSharePreviewTheme(intent) else null
        if (BuildConfig.DEBUG && preview != null) {
            super.onNewIntent(withoutLink(intent))
            openDebugSharePreview(preview)
            return
        }
        super.onNewIntent(intent)
    }

    /**
     * Debug builds only: `pill://debug-share-preview?theme=dark|light&state=several|one|saving|message|fifty|fifty-all|fifty-search|fifty-none|fifty-chosen` as its theme
     * (Dark when it is anything else) and state (`several` when it is not one of the five), or null for any other intent.
     * Release builds never call it (`BuildConfig.DEBUG`), and the page's link list never has it.
     */
    private fun debugSharePreviewTheme(intent: Intent?): Pair<String, String>? {
        if (!BuildConfig.DEBUG) return null
        val uri = runCatching { if (intent?.action == Intent.ACTION_VIEW) intent.data else null }.getOrNull() ?: return null
        if (!uri.scheme.equals("pill", ignoreCase = true) || !uri.host.equals(ShareTargetActivity.DEBUG_PREVIEW_HOST, ignoreCase = true)) return null
        val theme = if (runCatching { uri.getQueryParameter("theme") }.getOrNull()?.lowercase() == "light") "light" else "dark"
        val state = runCatching { uri.getQueryParameter("state") }.getOrNull()?.lowercase()?.takeIf { it in ShareTargetActivity.DEBUG_PREVIEW_STATES } ?: "several"
        return theme to state
    }

    /** The same intent with no link: what the plugin then reads opens nothing. */
    private fun withoutLink(intent: Intent): Intent = Intent(intent).setAction(Intent.ACTION_MAIN).setData(null)

    private fun openDebugSharePreview(preview: Pair<String, String>) {
        if (!BuildConfig.DEBUG) return
        startActivity(
            Intent(this, ShareTargetActivity::class.java)
                .putExtra(ShareTargetActivity.EXTRA_DEBUG_PREVIEW, preview.first)
                .putExtra(ShareTargetActivity.EXTRA_DEBUG_PREVIEW_STATE, preview.second),
        )
    }

    // The manifest keeps size and orientation changes here (no restart): a fold or unfold can turn phone into tablet.
    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        applyOrientationLock()
    }
}

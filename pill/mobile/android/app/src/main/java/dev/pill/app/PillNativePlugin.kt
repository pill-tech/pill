package dev.pill.app

import android.app.Activity
import android.app.KeyguardManager
import android.app.PendingIntent
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.drawable.ColorDrawable
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.PersistableBundle
import android.os.SystemClock
import android.provider.MediaStore
import android.net.Uri
import android.util.Base64
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.view.HapticFeedbackConstants
import android.view.View
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.ActivityResult
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricManager.Authenticators.BIOMETRIC_WEAK
import androidx.biometric.BiometricManager.Authenticators.DEVICE_CREDENTIAL
import androidx.biometric.BiometricPrompt
import androidx.browser.customtabs.CustomTabsClient
import androidx.browser.customtabs.CustomTabsIntent
import androidx.browser.customtabs.CustomTabsSession
import androidx.core.app.NotificationManagerCompat
import androidx.annotation.RequiresApi
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsAnimationCompat
import androidx.core.view.WindowInsetsCompat
import com.getcapacitor.JSArray
import com.getcapacitor.JSObject
import com.getcapacitor.PermissionState
import com.getcapacitor.Plugin
import com.getcapacitor.PluginCall
import com.getcapacitor.PluginMethod
import com.getcapacitor.WebViewListener
import com.getcapacitor.annotation.ActivityCallback
import com.getcapacitor.annotation.CapacitorPlugin
import com.getcapacitor.annotation.Permission
import com.getcapacitor.annotation.PermissionCallback
import dev.pill.app.share.SharePayloadStore
import dev.pill.app.widgets.PillWidgets
import dev.pill.app.widgets.WidgetDebug
import dev.pill.app.widgets.WidgetSnapshot
import java.io.File
import java.io.FileNotFoundException
import java.io.FileOutputStream
import java.io.IOException
import java.lang.ref.WeakReference
import java.net.HttpURLConnection
import java.net.URI
import java.net.URL
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToInt
import org.json.JSONObject

/**
 * What Android's system Back runs on the page (`shell/swipeBack.ts`, `NATIVE_BACK`): the app's one Back, the same a
 * swipe in from the edge takes. `true` when the page went back; anything else (no page yet, nowhere to go back to) is no.
 */
internal const val PAGE_BACK_JS =
    "(function(){try{return typeof window.pillNativeBack==='function'&&window.pillNativeBack()===true}catch(e){return false}})()"

/** Whether the page took a system Back, from what `evaluateJavascript` gave for `PAGE_BACK_JS`. */
internal fun pageTookBack(result: String?): Boolean = result == "true"

/** Where the page's last theme is kept for the next cold launch (as iOS keeps it in UserDefaults, `pill.appearance`). */
internal const val APPEARANCE_PREFS = "pill.appearance"
internal const val APPEARANCE_MODE = "mode"
internal const val APPEARANCE_FOLLOWS_SYSTEM = "followsSystem"
/** A palette's ground in Dark and in Light (`#RRGGBB`), as iOS keeps them; not there for Pill Default's. */
internal const val APPEARANCE_INK_GROUND = "inkGround"
internal const val APPEARANCE_PAPER_GROUND = "paperGround"

private val HEX_COLOR = Regex("#[0-9a-fA-F]{6}")

/** `#RRGGBB`, exactly, as an opaque color; null for anything else. */
internal fun parseHexColor(hex: String?): Int? =
    if (hex != null && HEX_COLOR.matches(hex)) (0xFF000000L or hex.substring(1).toLong(16)).toInt() else null

/**
 * A palette's two grounds from what the page said, Dark's then Light's, each null for Pill Default's. `ground` is the
 * page's now, in `mode`: a page that says it alone leaves the other mode Pill Default's. A color of any other shape is none.
 */
internal fun appearanceGrounds(mode: String, ground: String?, inkGround: String?, paperGround: String?): Pair<String?, String?> {
    fun of(own: String, said: String?) = listOf(ground.takeIf { mode == own }, said).firstOrNull { parseHexColor(it) != null }
    return of("ink", inkGround) to of("paper", paperGround)
}

/** The ground behind the page, Light or Dark: the palette's kept, else Pill Default's. */
internal fun appearanceBackground(light: Boolean, inkGround: String?, paperGround: String?, defaultDark: Int, defaultLight: Int): Int =
    parseHexColor(if (light) paperGround else inkGround) ?: if (light) defaultLight else defaultDark

/** The same, from what is kept on this phone: read before the page loads, and by every repaint after. */
internal fun chromeBackground(context: Context, light: Boolean): Int {
    val prefs = context.getSharedPreferences(APPEARANCE_PREFS, Context.MODE_PRIVATE)
    return appearanceBackground(
        light,
        prefs.getString(APPEARANCE_INK_GROUND, null),
        prefs.getString(APPEARANCE_PAPER_GROUND, null),
        ContextCompat.getColor(context, R.color.pill_background),
        ContextCompat.getColor(context, R.color.pill_background_light),
    )
}

/**
 * Whether the app's own chrome is drawn Light before the page says: the theme it last gave (`paper` Light, `ink` Dark),
 * or the phone's own scheme when that theme was System. Pill's Dark until the page has ever said.
 */
internal fun appearanceIsLight(mode: String?, followsSystem: Boolean, systemNight: Boolean): Boolean = when {
    mode != "ink" && mode != "paper" -> false
    followsSystem -> !systemNight
    else -> mode == "paper"
}

/** WCAG's relative luminance of an opaque color, 0 to 1. */
private fun luminance(color: Int): Double {
    fun linear(shift: Int): Double {
        val c = ((color shr shift) and 0xFF) / 255.0
        return if (c <= 0.04045) c / 12.92 else ((c + 0.055) / 1.055).pow(2.4)
    }
    return 0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
}

/** WCAG's contrast ratio of two opaque colors. */
private fun contrast(a: Int, b: Int): Double {
    val (x, y) = luminance(a) to luminance(b)
    return (max(x, y) + 0.05) / (min(x, y) + 0.05)
}

/** Each theme's own ink, Light's and Dark's, as `appearance/color.ts`'s `INK`: the two are kept the same. */
private const val INK_ON_LIGHT = 0xFF121311.toInt()
private const val INK_ON_DARK = 0xFFF4F4F1.toInt()

/**
 * Whether the bars' icons are the dark ones over `ground`: the theme's own (dark on Light, white on Dark), unless its ink
 * would not read there (under 3:1, the measure of the page's `toneOf` in `appearance/color.ts`, so the bars and the page
 * agree on every ground): a member's own theme can be dark for Light. The page says the readable mode itself, except on
 * System, where it says the phone's scheme. iOS must leave the bar to that scheme then, as pinning it would hide it from
 * the page; these icons are apart from the web view's.
 */
internal fun barIconsDark(light: Boolean, ground: Int): Boolean =
    if (light) contrast(INK_ON_LIGHT, ground) >= 3.0 else contrast(INK_ON_DARK, ground) < 3.0

/**
 * The status and navigation bars' icons, and the window and web view behind the page, for a Light or Dark theme, on the
 * ground kept (`chromeBackground`). Main thread only.
 */
internal fun paintChrome(activity: Activity, webView: WebView?, light: Boolean) {
    val win = activity.window
    val controller = WindowCompat.getInsetsController(win, win.decorView)
    val bg = chromeBackground(activity, light)
    val darkIcons = barIconsDark(light, bg)
    controller.isAppearanceLightStatusBars = darkIcons
    controller.isAppearanceLightNavigationBars = darkIcons
    win.setBackgroundDrawable(ColorDrawable(bg))
    win.decorView.setBackgroundColor(bg)
    webView?.setBackgroundColor(bg)
}

/** The keyboard's own animation length in ms, for the page to slide with it: 0 to 1000 (as iOS clamps it). */
internal fun imeDurationMs(raw: Long): Int = raw.coerceIn(0L, 1000L).toInt()

/** How long an IME animation may sit prepared but unstarted before it is taken as cancelled (Android 11). */
internal const val IME_START_GRACE_MS = 500L

/**
 * The keyboard's animation as the plugin follows it, apart from the views it reads (so each step is unit-tested): one
 * is running (`animating`, which mutes the insets listener), it reached `onStart` (`started`), and the one fallback
 * that lets go of an animation cancelled before it starts (Android 11 can drop one with no start or end).
 *
 * The fallback is a single runnable, taken off at every step before anything else: an earlier animation's fallback
 * can never fire between a later one's `onPrepare` and `onStart` and have the page told its end with no length. Each
 * step names its animation (the same object from prepare to end): an earlier one's late end never lets go of a later
 * one still under way.
 */
internal class ImeAnimationLatch(
    private val post: (Runnable, Long) -> Unit,
    private val unpost: (Runnable) -> Unit,
    /** The keys' rest read and told with no length (the fallback's, once an animation is taken as cancelled). */
    private val settle: () -> Unit,
) {
    var animating = false
        private set
    var started = false
        private set
    private var current: Any? = null

    private val fallback = Runnable {
        if (animating && !started) {
            animating = false
            current = null
            settle()
        }
    }

    /** `onPrepare`: the keys are about to move; the insets listener is muted until this one starts, ends or lapses. */
    fun prepare(animation: Any) {
        unpost(fallback)
        current = animation
        animating = true
        started = false
        post(fallback, IME_START_GRACE_MS)
    }

    /** `onStart`: true when the page is to be told where the keys are going, with this animation's length. */
    fun start(animation: Any): Boolean {
        if (current != null && animation !== current) return false
        unpost(fallback)
        current = animation
        animating = true
        started = true
        return true
    }

    /** `onEnd`: true when the page is to be told where the keys came to rest (an earlier one's end changes nothing). */
    fun end(animation: Any): Boolean {
        if (animation !== current) return false
        unpost(fallback)
        current = null
        animating = false
        started = false
        return true
    }
}

/** A ticket's path on the hub (`file_stream.rs`), under whatever path the hub is served from. */
private val STREAM_PATH = Regex("/files/stream/[0-9a-f]+$")
/** Characters a saved file's name never keeps: controls, and bidi overrides (a name that reads backwards). */
private val NAME_DROP = Regex("[\\u0000-\\u001f\\u007f-\\u009f\\u200e\\u200f\\u202a-\\u202e\\u2066-\\u2069]")
private val NAME_SWAP = Regex("[<>:\"|?*]")
private val MIME = Regex("^[a-z0-9][a-z0-9.+-]*/[a-z0-9][a-z0-9.+-]*$")
internal const val MAX_NAME_CHARS = 180
internal const val MAX_NAME_BYTES = 240

/**
 * The hub's file address (`/files/stream/<ticket>`) over https, or over plain http only to a host
 * [AllowedCleartextHosts] allows (this machine, the local network, the tailnet), with no user, query or fragment and
 * no dot segments: null for anything else. The web side checks the same (`isStreamFileUrl` in `platform/native.ts`).
 * A plain one is fetched through [LoopbackHubBridge], which holds to the same allowlist; `fetchTo` puts every redirect
 * through this too.
 */
internal fun streamUrl(text: String?): URL? {
    if (text == null || text.length > 4096) return null
    val uri = runCatching { URI(text) }.getOrNull() ?: return null
    val scheme = uri.scheme?.lowercase()
    if (scheme != "https" && scheme != "http") return null
    if (uri.host.isNullOrEmpty() || uri.rawUserInfo != null || uri.rawQuery != null || uri.rawFragment != null) return null
    if (scheme == "http" && !AllowedCleartextHosts.isAllowed(uri.host)) return null
    val path = uri.rawPath ?: return null
    if (path.split('/').any { it == ".." || it == "." } || !STREAM_PATH.containsMatchIn(path)) return null
    return runCatching { uri.toURL() }.getOrNull()
}

/** Same scheme, host and port. */
internal fun sameOrigin(a: URL, b: URL): Boolean =
    a.protocol.equals(b.protocol, ignoreCase = true) && a.host.equals(b.host, ignoreCase = true) &&
        (if (a.port == -1) a.defaultPort else a.port) == (if (b.port == -1) b.defaultPort else b.port)

/**
 * A file's name as it is saved, as `cleanFileName` in `platform/native.ts`: its last part only, no control or bidi
 * characters, `_` for what Windows refuses, no leading dot, at most `MAX_NAME_CHARS` characters and `MAX_NAME_BYTES`
 * UTF-8 bytes with its ending kept; `file` when nothing is left.
 */
internal fun cleanFileName(raw: String?): String {
    val last = (raw ?: "").split('/', '\\').lastOrNull { it.isNotBlank() } ?: ""
    var out = last.replace(NAME_DROP, "").replace(NAME_SWAP, "_").trim().trimStart('.', ' ', '\t')
    val dot = out.lastIndexOf('.')
    val ext = if (dot > 0 && out.length - dot <= 16) out.substring(dot) else ""
    var stem = out.substring(0, out.length - ext.length)
    fun over() = (stem + ext).codePointCount(0, (stem + ext).length) > MAX_NAME_CHARS || (stem + ext).toByteArray(Charsets.UTF_8).size > MAX_NAME_BYTES
    while (stem.isNotEmpty() && over()) {
        val cut = if (stem.length >= 2 && Character.isSurrogatePair(stem[stem.length - 2], stem[stem.length - 1])) 2 else 1
        stem = stem.substring(0, stem.length - cut)
    }
    out = stem + ext
    return out.ifEmpty { "file" }
}

/** A type the page gave, when it is one (parameters dropped); else plain bytes. */
internal fun cleanMime(raw: String?): String {
    val base = raw?.substringBefore(';')?.trim()?.lowercase() ?: ""
    return if (MIME.matches(base)) base else "application/octet-stream"
}

/**
 * The type a saved file is shared as: the file's own (`shareMime`) where the page says one, since it saves as plain bytes
 * what Downloads would rename for its type and a share never renames; else the type it is saved as.
 */
internal fun shareMimeOf(raw: String?, mime: String): String = if (raw == null) mime else cleanMime(raw)

/**
 * `PillNative`: the native half of `platform/native.ts`. Method names, arguments and result keys follow the table in
 * `pill/mobile/README.md` exactly. Every method resolves with an object; errors reject.
 */
@CapacitorPlugin(
    name = "PillNative",
    permissions = [
        // Plain strings: POST_NOTIFICATIONS is an API 33 constant and minSdk is 26.
        Permission(alias = PillNativePlugin.NOTIFICATIONS, strings = ["android.permission.POST_NOTIFICATIONS"]),
        Permission(alias = PillNativePlugin.CAMERA, strings = ["android.permission.CAMERA"]),
        Permission(alias = PillNativePlugin.MICROPHONE, strings = ["android.permission.RECORD_AUDIO"]),
    ],
)
class PillNativePlugin : Plugin() {
    private val vault by lazy { KeystoreVault.get(context) }

    /** The link the app was launched with, handed out once by `appUrlOpen`. */
    @Volatile private var launchUrl: String? = null
    /** BridgeActivity replays the launch intent through onNewIntent; that one is the launch link, not an event. */
    private var launchIntent: Intent? = null
    @Volatile private var keyboardInsetCss = 0

    /** Saves being written a piece at a time (`fileSaveBegin` … `fileSaveFinish`), by id; written on `fileIo` only. */
    private val fileSaves = ConcurrentHashMap<String, FileSave>()
    private val fileIo: ExecutorService = Executors.newSingleThreadExecutor()
    /** Fetches from the hub's address, apart from `fileIo`: a slow one never holds up another save's pieces or abort. */
    private val fileFetch: ExecutorService = Executors.newFixedThreadPool(2)
    /** A saved file's share sheet is up: a second waits its turn as `BUSY`, never stacked on it. */
    private val fileShareInFlight = AtomicBoolean(false)
    /** The folders `fileSaveFromUrl` is fetching into: never swept from under a long fetch. */
    private val activeFetches: MutableSet<String> = ConcurrentHashMap.newKeySet()

    /** A file being saved, in a folder of its own under `cacheDir/pill-downloads/<id>/`. */
    private class FileSave(val id: String, val dir: File, val file: File, val name: String, val mime: String, val shareMime: String, val size: Long) {
        val out = FileOutputStream(file)
        var written = 0L
        /** When a piece last reached it (`sweepDownloads` lets go of one idle for `IDLE_MS`). */
        @Volatile var lastTouch = System.currentTimeMillis()

        fun discard() {
            runCatching { out.close() }
            dir.deleteRecursively()
        }
    }

    override fun load() {
        instance = WeakReference(this)
        val launch = activity.intent
        launchIntent = launch
        // Reopened from Recents, the activity gets its old launch intent again: not a new link or share.
        if (launch != null && (launch.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) == 0) {
            // A sign-in's return, come after the app that waited for it was gone: nobody's now, and never the page's link.
            // One begun in the browser goes back to its tab there.
            launchUrl = linkFrom(launch)?.takeUnless { OauthLink.isReturn(it) }
            linkFrom(launch)?.let(OauthLink::browsers)?.let { link -> main.post { giveBack(link) } }
            // DEBUG only: the widget gallery opens natively, never as a link for the page (no-op in release).
            if (WidgetDebug.open(context, launchUrl)) launchUrl = null
        }
        watchKeyboard()
        // Files a save left behind (the app killed mid-save, a share never read): gone after an hour. So are files
        // "Share to Pill" staged that the page never took (`shareFileRelease` lets them go at once otherwise).
        fileIo.execute {
            sweepDownloads()
            // The waiting share's own batch is kept a day: Pill may take it long after it was made.
            val waiting = runCatching { SharePayloadStore.waitingBatch(vault.get(KeystoreVault.SHARE_PENDING)) }.getOrDefault(emptySet())
            runCatching { SharePayloadStore.sweep(shareInbox, System.currentTimeMillis(), waiting) }
        }
        // Android's system Back goes to the page first, and a periodic wake catches up in the back (Mobile M7A).
        activity.onBackPressedDispatcher.addCallback(activity, systemBack)
        // A new page in the old one's place (a reload too, not a route the app changes itself): its sign-in goes with it.
        // Added once the bridge is made: making it replaces the listeners added while its plugins load.
        main.post {
            bridge.addWebViewListener(object : WebViewListener() {
                override fun onPageStarted(webView: WebView) {
                    signInPageLeft()
                    offstageLeft()
                    offerSelectionActions(SelectionActions.NONE)
                }

                override fun onRenderProcessGone(webView: WebView, detail: RenderProcessGoneDetail): Boolean {
                    signInPageLeft()
                    offstageLeft()
                    offerSelectionActions(SelectionActions.NONE)
                    return false
                }
            })
        }
        BackgroundSync.schedule(context)
    }

    /**
     * Android's system Back (the edge gesture or the button) is the page's first: a sheet closed, or back a screen, or
     * up to the screen above, or out to the drawer. With nowhere to go back to, the app goes to the back as Back does
     * from a root screen, still running (its line and copy kept), never finished on the first swipe.
     */
    private val systemBack = object : OnBackPressedCallback(true) {
        override fun handleOnBackPressed() {
            val web = getBridge()?.webView
            if (web == null) {
                activity.moveTaskToBack(true)
                return
            }
            web.evaluateJavascript(PAGE_BACK_JS) { result -> if (!pageTookBack(result)) activity.moveTaskToBack(true) }
        }
    }

    /**
     * An app switch is often back in seconds: the page's timers (its line's keepalive, its saves) keep running while the
     * process lives, so the line stays up and what it hears is saved. Capacitor's bridge leaves them running; this holds
     * it so whatever paused them.
     */
    override fun handleOnPause() {
        super.handleOnPause()
        getBridge()?.webView?.resumeTimers()
        inFront = false
        signIn?.latch?.paused()
    }

    override fun handleOnDestroy() {
        super.handleOnDestroy()
        signInPageLeft()
        offstageLeft()
        offerSelectionActions(SelectionActions.NONE)
    }

    override fun handleOnNewIntent(intent: Intent) {
        super.handleOnNewIntent(intent)
        if (intent === launchIntent) {
            launchIntent = null
            return
        }
        val url = linkFrom(intent) ?: return
        if (OauthLink.isReturn(url)) return signInReturned(url)
        if (WidgetDebug.open(context, url)) return
        // Kept until a listener is added, so a link that arrives while the page reloads is not lost.
        notifyListeners("appUrlOpen", JSObject().put("url", url), true)
    }

    /** This activity is the one in front (resumed). Main thread only. */
    private var inFront = false

    /** The activity was stopped (another app, the Home Screen, the screen off) since it was last in front. Main thread only. */
    private var didStop = false

    /** Put away: the page is told at once, as its web view may say nothing. Not when only paused, with the shade over it. */
    override fun handleOnStop() {
        super.handleOnStop()
        didStop = true
        inFront = false
        notifyListeners("background", JSObject())
        offstageLeft()
    }

    /**
     * Back in front: the page wakes its copy at once (`platform.onResume` -> `Pill.resumed`), not on `visibilitychange`
     * alone. `fromBackground` false when it was only paused (a system dialog or the shade over it), never stopped.
     */
    override fun handleOnResume() {
        super.handleOnResume()
        inFront = true
        val fromBackground = didStop
        didStop = false
        notifyListeners("resume", JSObject().put("fromBackground", fromBackground))
        signIn?.latch?.resumed()
    }

    /**
     * The URL an intent carries: a VIEW link as is. What other apps share goes to `share.ShareTargetActivity`, which
     * keeps it and opens this activity on `pill://share`; MainActivity takes no SEND itself any more.
     */
    private fun linkFrom(intent: Intent): String? = runCatching {
        // Another app's intent can carry extras that fail to unparcel (below API 33 that throws on first read).
        if (intent.action == Intent.ACTION_VIEW) intent.dataString else null
    }.getOrNull()

    // ------------------------------------------------------------------------------------------------- vault

    @PluginMethod
    fun vaultGet(call: PluginCall) {
        val key = webKey(call) ?: return
        val value = vault.get(key)
        call.resolve(JSObject().put("value", value ?: JSONObject.NULL))
    }

    @PluginMethod
    fun vaultSet(call: PluginCall) {
        val key = webKey(call) ?: return
        val value = call.getString("value") ?: return call.reject("value must be a string")
        if (value.length > MAX_VAULT_VALUE) return call.reject("value is too large")
        try {
            vault.set(key, value)
            call.resolve(JSObject())
        } catch (e: Exception) {
            call.reject("Could not save to the vault", e)
        }
    }

    @PluginMethod
    fun vaultDelete(call: PluginCall) {
        val key = webKey(call) ?: return
        vault.delete(key)
        // Signed out: the projects "Share to Pill" offered are this pairing's, and go with it, as does a share still
        // waiting with its staged files.
        if (key == HUB_TOKEN_KEY) {
            runCatching { vault.delete(KeystoreVault.SHARE_TARGETS) }
            runCatching { vault.delete(KeystoreVault.SHARE_RECENTS) }
            forgetShareIcons()
            forgetPendingShare()
            // And a widget's Dictate not taken yet: this pairing's too.
            runCatching { vault.delete(KeystoreVault.SHARE_INTENT) }
        }
        call.resolve(JSObject())
    }

    /** A key the web may use: well formed and outside the native-only `push.*`, `qa.*` and `share.*`. */
    private fun webKey(call: PluginCall): String? {
        val key = call.getString("key")
        if (key == null || !KeystoreVault.isValidKey(key)) {
            call.reject("key must match ^[a-z0-9._-]{1,64}$")
            return null
        }
        if (KeystoreVault.isNativeOnly(key)) {
            call.reject("key is reserved for the app")
            return null
        }
        return key
    }

    // -------------------------------------------------------------------------------------------------- push

    @PluginMethod
    fun pushPermission(call: PluginCall) {
        val request = call.getBoolean("request", false) ?: false
        val state = notificationState()
        if (!request || state != "prompt" || Build.VERSION.SDK_INT < 33) {
            call.resolve(JSObject().put("state", state))
            return
        }
        requestPermissionForAlias(NOTIFICATIONS, call, "pushPermissionResult")
    }

    @PermissionCallback
    private fun pushPermissionResult(call: PluginCall) {
        call.resolve(JSObject().put("state", notificationState()))
    }

    private fun notificationState(): String {
        val enabled = NotificationManagerCompat.from(context).areNotificationsEnabled()
        if (Build.VERSION.SDK_INT < 33) return if (enabled) "granted" else "denied"
        return when (val s = stateOf(NOTIFICATIONS)) {
            "granted" -> if (enabled) "granted" else "denied"
            else -> s
        }
    }

    @PluginMethod
    fun pushRegister(call: PluginCall) {
        val hubId = call.getString("hubId")
        val deviceId = call.getString("deviceId")
        if (hubId == null || deviceId == null || !PushCrypto.isContextId(hubId) || !PushCrypto.isContextId(deviceId)) {
            call.reject("hubId and deviceId must be 1-128 printable ASCII characters")
            return
        }
        if (!FlavorPush.available(context)) {
            call.reject("Push is not set up in this build", "UNAVAILABLE")
            return
        }
        val pk: ByteArray = try {
            // Made on first use and kept sealed in the vault; only the public half ever leaves the device.
            val sk = vault.get(KeystoreVault.PUSH_SK)
                ?.let { runCatching { PushCrypto.fromBase64Url(it) }.getOrNull() }
                ?.takeIf { it.size == 32 }
                ?: PushCrypto.generatePrivateKey().also { vault.set(KeystoreVault.PUSH_SK, PushCrypto.toBase64Url(it)) }
            // Replies typed for the hub paired before go to no other.
            if (QuickReplyQueue.wipesOnPair(vault.get(KeystoreVault.PUSH_HUB_ID), hubId)) QuickReplyQueue(vault).clear()
            vault.set(KeystoreVault.PUSH_HUB_ID, hubId)
            vault.set(KeystoreVault.PUSH_DEVICE_ID, deviceId)
            PushCrypto.publicKeyOf(sk)
        } catch (e: Exception) {
            call.reject("Could not set up the push key", e)
            return
        }
        try {
            FlavorPush.register { token, error ->
                if (token.isNullOrEmpty()) {
                    call.reject("Could not get a push token", error)
                    return@register
                }
                runCatching { vault.set(KeystoreVault.PUSH_TOKEN, token) }
                call.resolve(
                    JSObject()
                        .put("provider", "fcm")
                        .put("token", token)
                        .put("environment", JSONObject.NULL)
                        .put("pushPub", PushCrypto.toBase64Url(pk))
                        .put("pushKeyId", PushCrypto.pushKeyId(pk)),
                )
            }
        } catch (e: Exception) {
            call.reject("Push is not available", "UNAVAILABLE", e)
        }
    }

    @PluginMethod
    fun pushUnregister(call: PluginCall) {
        for (k in listOf(KeystoreVault.PUSH_SK, KeystoreVault.PUSH_HUB_ID, KeystoreVault.PUSH_DEVICE_ID, KeystoreVault.PUSH_TOKEN)) {
            vault.delete(k)
        }
        // Unpaired: replies waiting for the hub go with it.
        QuickReplyQueue(vault).clear()
        if (!FlavorPush.available(context)) {
            call.resolve(JSObject())
            return
        }
        try {
            FlavorPush.unregister { call.resolve(JSObject()) }
        } catch (_: Exception) {
            call.resolve(JSObject())
        }
    }

    /** Called by the play build's FCM service when the token rotates; the web re-registers with the hub. */
    internal fun emitPushToken(token: String) {
        notifyListeners("pushToken", JSObject().put("token", token))
    }

    @PluginMethod
    fun quickAnswersTake(call: PluginCall) {
        val answers = JSArray()
        for (a in QuickAnswerQueue(vault).takeAll()) {
            answers.put(JSObject().put("askId", a.askId).put("value", a.value).put("at", a.at))
        }
        call.resolve(JSObject().put("answers", answers))
    }

    /**
     * The replies typed on the lock screen for the paired hub and not yet with it, oldest first, each with its `hubId`.
     * Read, not taken: each stays until [quickRepliesDone] names it. Any typed for another hub is let go of, never read.
     */
    @PluginMethod
    fun quickRepliesRead(call: PluginCall) {
        val replies = JSArray()
        try {
            for (r in QuickReplyQueue(vault).forHub(vault.get(KeystoreVault.PUSH_HUB_ID))) replies.put(QuickReplyQueue.toJson(r))
        } catch (e: Exception) {
            return call.reject("The replies could not be read", "KEYSTORE", e)
        }
        call.resolve(JSObject().put("replies", replies))
    }

    /**
     * The hub has these replies (`sent`), or refused them for good (`refused`): off the device, and the notification
     * each was typed on put right ([QuickReplyRelay]).
     */
    @PluginMethod
    fun quickRepliesDone(call: PluginCall) {
        fun ids(key: String): List<String> {
            val arr = call.getArray(key) ?: return emptyList()
            return (0 until arr.length()).mapNotNull { arr.opt(it) as? String }.filter(QuickReplyQueue::isClientMsgId).take(QuickReplyQueue.MAX)
        }
        val sent = ids("sent")
        val refused = ids("refused")
        try {
            QuickReplyQueue(vault).remove(sent + refused)
        } catch (e: Exception) {
            return call.reject("The replies could not be let go of", "KEYSTORE", e)
        }
        QuickReplyRelay.settle(sent, refused)
        call.resolve(JSObject())
    }

    /** A reply typed on the lock screen waits: the page reads the replies. */
    internal fun emitQuickReply() {
        notifyListeners("quickReply", JSObject())
    }

    @PluginMethod
    fun notifyLocal(call: PluginCall) {
        val title = call.getString("title") ?: return call.reject("title must be a string")
        val body = call.getString("body") ?: ""
        val tag = call.getString("tag")?.takeIf { it.isNotEmpty() && it.length <= 64 }
        val shown = PillNotifications.showLocal(context, title, body, call.getString("deepLink"), tag)
        call.resolve(JSObject().put("shown", shown))
    }

    // -------------------------------------------------------------------------------------------- biometrics

    @PluginMethod
    fun biometricsAvailable(call: PluginCall) {
        val kind = if (BiometricManager.from(context).canAuthenticate(BIOMETRIC_WEAK) != BiometricManager.BIOMETRIC_SUCCESS) {
            "none"
        } else {
            // Android does not say which biometric is enrolled; name the hardware, fingerprint first.
            val pm = context.packageManager
            when {
                pm.hasSystemFeature(PackageManager.FEATURE_FINGERPRINT) -> "fingerprint"
                Build.VERSION.SDK_INT >= 29 && pm.hasSystemFeature(PackageManager.FEATURE_FACE) -> "face"
                Build.VERSION.SDK_INT >= 29 && pm.hasSystemFeature(PackageManager.FEATURE_IRIS) -> "iris"
                else -> "fingerprint"
            }
        }
        // Whether the device can prove its owner at all (a PIN, pattern or password at least): App lock stays shut
        // while it can, whatever the biometric's state.
        val secure = (context.getSystemService(Context.KEYGUARD_SERVICE) as? KeyguardManager)?.isDeviceSecure ?: true
        call.resolve(JSObject().put("kind", kind).put("secure", secure))
    }

    @PluginMethod
    fun biometricsAuthenticate(call: PluginCall) {
        val reason = call.getString("reason") ?: ""
        // The device credential behind the biometric on every supported version (androidx shows the system's own
        // credential screen below Android 10), so a biometric locked out, removed or broken still opens with the PIN.
        val authenticators = BIOMETRIC_WEAK or DEVICE_CREDENTIAL
        if (BiometricManager.from(context).canAuthenticate(authenticators) != BiometricManager.BIOMETRIC_SUCCESS) {
            call.resolve(JSObject().put("ok", false))
            return
        }
        val done = AtomicBoolean(false)
        fun finish(ok: Boolean) {
            if (done.compareAndSet(false, true)) call.resolve(JSObject().put("ok", ok))
        }
        val act = activity
        act.runOnUiThread {
            // BiometricPrompt drops a prompt asked for after the state is saved (the app already going to the back), and
            // never calls back: answered no here, so the Unlock button never waits forever.
            if (act.isFinishing || act.isDestroyed || act.supportFragmentManager.isStateSaved) {
                finish(false)
                return@runOnUiThread
            }
            try {
                val prompt = BiometricPrompt(
                    act,
                    ContextCompat.getMainExecutor(act),
                    object : BiometricPrompt.AuthenticationCallback() {
                        override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) = finish(true)
                        override fun onAuthenticationError(errorCode: Int, errString: CharSequence) = finish(false)
                        // onAuthenticationFailed: a finger or face that did not match; the prompt stays up to retry.
                    },
                )
                val info = BiometricPrompt.PromptInfo.Builder()
                    .setTitle(act.getString(R.string.biometric_title))
                    .apply { if (reason.isNotEmpty()) setSubtitle(reason) }
                    .apply { if (authenticators == BIOMETRIC_WEAK) setNegativeButtonText(act.getString(R.string.biometric_cancel)) }
                    .setAllowedAuthenticators(authenticators)
                    .build()
                prompt.authenticate(info)
            } catch (_: Exception) {
                finish(false)
            }
        }
    }

    // ---------------------------------------------------------------------------------------------- QR scan

    @PluginMethod
    fun qrScan(call: PluginCall) {
        if (getPermissionState(CAMERA) == PermissionState.GRANTED) {
            launchQrScan(call)
        } else {
            requestPermissionForAlias(CAMERA, call, "cameraPermissionResult")
        }
    }

    @PermissionCallback
    private fun cameraPermissionResult(call: PluginCall) {
        if (getPermissionState(CAMERA) == PermissionState.GRANTED) {
            launchQrScan(call)
        } else {
            call.reject("Camera access is off", "PERMISSION_DENIED")
        }
    }

    private fun launchQrScan(call: PluginCall) {
        startActivityForResult(call, Intent(context, QrScanActivity::class.java), "qrScanResult")
    }

    @ActivityCallback
    private fun qrScanResult(call: PluginCall?, result: ActivityResult) {
        if (call == null) return
        val text = if (result.resultCode == Activity.RESULT_OK) result.data?.getStringExtra(QrScanActivity.EXTRA_TEXT) else null
        call.resolve(JSObject().put("text", text ?: JSONObject.NULL))
    }

    // ---------------------------------------------------------------------------------------------- haptics

    @PluginMethod
    fun hapticsImpact(call: PluginCall) {
        val style = call.getString("style") ?: "medium"
        if (style !in setOf("light", "medium", "heavy")) return call.reject("style must be light, medium or heavy")
        if (Build.VERSION.SDK_INT >= 29) {
            // The Vibrator is thread-safe: played here, on the plugin's own thread, with no hop to main.
            vibrate(
                when (style) {
                    "light" -> VibrationEffect.EFFECT_TICK
                    "heavy" -> VibrationEffect.EFFECT_HEAVY_CLICK
                    else -> VibrationEffect.EFFECT_CLICK
                },
            )
            return call.resolve(JSObject())
        }
        onMain {
            haptic(
                when (style) {
                    "light" -> HapticFeedbackConstants.KEYBOARD_TAP
                    "heavy" -> HapticFeedbackConstants.LONG_PRESS
                    else -> HapticFeedbackConstants.VIRTUAL_KEY
                },
            )
            call.resolve(JSObject())
        }
    }

    @PluginMethod
    fun hapticsNotify(call: PluginCall) {
        val type = call.getString("type") ?: ""
        if (type !in setOf("success", "warning", "error")) return call.reject("type must be success, warning or error")
        // A warning is the Vibrator's (thread-safe): played here, on the plugin's own thread, with no hop to main.
        if (Build.VERSION.SDK_INT >= 29 && type == "warning") {
            vibrate(VibrationEffect.EFFECT_DOUBLE_CLICK)
            return call.resolve(JSObject())
        }
        onMain {
            when {
                Build.VERSION.SDK_INT >= 30 && type == "success" -> haptic(HapticFeedbackConstants.CONFIRM)
                Build.VERSION.SDK_INT >= 30 && type == "error" -> haptic(HapticFeedbackConstants.REJECT)
                type == "success" -> haptic(HapticFeedbackConstants.VIRTUAL_KEY)
                else -> haptic(HapticFeedbackConstants.LONG_PRESS)
            }
            call.resolve(JSObject())
        }
    }

    /** A selection tick (a detent, a picked option): the lightest tick the device plays, on the WebView's own view. */
    @PluginMethod
    fun hapticsSelection(call: PluginCall) {
        onMain {
            haptic(HapticFeedbackConstants.CLOCK_TICK)
            call.resolve(JSObject())
        }
    }

    /**
     * Runs a view haptic (`performHapticFeedback`, which must be on the main thread) at once when already there, else
     * posted to the main Looper. Capacitor calls a plugin method on its own `CapacitorPlugins` thread, so a call from
     * the web nearly always takes the post: only the Vibrator's haptics (API 29+, thread-safe) skip it, played where
     * they are called.
     */
    private fun onMain(work: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) work() else bridge.executeOnMainThread { work() }
    }

    private fun haptic(constant: Int) {
        val view: View = bridge.webView ?: return
        view.performHapticFeedback(constant)
    }

    private fun vibrate(effect: Int) {
        if (Build.VERSION.SDK_INT < 29) return
        val vibrator: Vibrator? = if (Build.VERSION.SDK_INT >= 31) {
            context.getSystemService(VibratorManager::class.java)?.defaultVibrator
        } else {
            @Suppress("DEPRECATION")
            context.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator
        }
        if (vibrator?.hasVibrator() == true) vibrator.vibrate(VibrationEffect.createPredefined(effect))
    }

    // ------------------------------------------------------------------------------------------------ share

    @PluginMethod
    fun shareOut(call: PluginCall) {
        val title = call.getString("title")?.takeIf { it.isNotEmpty() }
        val text = call.getString("text")?.takeIf { it.isNotEmpty() }
        val url = call.getString("url")?.takeIf { it.isNotEmpty() }
        val body = listOfNotNull(text, url).joinToString("\n").ifEmpty { title }
            ?: return call.reject("Nothing to share")
        val send = Intent(Intent.ACTION_SEND).apply {
            type = "text/plain"
            putExtra(Intent.EXTRA_TEXT, body)
            if (title != null) {
                putExtra(Intent.EXTRA_SUBJECT, title)
                putExtra(Intent.EXTRA_TITLE, title)
            }
        }
        ShareChosenReceiver.chosen = false
        // Mutable so the system can add the chosen target; explicit, so nothing else can receive it.
        val chosenFlags = PendingIntent.FLAG_UPDATE_CURRENT or (if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
        val chosen = PendingIntent.getBroadcast(context, 0, Intent(context, ShareChosenReceiver::class.java), chosenFlags)
        startActivityForResult(call, Intent.createChooser(send, title, chosen.intentSender), "shareResult")
    }

    @ActivityCallback
    private fun shareResult(call: PluginCall?, @Suppress("UNUSED_PARAMETER") result: ActivityResult) {
        if (call == null) return
        // The chooser reports "cancelled" either way; the target-chosen broadcast may land just after it.
        Handler(Looper.getMainLooper()).postDelayed({
            call.resolve(JSObject().put("completed", ShareChosenReceiver.chosen))
        }, 300)
    }

    /**
     * What another app shared in ("Share to Pill", `share.ShareTargetActivity`), taken once: its words, where the
     * person sent it, and the files staged for it (each read with `shareFileReadChunk`, let go with `shareFileRelease`).
     */
    @PluginMethod
    fun getPendingShare(call: PluginCall) {
        val stored = runCatching { vault.get(KeystoreVault.SHARE_PENDING) }.getOrNull()
        runCatching { vault.delete(KeystoreVault.SHARE_PENDING) }
        val share = SharePayloadStore.Pending.parse(stored)?.let { JSObject(it.toJson().toString()) }
        call.resolve(JSObject().put("share", share ?: JSONObject.NULL))
    }

    /** One piece of a staged file, as base64: at most 512 KiB from `offset`, with whether it is the last and the size. */
    @PluginMethod
    fun shareFileReadChunk(call: PluginCall) {
        val batchId = call.getString("batchId")
        val id = call.getString("id")
        // Whatever number type the bridge parsed the JSON number into (Integer, Long or Double).
        val offset = (call.data.opt("offset") as? Number)?.toDouble()
        val length = (call.data.opt("length") as? Number)?.toDouble()
        if (!SharePayloadStore.isUuid(batchId) || !SharePayloadStore.isUuid(id)) return call.reject("Not a staged file", "BAD_VALUE")
        if (offset == null || !offset.isFinite() || offset < 0 || offset != Math.floor(offset) || offset > Long.MAX_VALUE.toDouble()) return call.reject("offset must be a whole number of bytes", "BAD_VALUE")
        if (length == null || !length.isFinite() || length != Math.floor(length) || length < 1 || length > SharePayloadStore.MAX_READ) return call.reject("length must be 1 to ${SharePayloadStore.MAX_READ}", "BAD_VALUE")
        fileIo.execute {
            try {
                val chunk = SharePayloadStore.readChunk(shareInbox, batchId, id, offset.toLong(), length.toInt())
                call.resolve(
                    JSObject()
                        .put("data", Base64.encodeToString(chunk.bytes, Base64.NO_WRAP))
                        .put("eof", chunk.eof)
                        .put("size", chunk.size),
                )
            } catch (e: IllegalArgumentException) {
                call.reject(e.message ?: "Bad request", "BAD_VALUE")
            } catch (e: FileNotFoundException) {
                call.reject("No such staged file", "NOT_FOUND")
            } catch (e: Exception) {
                call.reject("The staged file could not be read", "IO", e)
            }
        }
    }

    /** Lets go of a share's staged files at once (the page has read them, or given up). */
    @PluginMethod
    fun shareFileRelease(call: PluginCall) {
        val batchId = call.getString("batchId")
        if (!SharePayloadStore.isUuid(batchId)) return call.reject("Not a staged share", "BAD_VALUE")
        fileIo.execute {
            runCatching { SharePayloadStore.release(shareInbox, batchId) }
            call.resolve(JSObject())
        }
    }

    /**
     * The destinations "Share to Pill" offers: the assistant's name and the open projects, as the page has them. Ids
     * that are not safe ids, blank names and anything past 200 are dropped. `pictures`: the projects' pictures the page has
     * not sent before, kept on disk while a project names them. `clear` forgets it all (signed out).
     */
    @PluginMethod
    fun syncShareTargets(call: PluginCall) {
        try {
            if (call.getBoolean("clear", false) == true) {
                vault.delete(KeystoreVault.SHARE_TARGETS)
                vault.delete(KeystoreVault.SHARE_RECENTS)
                forgetShareIcons()
                forgetPendingShare()
                runCatching { vault.delete(KeystoreVault.SHARE_INTENT) }
                call.resolve(JSObject())
            } else {
                val targets = SharePayloadStore.Targets.from(call.getString("assistantName"), call.getArray("projects"), System.currentTimeMillis())
                vault.set(KeystoreVault.SHARE_TARGETS, targets.toJson().toString())
                // The places are kept before this returns, so a sign-out right after forgets them; the pictures in turn on
                // `fileIo`, where its forgetting them comes after. Answered once they are there: the page then counts them sent.
                val pictures = call.getObject("pictures")
                fileIo.execute {
                    runCatching { SharePayloadStore.syncIcons(shareIcons, pictures, targets) }
                    call.resolve(JSObject())
                }
            }
        } catch (e: Exception) {
            call.reject("The share destinations could not be kept", "KEYCHAIN", e)
        }
    }

    /**
     * The request a widget's Dictate kept natively (`share.intent`, [IntentHandoff]), taken once: `{intent}`, or
     * `{intent: null}` when none is waiting (or it is stale, or unreadable). Only a request taken here may start the mic.
     */
    @PluginMethod
    fun getPendingIntent(call: PluginCall) {
        try {
            val handoff = IntentHandoff.take(vault)
            call.resolve(JSObject().put("intent", handoff?.toJs() ?: JSONObject.NULL))
        } catch (e: Exception) {
            call.reject("The pending intent could not be read", "KEYCHAIN", e)
        }
    }

    private val shareInbox: File get() = SharePayloadStore.inboxRoot(context.cacheDir)

    /** The projects' pictures the share sheet draws; written on `fileIo` only. */
    private val shareIcons: File get() = SharePayloadStore.iconsRoot(context.noBackupFilesDir)

    /** Signed out: the projects' pictures go (off the main thread, after any still being written). */
    private fun forgetShareIcons() {
        fileIo.execute { runCatching { SharePayloadStore.clearIcons(shareIcons) } }
    }

    /** Signed out: a share still waiting is forgotten, and its staged files let go of (off the main thread). */
    private fun forgetPendingShare() {
        val batch = runCatching { SharePayloadStore.Pending.parse(vault.get(KeystoreVault.SHARE_PENDING))?.batchId }.getOrNull()
        runCatching { vault.delete(KeystoreVault.SHARE_PENDING) }
        if (batch != null) fileIo.execute { runCatching { SharePayloadStore.release(shareInbox, batch) } }
    }

    // ------------------------------------------------------------------------------------------- saving files

    private val downloadsRoot: File get() = File(context.cacheDir, "pill-downloads")

    /** A folder of its own for one save. */
    private fun newSaveDir(id: String): File {
        val dir = File(downloadsRoot, id)
        if (!dir.mkdirs() && !dir.isDirectory) throw IOException("No folder for the file")
        return dir
    }

    /** Removes folders older than an hour, but never one of an open save; lets go of saves idle for `IDLE_MS`. `fileIo` only. */
    private fun sweepDownloads() {
        val idle = System.currentTimeMillis() - IDLE_MS
        for ((id, save) in fileSaves) if (save.lastTouch < idle && fileSaves.remove(id, save)) save.discard()
        val cutoff = System.currentTimeMillis() - STALE_MS
        downloadsRoot.listFiles()?.forEach { dir ->
            if (!fileSaves.containsKey(dir.name) && !activeFetches.contains(dir.name) && dir.lastModified() < cutoff) dir.deleteRecursively()
        }
    }

    /**
     * Saves a file from the hub's address (`/files/stream/<ticket>`), fetched by the app itself straight to disk: into
     * Downloads (Android 10+), else the share sheet. Only that address; a redirect only to the same origin's; only an
     * answer that is the hub's file (200, with its `Content-Disposition`).
     */
    @PluginMethod
    fun fileSaveFromUrl(call: PluginCall) {
        val url = streamUrl(call.getString("url")) ?: return call.reject("Not the hub's file address", "BAD_URL")
        val name = cleanFileName(call.getString("name"))
        val mime = cleanMime(call.getString("mime"))
        val shareMime = shareMimeOf(call.getString("shareMime"), mime)
        fileIo.execute { sweepDownloads() }
        fileFetch.execute {
            val id = UUID.randomUUID().toString()
            activeFetches.add(id)
            var dir: File? = null
            try {
                dir = newSaveDir(id)
                val file = File(dir, name)
                fetchTo(url, file)
                deliver(call, dir, file, name, mime, shareMime)
            } catch (e: Exception) {
                dir?.deleteRecursively()
                call.reject("The file could not be fetched", "FETCH", e)
            } finally {
                activeFetches.remove(id)
            }
        }
    }

    /**
     * Fetches the hub's file to `file`, following at most five redirects by hand, each to the same origin's file
     * address that [streamUrl] still takes (so never to plain http outside [AllowedCleartextHosts]).
     */
    private fun fetchTo(start: URL, file: File) {
        var url = start
        repeat(6) {
            val asked = LoopbackHubBridge.shared.carry(url)
            val conn = asked.openConnection() as HttpURLConnection
            try {
                conn.instanceFollowRedirects = false
                conn.useCaches = false
                conn.connectTimeout = 15_000
                conn.readTimeout = 60_000
                val code = conn.responseCode
                if (code in 300..399) {
                    val next = conn.getHeaderField("Location")?.let { runCatching { LoopbackHubBridge.shared.original(URL(asked, it)) }.getOrNull() }
                    if (next == null || streamUrl(next.toString()) == null || !sameOrigin(start, next)) throw IOException("Redirected elsewhere")
                    url = next
                    return@repeat
                }
                if (code != 200 || conn.getHeaderField("Content-Disposition") == null) throw IOException("Not the file ($code)")
                conn.inputStream.use { input -> FileOutputStream(file).use { input.copyTo(it, 64 * 1024) } }
                return
            } finally {
                conn.disconnect()
            }
        }
        throw IOException("Too many redirects")
    }

    /** Starts a save of bytes the page holds, sent in pieces: `{ id }`. */
    @PluginMethod
    fun fileSaveBegin(call: PluginCall) {
        val name = cleanFileName(call.getString("name"))
        val mime = cleanMime(call.getString("mime"))
        val shareMime = shareMimeOf(call.getString("shareMime"), mime)
        val size = call.getDouble("size") ?: -1.0
        if (size.isNaN() || size < 0 || size > MAX_SAVE_BYTES || size != Math.floor(size)) return call.reject("A file's size is 0 to 2 GiB", "BAD_SIZE")
        fileIo.execute {
            sweepDownloads()
            if (fileSaves.size >= MAX_OPEN_SAVES) return@execute call.reject("Too many files being saved at once", "BUSY")
            val id = UUID.randomUUID().toString()
            try {
                val dir = newSaveDir(id)
                fileSaves[id] = FileSave(id, dir, File(dir, name), name, mime, shareMime, size.toLong())
                call.resolve(JSObject().put("id", id))
            } catch (e: Exception) {
                File(downloadsRoot, id).deleteRecursively()
                call.reject("The file could not be written", "WRITE", e)
            }
        }
    }

    /** One piece of a save, as base64 (at most 1 MiB once decoded), written after the ones before it. */
    @PluginMethod
    fun fileSaveChunk(call: PluginCall) {
        val id = call.getString("id") ?: return call.reject("No such save", "NO_SAVE")
        val text = call.getString("data")
        if (text == null || text.length > MAX_CHUNK_BASE64) return call.reject("A piece is base64 of at most 1 MiB", "BAD_CHUNK")
        val bytes = runCatching { Base64.decode(text, Base64.DEFAULT) }.getOrNull()
        if (bytes == null || bytes.size > MAX_CHUNK) return call.reject("A piece is base64 of at most 1 MiB", "BAD_CHUNK")
        fileIo.execute {
            val save = fileSaves[id] ?: return@execute call.reject("No such save", "NO_SAVE")
            try {
                if (save.written + bytes.size > save.size) throw IOException("More than the file's size")
                save.out.write(bytes)
                save.written += bytes.size
                save.lastTouch = System.currentTimeMillis()
                call.resolve(JSObject())
            } catch (e: Exception) {
                fileSaves.remove(id)
                save.discard()
                call.reject("The file could not be written", "WRITE", e)
            }
        }
    }

    /** Ends a save once every piece is written: into Downloads (Android 10+), else the share sheet. */
    @PluginMethod
    fun fileSaveFinish(call: PluginCall) {
        val id = call.getString("id") ?: return call.reject("No such save", "NO_SAVE")
        fileIo.execute {
            val save = fileSaves.remove(id) ?: return@execute call.reject("No such save", "NO_SAVE")
            try {
                save.out.close()
                if (save.written != save.size) throw IOException("The file is not whole")
                deliver(call, save.dir, save.file, save.name, save.mime, save.shareMime)
            } catch (e: Exception) {
                save.discard()
                call.reject("The file could not be saved", "WRITE", e)
            }
        }
    }

    /** Lets go of a save and what it wrote. Resolves whether or not there was one. */
    @PluginMethod
    fun fileSaveAbort(call: PluginCall) {
        val id = call.getString("id") ?: ""
        fileIo.execute {
            fileSaves.remove(id)?.discard()
            call.resolve(JSObject())
        }
    }

    /** A whole file: written into Downloads where Android allows it without a permission (10+), else shared. */
    private fun deliver(call: PluginCall, dir: File, file: File, name: String, mime: String, shareMime: String) {
        if (Build.VERSION.SDK_INT >= 29 && runCatching { saveToDownloads(file, name, mime) }.getOrDefault(false)) {
            dir.deleteRecursively()
            notifyListeners("fileSaveReady", JSObject())
            call.resolve(JSObject().put("completed", true).put("destination", "downloads"))
            return
        }
        shareFile(call, file, name, shareMime)
    }

    /** Writes into Downloads atomically: pending until whole, removed if it fails part way. */
    @RequiresApi(29)
    private fun saveToDownloads(file: File, name: String, mime: String): Boolean {
        val resolver = context.contentResolver
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, name)
            put(MediaStore.MediaColumns.MIME_TYPE, mime)
            put(MediaStore.MediaColumns.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS)
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values) ?: return false
        return try {
            val out = resolver.openOutputStream(uri) ?: throw IOException("Downloads refused the file")
            out.use { o -> file.inputStream().use { it.copyTo(o, 64 * 1024) } }
            values.clear()
            values.put(MediaStore.MediaColumns.IS_PENDING, 0)
            resolver.update(uri, values, null, null)
            true
        } catch (e: Exception) {
            runCatching { resolver.delete(uri, null, null) }
            false
        }
    }

    /** The share sheet for a file, read through the app's FileProvider (`file_paths.xml`, `pill_downloads`). */
    private fun shareFile(call: PluginCall, file: File, name: String, mime: String) {
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", file)
        val send = Intent(Intent.ACTION_SEND).apply {
            type = mime
            putExtra(Intent.EXTRA_STREAM, uri)
            putExtra(Intent.EXTRA_TITLE, name)
            clipData = ClipData.newRawUri(name, uri)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        val chosenFlags = PendingIntent.FLAG_UPDATE_CURRENT or (if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
        val chosen = PendingIntent.getBroadcast(context, 0, Intent(context, ShareChosenReceiver::class.java), chosenFlags)
        bridge.executeOnMainThread {
            // One sheet at a time: a second is refused `BUSY`, its file let go, and says nothing of being ready.
            if (!fileShareInFlight.compareAndSet(false, true)) {
                file.parentFile?.deleteRecursively()
                return@executeOnMainThread call.reject("Another sheet is open", "BUSY")
            }
            try {
                ShareChosenReceiver.chosen = false
                notifyListeners("fileSaveReady", JSObject())
                startActivityForResult(call, Intent.createChooser(send, name, chosen.intentSender), "fileShareResult")
            } catch (e: Exception) {
                fileShareInFlight.set(false)
                file.parentFile?.deleteRecursively()
                call.reject("The share sheet could not open", "UNAVAILABLE", e)
            }
        }
    }

    @ActivityCallback
    private fun fileShareResult(call: PluginCall?, @Suppress("UNUSED_PARAMETER") result: ActivityResult) {
        fileShareInFlight.set(false)
        if (call == null) return
        // As `shareResult`: the target-chosen broadcast may land just after the chooser's "cancelled". The file stays
        // for the app it went to, and is swept an hour later.
        Handler(Looper.getMainLooper()).postDelayed({
            call.resolve(JSObject().put("completed", ShareChosenReceiver.chosen).put("destination", "share"))
        }, 300)
    }

    // ------------------------------------------------------------------------------------------ media proxy

    /**
     * Where the loopback media proxy listens (`LoopbackMediaProxy`): `{ port, token }`. Started on the first call, off
     * the main thread, and the same for the app's lifetime (started again on a later call if its listener died).
     */
    @PluginMethod
    fun mediaProxyInfo(call: PluginCall) {
        Thread {
            try {
                val info = LoopbackMediaProxy.shared.start()
                call.resolve(JSObject().put("port", info.port).put("token", info.token))
            } catch (e: Exception) {
                call.reject("Could not start the media proxy", e)
            }
        }.start()
    }

    /**
     * Where the page asks for a hub's plain `http` and `ws` addresses (`LoopbackHubBridge`): `{ port, token }`. Started
     * on the first call, off the main thread, and the same for the app's lifetime.
     */
    @PluginMethod
    fun hubBridgeInfo(call: PluginCall) {
        Thread {
            try {
                val info = LoopbackHubBridge.shared.start()
                call.resolve(JSObject().put("port", info.port).put("token", info.token))
            } catch (e: Exception) {
                call.reject("Could not start the hub bridge", e)
            }
        }.start()
    }

    // --------------------------------------------------------------------------------------------- sign-ins

    /** A sign-in's return, caught on the loopback: each end is told to the page. */
    private val oauthCapture = OauthCapture(SystemClock::elapsedRealtime, ::signInPageWords) { event -> main.post { signInEnded(event) } }
    private val main = Handler(Looper.getMainLooper())

    private fun signInPageWords(): OauthCapture.PageWords {
        val close = context.getString(R.string.sign_in_return)
        return OauthCapture.PageWords(
            lang = context.getString(R.string.html_lang),
            received = context.getString(R.string.sign_in_received) to close,
            cancelled = context.getString(R.string.sign_in_cancelled) to close,
            failed = context.getString(R.string.sign_in_failed) to context.getString(R.string.sign_in_failed_line),
        )
    }

    /**
     * The sign-in whose page is in the browser: a capture (`id`), or a call waiting for `pill://oauth-callback` or the
     * app's own page's link with its `state`. Main thread only.
     */
    private class SignIn(val id: String? = null, val call: PluginCall? = null, val state: String? = null) {
        var browser: SignInBrowser? = null
        var latch: SignInTabLatch? = null
        var onOver: () -> Unit = {}

        /** Ended, or never opened: nothing of it is left to hear. */
        fun over() {
            latch?.over()
            browser?.close()
            onOver()
        }
    }

    /** Main thread only. */
    private var signIn: SignIn? = null
    /** Counts the sign-ins asked for and the pages that left: one still on its way when it moves on opens nothing. Main thread only. */
    private var signInTurn = 0

    /**
     * Listens on `127.0.0.1` for a sign-in's return and, given `authorize_url`, opens that page in a Custom Tab once it
     * does: `{ status: "listening", id, port }`, `{ status: "port_in_use" }` or `{ status: "error", detail }`. How it ends
     * is the `oauthCapture` event, once. A newer one ends the one before it.
     */
    @PluginMethod
    fun oauthCaptureStart(call: PluginCall) {
        fun number(key: String): Double? = (call.data.opt(key) as? Number)?.toDouble()
        val (ask, wrong) = OauthCapture.check(call.getString("host"), number("port"), call.getString("path"), call.getString("state"), number("ttl_ms"))
        if (ask == null) return signInFailed(call, wrong)
        val given = call.getString("authorize_url")
        val page = OauthLink.authorizeUrl(given)
        if (given != null && page == null) return signInFailed(call, "not a sign-in page")
        main.post {
            val turn = ++signInTurn
            Thread {
                val started = oauthCapture.start(ask)
                main.post {
                    when {
                        started is OauthCapture.Started.Failed -> signInFailed(call, started.detail)
                        turn != signInTurn -> {
                            if (started is OauthCapture.Started.Listening) endCapture(started.id, null)
                            signInFailed(call, SIGN_IN_REPLACED)
                        }
                        started is OauthCapture.Started.Listening -> {
                            val listening = JSObject().put("status", "listening").put("id", started.id).put("port", started.port)
                            if (page == null) return@post call.resolve(listening)
                            openSignIn(page, turn, SignIn(id = started.id)) { failure ->
                                if (failure == null) {
                                    call.resolve(listening)
                                } else {
                                    endCapture(started.id, null)
                                    signInFailed(call, failure)
                                }
                            }
                        }
                        else -> call.resolve(JSObject().put("status", "port_in_use"))
                    }
                }
            }.start()
        }
    }

    /** Stops a capture; its port is free once this answers. False for one that ended already. */
    @PluginMethod
    fun oauthCaptureCancel(call: PluginCall) {
        val id = call.getString("id") ?: ""
        Thread { call.resolve(JSObject().put("cancelled", oauthCapture.cancel(id))) }.start()
    }

    /** Whether the system gives this app the links of the page a sign-in may come back to: once it has verified them. */
    @PluginMethod
    fun oauthLinkReady(call: PluginCall) {
        val link = Intent(Intent.ACTION_VIEW, Uri.parse(OauthLink.APP_CALLBACK)).addCategory(Intent.CATEGORY_BROWSABLE)
        val opens = context.packageManager.resolveActivity(link, PackageManager.MATCH_DEFAULT_ONLY)?.activityInfo?.packageName
        call.resolve(JSObject().put("ready", opens == context.packageName))
    }

    /**
     * A provider's page in a Custom Tab, for one that comes back to `pill://oauth-callback` (`callback_scheme`) or to the
     * app's own page (`callback_url`, [OauthLink.APP_CALLBACK] alone): the browser's own sign-ins, and no listener. `{ status: "caught", query }`, `{ status: "cancelled" }` or `{ status: "error", detail }`. Any app
     * can open that link, so only one with the `state` the page was opened with is the return; another is passed over.
     */
    @PluginMethod
    fun oauthAuthSessionStart(call: PluginCall) {
        val onPage = call.getString("callback_url") == OauthLink.APP_CALLBACK
        if (!onPage && call.getString("callback_scheme") != OauthLink.SCHEME) return signInFailed(call, "not a scheme of this app")
        val page = OauthLink.authorizeUrl(call.getString("authorize_url"))
        val state = page?.let { OauthLink.stateOf(it) } ?: return signInFailed(call, "not a sign-in page")
        main.post { openSignIn(page, ++signInTurn, SignIn(call = call, state = state)) { failure -> if (failure != null) signInFailed(call, failure) } }
    }

    private fun signInFailed(call: PluginCall, detail: String) = call.resolve(JSObject().put("status", "error").put("detail", detail))

    /**
     * Main thread. Opens a sign-in page in the default browser's Custom Tab, or in the browser itself when it has none.
     * `opened` with null, or with why it was not: no browser, or a newer sign-in or a new page meanwhile.
     */
    private fun openSignIn(page: String, turn: Int, made: SignIn, opened: (String?) -> Unit) {
        val tabs = CustomTabsClient.getPackageName(context, null)
        val open = { session: CustomTabsSession? ->
            val isStale = turn != signInTurn || (made.id != null && !oauthCapture.isOpen(made.id))
            val failure = if (isStale) SIGN_IN_REPLACED else launchSignIn(page, tabs, session, made)
            if (failure != null) made.over()
            opened(failure)
        }
        if (tabs == null) return open(null)
        // Kept first: with no service to bind, `open` runs at once.
        val browser = SignInBrowser(context.applicationContext)
        made.browser = browser
        browser.session(tabs, open)
    }

    /** Main thread. Null, or why nothing was opened. The sign-in before it, if still out, is over. */
    private fun launchSignIn(page: String, tabs: String?, session: CustomTabsSession?, made: SignIn): String? {
        val tab = CustomTabsIntent.Builder(session).setShowTitle(true).build()
        if (tabs != null) {
            // Named, so an app that takes the provider's own links does not open instead.
            tab.intent.setPackage(tabs)
            SignInKeepAliveService.keepAlive(context, tab.intent)
        }
        val latch = SignInTabLatch(tabs != null, inFront, { check, ms -> main.postDelayed(check, ms) }, main::removeCallbacks) {
            if (signIn === made) signInClosed(made)
        }
        try {
            tab.launchUrl(activity, Uri.parse(page))
        } catch (_: ActivityNotFoundException) {
            return "no browser to open"
        }
        signIn?.let { signInClosed(it) }
        made.latch = latch
        made.browser?.latch = latch
        signIn = made
        if (made.call != null) {
            // A capture has its own time. A browser with no tabs never says its page was closed, so a call has one too.
            val timeout = Runnable { if (signIn === made) signInTimedOut(made) }
            main.postDelayed(timeout, SIGN_IN_MS)
            made.onOver = { main.removeCallbacks(timeout) }
        }
        return null
    }

    /** Main thread. Pill over the sign-in's tab again, which is closed by it: what it shows next would lead nowhere. */
    private fun signInBringsForward(over: SignIn, caught: Boolean) {
        if (over.latch?.comesForward(caught) != true) return
        val back = Intent(context, activity.javaClass).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        runCatching { activity.startActivity(back) }
    }

    /** Main thread. A capture ended, however it did. */
    private fun signInEnded(event: OauthCapture.Event) {
        signIn?.takeIf { it.id == event.id }?.let {
            signIn = null
            it.over()
            signInBringsForward(it, caught = event.kind == OauthCapture.Kind.CAUGHT)
        }
        val data = JSObject().put("id", event.id).put("kind", event.kind.word)
        event.query?.let { data.put("query", it) }
        event.detail?.let { data.put("detail", it) }
        notifyListeners("oauthCapture", data)
    }

    /**
     * Main thread. A `pill://oauth-…` link, or the app's own page's: only one with the waiting call's `state` is a return.
     * Another to that page was begun in the browser, and goes back there.
     */
    private fun signInReturned(url: String) {
        val waiting = signIn
        val query = waiting?.state?.let { OauthLink.returned(url, it) }
        if (waiting == null || query == null) {
            OauthLink.browsers(url)?.let(::giveBack)
            return
        }
        signIn = null
        waiting.over()
        waiting.call?.resolve(JSObject().put("status", "caught").put("query", query))
    }

    /** The return last given back to the browser, so one that comes here again is let go of. Main thread only. */
    private var linkGivenBack: String? = null

    /**
     * Main thread. Opens a return in the browser it came from, else the default one, each by its name: the system would
     * bring an unnamed one straight back here. The app it came from is only what whoever started this one says
     * (`EXTRA_REFERRER`), so it is taken for a browser only where the system knows it as one.
     */
    private fun giveBack(link: String) {
        if (link == linkGivenBack) return
        linkGivenBack = link
        val from = activity.referrer?.takeIf { it.scheme == "android-app" }?.host
        val (browsers, default) = browsersHere()
        for (browser in OauthLink.handBackTo(from, default, browsers, context.packageName)) {
            val open = Intent(Intent.ACTION_VIEW, Uri.parse(link)).addCategory(Intent.CATEGORY_BROWSABLE).setPackage(browser)
            if (runCatching { activity.startActivity(open) }.isSuccess) return
        }
    }

    /**
     * The apps that open any web page (`https`, whatever its host: an app that takes one site's links alone is none), and the
     * default one of them.
     */
    private fun browsersHere(): Pair<Set<String>, String?> {
        val anyPage = Intent(Intent.ACTION_VIEW, Uri.fromParts("https", "", null)).addCategory(Intent.CATEGORY_BROWSABLE)
        val packages = context.packageManager
        val all = runCatching { packages.queryIntentActivities(anyPage, PackageManager.MATCH_ALL) }.getOrDefault(emptyList())
        val default = runCatching { packages.resolveActivity(anyPage, PackageManager.MATCH_DEFAULT_ONLY) }.getOrNull()?.activityInfo?.packageName
        val names = all.mapTo(mutableSetOf()) { it.activityInfo.packageName }
        return names to (default?.takeIf { it in names } ?: CustomTabsClient.getPackageName(context, null))
    }

    private fun signInTimedOut(over: SignIn) {
        signIn = null
        over.over()
        over.call?.let { signInFailed(it, "the sign-in timed out") }
        signInBringsForward(over, caught = false)
    }

    /** Main thread. The person closed its tab, or another sign-in took its place. */
    private fun signInClosed(over: SignIn) {
        signIn = null
        over.over()
        over.call?.resolve(JSObject().put("status", "cancelled"))
        over.id?.let { endCapture(it, "the sign-in page was closed") }
    }

    private fun endCapture(id: String, detail: String?) {
        Thread { oauthCapture.cancel(id, detail) }.start()
    }

    /** The page that asked is gone, and nobody is left to tell. Main thread. */
    private fun signInPageLeft() {
        signInTurn++
        signIn?.over()
        signIn = null
        oauthCapture.pageLeft()
    }

    // --------------------------------------------------------------------------------------------- keyboard

    @PluginMethod
    fun keyboardInset(call: PluginCall) {
        bridge.executeOnMainThread {
            updateKeyboardInset()
            call.resolve(JSObject().put("height", keyboardInsetCss))
        }
    }

    /**
     * Follows the keyboard over a WebView it never resizes (`adjustNothing` on Android 11+: Capacitor's SystemBars then
     * leaves the decor view's foot alone and hands the WebView no IME insets), alongside SystemBars' own insets handling
     * on the decor view. While the keys animate, the page is told once, as they start, where they will end and how long
     * they take (`keyboardInset` `{ height, duration }`, from `WindowInsetsAnimationCompat`, as iOS says it from the
     * keyboard's own notification), so its foot slides with them; where they came to rest as they end (`duration` 0);
     * and a keyboard that moves without animating (a hardware keyboard, a resize, an animation cancelled before it
     * started) at once, with no length. Android 8-10 keeps `adjustResize` (`MainActivity`): the window ends at the keys
     * and the height told is 0.
     */
    private fun watchKeyboard() {
        val webView = bridge.webView ?: return
        val latch = ImeAnimationLatch(
            post = { r, ms -> webView.postDelayed(r, ms) },
            unpost = { r -> webView.removeCallbacks(r) },
            settle = { updateKeyboardInset() },
        )
        ViewCompat.setOnApplyWindowInsetsListener(webView) { v, insets ->
            val result = ViewCompat.onApplyWindowInsets(v, insets) // the WebView's own handling, unchanged
            if (!latch.animating) v.post { updateKeyboardInset() }
            result
        }
        webView.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> if (!latch.animating) updateKeyboardInset() }
        ViewCompat.setWindowInsetsAnimationCallback(
            webView,
            object : WindowInsetsAnimationCompat.Callback(WindowInsetsAnimationCompat.Callback.DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                override fun onPrepare(animation: WindowInsetsAnimationCompat) {
                    if (animation.typeMask and WindowInsetsCompat.Type.ime() == 0) return
                    latch.prepare(animation)
                }

                override fun onStart(
                    animation: WindowInsetsAnimationCompat,
                    bounds: WindowInsetsAnimationCompat.BoundsCompat,
                ): WindowInsetsAnimationCompat.BoundsCompat {
                    // The root's insets are the end state by now: where the keys are going, with their animation's length.
                    if (animation.typeMask and WindowInsetsCompat.Type.ime() != 0 && latch.start(animation)) {
                        updateKeyboardInset(imeDurationMs(animation.durationMillis))
                    }
                    return bounds
                }

                override fun onProgress(
                    insets: WindowInsetsCompat,
                    running: MutableList<WindowInsetsAnimationCompat>,
                ): WindowInsetsCompat = insets

                override fun onEnd(animation: WindowInsetsAnimationCompat) {
                    if (animation.typeMask and WindowInsetsCompat.Type.ime() == 0) return
                    // Where they came to rest (an interactive dismissal can end short of where it started for).
                    if (latch.end(animation)) updateKeyboardInset(0)
                }
            },
        )
    }

    /**
     * How far the keyboard covers the WebView, in CSS px (0 when hidden, or on Android 8-10 where the window is resized
     * above it), and how long it takes to get there (`durationMs`, left out when it does not animate). Measured from the
     * WebView's own foot: a navigation bar SystemBars pads the decor view for is never counted twice.
     */
    private fun updateKeyboardInset(durationMs: Int? = null) {
        val webView = bridge.webView ?: return
        val root = ViewCompat.getRootWindowInsets(webView) ?: return
        val ime = if (root.isVisible(WindowInsetsCompat.Type.ime())) root.getInsets(WindowInsetsCompat.Type.ime()).bottom else 0
        val loc = IntArray(2)
        webView.getLocationInWindow(loc)
        val webBottom = loc[1] + webView.height
        val windowHeight = webView.rootView.height
        val overlapPx = max(0, webBottom - (windowHeight - ime))
        val css = (overlapPx / webView.resources.displayMetrics.density).roundToInt()
        if (css != keyboardInsetCss) {
            keyboardInsetCss = css
            val data = JSObject().put("height", css)
            if (durationMs != null) data.put("duration", durationMs)
            notifyListeners("keyboardInset", data)
        }
    }

    // ------------------------------------------------------------------------------------------------ voice

    @PluginMethod
    fun voiceRequestPermission(call: PluginCall) {
        val state = stateOf(MICROPHONE)
        if (state != "prompt") {
            call.resolve(JSObject().put("state", state))
            return
        }
        requestPermissionForAlias(MICROPHONE, call, "microphonePermissionResult")
    }

    @PermissionCallback
    private fun microphonePermissionResult(call: PluginCall) {
        call.resolve(JSObject().put("state", stateOf(MICROPHONE)))
    }

    // ------------------------------------------------------------------------------------------- appearance

    /**
     * The page's theme (`ink` Dark, `paper` Light) for the app's own chrome: the status and navigation bar icons, and the
     * window and WebView behind the page. Resolves even with no activity, so the page's promise never hangs.
     * `followsSystem` pins nothing: the WebView's `prefers-color-scheme` keeps following the phone (DayNight), so a page
     * on System already sees the phone's own scheme. It is kept with the mode, so the next cold launch reads the phone's
     * scheme for System rather than the one it had last time. `ground`, and `inkGround` and `paperGround` for both modes
     * (`#RRGGBB`): a palette's own, kept too; with none of them it is Pill Default again, and none is kept.
     */
    @PluginMethod
    fun setAppearance(call: PluginCall) {
        val mode = call.getString("mode")
        if (mode != "ink" && mode != "paper") return call.reject("mode must be ink or paper")
        val (ink, paper) = appearanceGrounds(mode, call.getString("ground"), call.getString("inkGround"), call.getString("paperGround"))
        // Kept for the next cold launch (MainActivity paints it before the page loads), so a Light theme never opens
        // on Dark bars for a moment, and for every repaint. A null takes the key away.
        context.getSharedPreferences(APPEARANCE_PREFS, Context.MODE_PRIVATE).edit()
            .putString(APPEARANCE_MODE, mode)
            .putBoolean(APPEARANCE_FOLLOWS_SYSTEM, call.getBoolean("followsSystem", false) == true)
            .putString(APPEARANCE_INK_GROUND, ink)
            .putString(APPEARANCE_PAPER_GROUND, paper)
            .apply()
        bridge.executeOnMainThread {
            // Capacitor still answers with an activity that is going away; the page's promise resolves all the same.
            val act = activity
            if (act != null && !act.isDestroyed && !act.isFinishing) {
                paintChrome(act, bridge.webView, mode == "paper")
            }
            call.resolve(JSObject())
        }
    }

    // ---------------------------------------------------------------------------------------------- clipboard

    /**
     * Puts text on the device's clipboard. The web view's own refuses a write once the page has waited for anything (a
     * machine's clipboard, over the hub). Never logged: it may be a password. `sensitive`: Android 13's own word on what
     * was copied never shows it.
     */
    @PluginMethod
    fun clipboardWrite(call: PluginCall) {
        val text = call.getString("text")
        if (text.isNullOrEmpty()) return call.reject("text must be words to copy")
        val clip = ClipData.newPlainText("", text)
        if (call.getBoolean("sensitive", false) == true && Build.VERSION.SDK_INT >= 33) {
            clip.description.extras = PersistableBundle().apply { putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true) }
        }
        bridge.executeOnMainThread {
            // Too large for a Binder transaction, or a device that refuses it: said, never thrown.
            val ok = runCatching { clipboard()?.setPrimaryClip(clip) }.getOrNull() != null
            call.resolve(JSObject().put("ok", ok))
        }
    }

    /**
     * The text on the device's clipboard, for a press of the member's own (Paste): `ok` with it, `empty` with none on it,
     * `blocked` where the device gave none (an app without the focus is told of nothing, as if it were empty). Its words
     * alone: a copied picture has none, and is never opened for some (`coerceToText` reads its provider, on this thread,
     * or gives its `content://` address).
     */
    @PluginMethod
    fun clipboardRead(call: PluginCall) {
        bridge.executeOnMainThread {
            val said = JSObject()
            runCatching {
                val board = clipboard() ?: return@runCatching said.put("status", "blocked")
                val clip = board.primaryClip
                val text = clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.text?.toString()
                when {
                    !text.isNullOrEmpty() -> said.put("status", "ok").put("text", text)
                    clip == null && (board.hasPrimaryClip() || activity?.hasWindowFocus() != true) -> said.put("status", "blocked")
                    else -> said.put("status", "empty")
                }
            }.onFailure { said.put("status", "blocked") }
            call.resolve(said)
        }
    }

    private fun clipboard(): ClipboardManager? = context.getSystemService(ClipboardManager::class.java)

    // ------------------------------------------------------------------------------------------ selected words

    /** What the toolbar over the page's selected words offers beside Copy (`SelectionToolbar`), until it is said again. */
    @PluginMethod
    fun setSelectionActions(call: PluginCall) {
        val next = SelectionActions(cite = call.getBoolean("cite", false) == true, vocab = call.getBoolean("vocab", false) == true)
        bridge.executeOnMainThread {
            offerSelectionActions(next)
            call.resolve(JSObject().put("supported", true))
        }
    }

    /** Main thread only. */
    private fun offerSelectionActions(next: SelectionActions) {
        (activity as? MainActivity)?.selectionToolbar?.offer(next)
    }

    private fun emitSelectionAction(action: String) {
        notifyListeners("selectionAction", JSObject().put("action", action))
    }

    // ---------------------------------------------------------------------------------------------- links

    @PluginMethod
    fun appUrlOpen(call: PluginCall) {
        val url = launchUrl
        launchUrl = null
        call.resolve(JSObject().put("url", url ?: JSONObject.NULL))
    }

    // ---------------------------------------------------------------------------------------------- widgets

    /**
     * The page's widget snapshot (`WidgetSnapshotV1` JSON): read again under the same rules, kept (its checked form,
     * never the text as given) and the widgets redrawn. `ok` false when it is not one (bad JSON, another version, too big).
     */
    @PluginMethod
    fun widgetsSync(call: PluginCall) {
        val text = call.getString("snapshot")
        if (text == null || text.length > WidgetSnapshot.MAX_BYTES) {
            call.resolve(JSObject().put("ok", false))
            return
        }
        val ok = runCatching { PillWidgets.sync(context, text) }.getOrDefault(false)
        call.resolve(JSObject().put("ok", ok))
    }

    /** Signed out or reset: the widgets' snapshot gone, the widgets quiet. */
    @PluginMethod
    fun widgetsClear(call: PluginCall) {
        runCatching { PillWidgets.clear(context) }
        call.resolve(JSObject().put("ok", true))
    }

    // --- Licences -----------------------------------------------------------------------------------------------------

    /** The licence texts this build carries beside the web client's own ([BuildNotices]): `{ notices: [{ file, name, text }] }`. */
    @PluginMethod
    fun buildNotices(call: PluginCall) {
        fileIo.execute {
            val notices = JSArray()
            try {
                for (n in BuildNotices.read(context.assets::open)) notices.put(JSObject().put("file", n.file).put("name", n.name).put("text", n.text))
            } catch (e: IOException) {
                return@execute call.reject("The notices could not be read", "UNREADABLE", e)
            }
            call.resolve(JSObject().put("notices", notices))
        }
    }

    // --- Store rating -------------------------------------------------------------------------------------------------

    /**
     * The store's own rating sheet over the app ([FlavorReview]): `{ requested }`, false where this build has no store to
     * ask, the app is not in front, or the store would not. The store never says whether it drew the sheet, nor what was
     * said in it.
     */
    @PluginMethod
    fun requestReview(call: PluginCall) {
        bridge.executeOnMainThread { FlavorReview.request(activity, { inFront }) { requested -> call.resolve(JSObject().put("requested", requested)) } }
    }

    // --- Hidden drawing view -----------------------------------------------------------------------------------------

    /** The web view that draws files and is never shown, in a process of its own (`OffstageService.kt`): none until one is asked for. */
    private val offstageMade = lazy { OffstageProcess.of(context) }
    private val offstage by offstageMade

    /** The page that asked is going, or the app is put away. */
    private fun offstageLeft() {
        if (offstageMade.isInitialized()) offstage.at { left() }
    }

    /** As the page reads it: an answer, or one word of `OffstageFault`'s, in the message itself. */
    private fun offstageSays(call: PluginCall): (OffstageTold) -> Unit = { told ->
        when (told) {
            is OffstageTold.Opened -> call.resolve(JSObject().put("sessionId", told.sessionId).put("drawn", told.drawn).put("title", told.title).put("blurb", told.blurb))
            is OffstageTold.Painted -> call.resolve(JSObject().put("pngBase64", told.png))
            is OffstageTold.Refused -> call.reject(told.why.word, told.why.name)
        }
    }

    /** A number of the call's, however JSON had it; NaN, which every bound refuses, for anything else. */
    private fun number(call: PluginCall, key: String): Double = (call.data.opt(key) as? Number)?.toDouble() ?: Double.NaN

    /** Opens a file's text in that view, begun if there is none: `{ sessionId, drawn, title, blurb }`. */
    @PluginMethod
    fun offstageOpen(call: PluginCall) {
        val req = OffstageOpen(call.getString("sessionId"), call.getString("code").orEmpty(), call.getString("as").orEmpty(), call.getString("text").orEmpty(), number(call, "side"), number(call, "timeoutMs"))
        offstage.at { open(req, offstageSays(call)) }
    }

    /** Paints what is open: `{ pngBase64 }`, `across` by `down`. */
    @PluginMethod
    fun offstagePaint(call: PluginCall) {
        val req = OffstagePaint(call.getString("sessionId").orEmpty(), number(call, "across"), number(call, "down"), number(call, "x"), number(call, "y"), number(call, "w"), number(call, "h"), number(call, "timeoutMs"))
        offstage.at { paint(req, offstageSays(call)) }
    }

    /** Takes the view down; with `kill`, whatever it is doing. Resolves once its process has ended, or has been waited for a second. */
    @PluginMethod
    fun offstageClose(call: PluginCall) {
        if (!offstageMade.isInitialized()) return call.resolve()
        val (id, kill) = call.getString("sessionId") to (call.getBoolean("kill", false) == true)
        offstage.at {
            close(id, kill)
            call.resolve()
        }
    }

    // --- In-app UI update --------------------------------------------------------------------------------------------

    private fun emitOtaChanged(state: JSObject) = notifyListeners("otaStateChanged", state)

    @PluginMethod
    fun otaGetState(call: PluginCall) = call.resolve(PillOta.state(context))

    /** Answers once the check is over, a newer UI staged or not: what went wrong is the state's `lastError`. */
    @PluginMethod
    fun otaCheckNow(call: PluginCall) = PillOta.checkNow(context) { call.resolve(it) }

    @PluginMethod
    fun otaApplyStaged(call: PluginCall) = PillOta.applyStaged(context) { call.resolve(JSObject().put("applied", it)) }

    @PluginMethod
    fun otaConfirmBoot(call: PluginCall) = call.resolve(JSObject().put("confirmed", PillOta.confirmBoot(context)))

    @PluginMethod
    fun otaRollbackToBundled(call: PluginCall) = PillOta.rollbackToBundled(context) { call.resolve(JSObject().put("rolledBack", it)) }

    /** Capacitor's four states as the web's three: "may be asked again" is still `prompt`. */
    private fun stateOf(alias: String): String = when (getPermissionState(alias)) {
        PermissionState.GRANTED -> "granted"
        PermissionState.DENIED -> "denied"
        else -> "prompt"
    }

    companion object {
        const val NOTIFICATIONS = "notifications"
        const val CAMERA = "camera"
        const val MICROPHONE = "microphone"

        private const val MAX_VAULT_VALUE = 256 * 1024
        /** As long as a capture waits, and the hub keeps a sign-in waiting. */
        private const val SIGN_IN_MS = 10 * 60_000L
        private const val SIGN_IN_REPLACED = "another sign-in was started"
        /** At most this many saves open at once; a piece at most 1 MiB; a file at most 2 GiB; left-behind files an hour. */
        private const val MAX_OPEN_SAVES = 4
        private const val MAX_CHUNK = 1 shl 20
        private const val MAX_CHUNK_BASE64 = ((1 shl 20) / 3 + 1) * 4
        private const val MAX_SAVE_BYTES = 2.0 * 1024 * 1024 * 1024
        private const val STALE_MS = 60L * 60 * 1000
        private const val IDLE_MS = 15L * 60 * 1000
        /** The web client's device token (`HUB_TOKEN`): deleted, the app is signed out. */
        private const val HUB_TOKEN_KEY = "hub.token"

        @Volatile private var instance: WeakReference<PillNativePlugin>? = null

        /**
         * Tells the running page, if any, that a reply typed on the lock screen waits ([QuickReplyReceiver]). False when
         * there is no page in this process to tell.
         */
        fun onQuickReply(): Boolean {
            val plugin = instance?.get() ?: return false
            // A page only while its activity lives: with none, nothing reads the reply before the receiver gives up.
            val act = plugin.activity
            if (act == null || act.isFinishing || act.isDestroyed) return false
            plugin.emitQuickReply()
            wakeSync()
            return true
        }

        /** An item of the page's chosen in the toolbar over its selected words. */
        fun onSelectionAction(action: String) {
            instance?.get()?.emitSelectionAction(action)
        }

        /** What the page is told of in-app UI updates has changed. */
        fun onOtaChanged(state: JSObject) {
            instance?.get()?.emitOtaChanged(state)
        }

        /** Forwards a rotated FCM token to the running app, if any. */
        fun onPushToken(token: String) {
            instance?.get()?.emitPushToken(token)
        }

        /**
         * Tells the running page, if any, that the app was woken in the back to fetch (`pillsyncwake`, which `@pill/sync`
         * listens for): its line is checked and caught up while it stays hidden. False when no page is loaded.
         */
        fun wakeSync(): Boolean {
            val bridge = instance?.get()?.getBridge() ?: return false
            Handler(Looper.getMainLooper()).post { bridge.triggerWindowJSEvent("pillsyncwake") }
            return true
        }
    }
}

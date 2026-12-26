package dev.pill.app

import android.content.Context
import android.os.Handler
import android.os.Looper
import com.getcapacitor.Bridge
import com.getcapacitor.JSObject
import java.io.File
import java.lang.ref.WeakReference

/**
 * The in-app UI update in the app itself: what this build says of itself (`BuildConfig`, its own web bundle's version),
 * and where the web view loads from, around [OtaManager].
 *
 * [MainActivity] asks [firstFolder] before Capacitor makes its bridge, so the first page the web view loads is the update's.
 */
internal object PillOta : OtaBridge {
    @Volatile private var made: OtaManager? = null
    private var bridge = WeakReference<Bridge>(null)
    private val main = Handler(Looper.getMainLooper())

    private fun manager(context: Context): OtaManager = made ?: synchronized(this) { made ?: make(context.applicationContext).also { made = it } }

    private fun make(context: Context): OtaManager {
        val root = runCatching { OtaRoot.parse(BuildConfig.PILL_OTA_ROOT.toByteArray()) }.getOrNull()
        val manager = OtaManager(
            OtaConfig(
                enabled = BuildConfig.PILL_OTA_ENABLED,
                channel = BuildConfig.PILL_OTA_CHANNEL,
                // A root of test keys is nobody's.
                root = root?.takeUnless { it.isTest },
                releasesBase = BuildConfig.PILL_OTA_RELEASES_BASE,
                nativeVersion = BuildConfig.VERSION_NAME,
                nativeBuild = BuildConfig.VERSION_CODE.toString(),
                bundledVersion = ownUiVersion(context),
            ),
            File(context.filesDir, "pill-ota"),
            OtaHttpFetcher("pill-mobile/${BuildConfig.VERSION_NAME}"),
        )
        manager.onChange = { PillNativePlugin.onOtaChanged(it.writeTo(JSObject())) }
        manager.onRollback = { folder -> main.post { load(folder) } }
        return manager
    }

    override fun firstFolder(context: Context): String? = manager(context).start()?.path

    override fun attach(bridge: Bridge) {
        this.bridge = WeakReference(bridge)
    }

    override fun enteredForeground(context: Context) = manager(context).enteredForeground()

    override fun enteredBackground(context: Context) = manager(context).enteredBackground()

    override fun state(context: Context): JSObject = manager(context).state().writeTo(JSObject())

    override fun checkNow(context: Context, done: (JSObject) -> Unit) = manager(context).checkNow { done(it.writeTo(JSObject())) }

    override fun applyStaged(context: Context, answer: (applied: Boolean) -> Unit) {
        val folder = manager(context).applyStaged()
        answer(folder != null)
        if (folder != null) main.post { load(folder) }
    }

    override fun confirmBoot(context: Context): Boolean = manager(context).confirmBoot()

    override fun rollbackToBundled(context: Context, answer: (rolledBack: Boolean) -> Unit) {
        val was = manager(context).rollbackToBundled()
        answer(was)
        if (was) main.post { load(null) }
    }

    /** Loads the page anew from [folder], or from the app's own bundle (Capacitor's `DEFAULT_WEB_ASSET_DIR`). Main thread only. */
    private fun load(folder: File?) {
        val bridge = bridge.get() ?: return
        if (folder == null) bridge.setServerAssetPath("public") else bridge.setServerBasePath(folder.path)
    }
}

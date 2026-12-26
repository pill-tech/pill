package dev.pill.app

import android.content.Context
import com.getcapacitor.Bridge
import com.getcapacitor.JSObject
import org.json.JSONObject

/** No in-app UI update: F-Droid and stores like it update the app whole. The page is told so, and nothing else happens. */
internal object PillOta : OtaBridge {
    override fun firstFolder(context: Context): String? = null

    override fun attach(bridge: Bridge) = Unit

    override fun enteredForeground(context: Context) = Unit

    override fun enteredBackground(context: Context) = Unit

    override fun state(context: Context): JSObject = none(ownUiVersion(context))

    /** `OtaState` with updates off: every field there. */
    fun none(version: String): JSObject = JSObject().apply {
        put("enabled", false)
        put("nativeVersion", BuildConfig.VERSION_NAME)
        put("bundledVersion", version)
        put("activeVersion", version)
        put("usingOta", false)
        put("checking", false)
        for (name in listOf("channel", "staged", "lastCheckedAt", "lastError", "rolledBackFrom")) put(name, JSONObject.NULL)
    }

    override fun checkNow(context: Context, done: (JSObject) -> Unit) = done(state(context))

    override fun applyStaged(context: Context, answer: (applied: Boolean) -> Unit) = answer(false)

    override fun confirmBoot(context: Context): Boolean = false

    override fun rollbackToBundled(context: Context, answer: (rolledBack: Boolean) -> Unit) = answer(false)
}

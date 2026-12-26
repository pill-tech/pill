package dev.pill.app

import android.content.Context
import com.getcapacitor.Bridge
import com.getcapacitor.JSObject

/**
 * The in-app UI update a build carries, as [MainActivity] and [PillNativePlugin] use it. Each flavor has its own `PillOta`: the
 * engine in `src/play`, nothing in `src/foss`, which F-Droid updates whole. So a foss build has no updater compiled in, and
 * no address of one (`scripts/check-foss-apk.sh`).
 */
internal interface OtaBridge {
    /** Where the first page loads from: an update's folder, or null for the app's own bundle. Before the bridge is made. */
    fun firstFolder(context: Context): String?

    fun attach(bridge: Bridge)

    fun enteredForeground(context: Context)

    fun enteredBackground(context: Context)

    /** What the page is told (`OtaState` in the web client). */
    fun state(context: Context): JSObject

    /** Checks now; `done` has the state once it is over. */
    fun checkNow(context: Context, done: (JSObject) -> Unit)

    /** Puts the waiting update in: `answer` says whether there was one, and only then is the page loaded anew. */
    fun applyStaged(context: Context, answer: (applied: Boolean) -> Unit)

    /** The page runs. False only where there are no updates at all. */
    fun confirmBoot(context: Context): Boolean

    /** Back to the app's own bundle: `answer` says whether another was in use, and only then is the page loaded anew. */
    fun rollbackToBundled(context: Context, answer: (rolledBack: Boolean) -> Unit)
}

/** The version the app's own web bundle says (`pill-build.json`'s `app_version`), as it is written; empty when it says none. */
internal fun ownUiVersion(context: Context): String = runCatching {
    val stamp = context.assets.open("public/pill-build.json").use { it.readBytes().toString(Charsets.UTF_8) }
    (StrictJson.parse(stamp) as? Map<*, *>)?.get("app_version") as? String
}.getOrNull().orEmpty()

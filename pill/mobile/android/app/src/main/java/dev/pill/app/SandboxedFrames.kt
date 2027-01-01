package dev.pill.app

import com.getcapacitor.Bridge

/**
 * What the shell holds the page's frames to: the sandboxed ones an agent's page is drawn in (`/sandbox/frame.html`) and
 * every other. Pure Kotlin, so it is tested on the JVM; [CleartextGuardClient] asks it.
 *
 * - Where a frame may go is the page's own `frame-src` (`client/app/index.html`) to say. But Chromium asks the app about an
 *   address of any scheme but `http`, `https` and `about` before it reads that policy, and Capacitor answers by opening it
 *   in whatever app takes it, whichever frame asked: a sandboxed page could open `pill://…`, a dialler or a mail, with
 *   no press. So a frame loads in its place or not at all ([mayLoad]), and nothing is ever opened for one.
 * - The sandbox host page is served as a hub serves it ([HEADERS]; `front.rs`, `SANDBOX_FRAME_CSP` and
 *   `SANDBOX_FRAME_CONNECTIONS`): Capacitor's own server says no policy for it. `sandboxed-frames.test.mjs` holds
 *   the two alike. They are the installed app's, while the page comes with the web UI, which updates over the air: a policy
 *   loosened on the hub reaches Android only with a native update, and until then an older install holds a newer page to
 *   the one it was built with.
 */
internal object SandboxedFrames {
    /** The sandbox host page's path in the app's own files. */
    const val PAGE = "/sandbox/frame.html"

    val HEADERS: Map<String, String> = mapOf(
        "Content-Security-Policy" to "sandbox allow-scripts allow-forms; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-src 'none'; frame-ancestors 'self'",
        "Connection-Allowlist" to "()",
    )

    /**
     * Whether Chromium may go on with a frame's navigation, for `frame-src` and [CleartextGuardClient]'s own check of plain
     * `http` to judge: to a site, a `blob:` of the page's or `about:`. Any other scheme is refused here, `data:` with them,
     * which `frame-src` does not list either; and so are Capacitor's own routes, which hand out files of the phone as if
     * they were the app's.
     */
    fun mayLoad(scheme: String?, path: String?): Boolean =
        scheme?.lowercase() in SCHEMES && CAPACITOR_ROUTES.none { path.orEmpty().startsWith(it) }

    /**
     * Whether `path` (decoded, as `Uri.getPath` gives it) is the sandbox host page's, however it is written. A web UI taken
     * over the air is read from a folder, and a file's path there drops empty and `.` segments and follows `..`, so
     * `//sandbox/frame.html` or `/x%2F../sandbox/frame.html` may be answered with the page too: never without its policy.
     */
    fun isPage(path: String?): Boolean {
        val at = mutableListOf<String>()
        for (part in path.orEmpty().split('/')) {
            when (part) {
                "", "." -> Unit
                ".." -> at.removeLastOrNull()
                else -> at += part
            }
        }
        return "/" + at.joinToString("/") == PAGE
    }

    /** The headers `path` is answered with, given those it has (`served`). */
    fun headersFor(path: String?, served: Map<String, String>?): Map<String, String> {
        val had = served.orEmpty()
        if (!isPage(path)) return had
        return had.filterKeys { name -> HEADERS.keys.none { it.equals(name, ignoreCase = true) } } + HEADERS
    }

    private val SCHEMES = setOf("http", "https", "about", "blob")
    private val CAPACITOR_ROUTES = listOf(Bridge.CAPACITOR_FILE_START, Bridge.CAPACITOR_CONTENT_START, Bridge.CAPACITOR_HTTP_INTERCEPTOR_START)
}

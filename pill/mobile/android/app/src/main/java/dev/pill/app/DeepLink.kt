package dev.pill.app

import java.io.ByteArrayOutputStream

/**
 * The part of `platform/deepLink.ts` the native side needs: whether a link may sit in a notification. A port of
 * `isNotificationLink` (and the `pill://` half of `parseDeepLink` under it), rule for rule, so a payload's
 * `deep_link` is kept or dropped exactly as the web client would. Pure Kotlin, no android.* imports.
 */
object DeepLink {
    /** An id a link may carry. `matches` is whole-string, so there is no `$`-before-newline gap. */
    val SAFE_ID = Regex("[A-Za-z0-9][A-Za-z0-9_-]{0,127}")

    private const val MAX_LINK = 4096
    private val PATH_KINDS = setOf("inbox", "thread", "discussion", "task")

    fun isSafeId(s: String): Boolean = SAFE_ID.matches(s)

    /** A-Z to a-z and nothing else (no locale, no Unicode case mapping). */
    fun asciiLower(s: String): String = buildString(s.length) {
        for (c in s) append(if (c in 'A'..'Z') c + 32 else c)
    }

    /**
     * An ask or notice, thread, discussion or task link, or Settings' Updates: never a pairing link (a notification must not be able to
     * pair the app with another hub) nor the share inbox.
     */
    fun isNotificationLink(raw: String): Boolean {
        // ASCII-only case folding, as `asciiLower` in deepLink.ts: "pıll://", "pİll://" and the Kelvin sign are not Pill's.
        if (raw != jsTrim(raw) || asciiLower(raw.take(7)) != "pill://") return false
        if (raw.length > MAX_LINK) return false
        if (raw.any { isJsWhitespace(it) || it.code <= 0x1f || it.code == 0x7f }) return false
        return isPillPathLink(raw.substring(7))
    }

    /** `parsePill` for the four path kinds and `settings/updates`; share and pair links (and anything else) are false. */
    private fun isPillPathLink(rest: String): Boolean {
        val h = rest.indexOf('#')
        val beforeHash = if (h < 0) rest else rest.substring(0, h)
        val hasHash = h >= 0
        val q = beforeHash.indexOf('?')
        val path = if (q < 0) beforeHash else beforeHash.substring(0, q)
        val query = if (q < 0) "" else beforeHash.substring(q + 1)

        val parts = path.split("/").toMutableList()
        val head = asciiLower(parts[0])
        // Exactly `settings/updates`, an optional trailing slash aside: no other page of Settings has a link.
        if (head == "settings") {
            if (parts.size == 3 && parts[2].isEmpty()) parts.removeAt(2)
            return parts.size == 2 && asciiLower(parts[1]) == "updates" && query.isEmpty() && !hasHash
        }
        if (head !in PATH_KINDS) return false
        // Exactly `<kind>/<id>`, an optional trailing slash aside; no fragment.
        if (parts.size == 3 && parts[2].isEmpty()) parts.removeAt(2)
        if (parts.size != 2 || hasHash) return false
        if (!isSafeId(parts[1])) return false

        val params = formUrlDecode(query)
        val isTask = head == "task"
        for ((key, _) in params) if (key != "project" && !(isTask && key == "outcome")) return false
        if (!idParamOk(params, "project")) return false
        if (isTask && !idParamOk(params, "outcome")) return false
        return true
    }

    /**
     * A link a widget may open (Wave N7b): every notification link, and `pill://inbox`, `pill://home`,
     * `pill://project/<id>`, `pill://new[?project=<id>]`, read as strictly as `parseDeepLink` in
     * `platform/deepLink.ts` (`test-vectors/widget-vectors.json`). Never a pairing link, the share inbox nor
     * `pill://intent/…`; and there is no `pill://dictate`: a widget's Dictate is a trusted native handoff
     * (`WidgetDictateActivity`, `IntentHandoff`).
     */
    fun isWidgetLink(raw: String): Boolean {
        if (raw != jsTrim(raw) || asciiLower(raw.take(7)) != "pill://") return false
        if (raw.length > MAX_LINK) return false
        if (raw.any { isJsWhitespace(it) || it.code <= 0x1f || it.code == 0x7f }) return false
        val rest = raw.substring(7)
        if (isPillPathLink(rest)) return true
        val h = rest.indexOf('#')
        if (h >= 0) return false
        val q = rest.indexOf('?')
        val path = if (q < 0) rest else rest.substring(0, q)
        val params = formUrlDecode(if (q < 0) "" else rest.substring(q + 1))
        val parts = path.split("/").toMutableList()
        return when (asciiLower(parts[0])) {
            "inbox", "home" -> parts.size == 1 && params.isEmpty()
            "project" -> {
                if (parts.size == 3 && parts[2].isEmpty()) parts.removeAt(2)
                parts.size == 2 && isSafeId(parts[1]) && params.isEmpty()
            }
            "new" -> parts.size == 1 && params.all { it.first == "project" } && idParamOk(params, "project")
            else -> false
        }
    }

    /** The Inbox (`pill://inbox`). */
    fun inboxListLink(): String = "pill://inbox"

    /** Home (`pill://home`). */
    fun homeLink(): String = "pill://home"

    /** A project, or null for an id no link may carry. */
    fun projectLink(id: String): String? = if (isSafeId(id)) "pill://project/$id" else null

    /** An ask or notice in the Inbox. */
    fun askLink(id: String, project: String? = null): String? = pathLink("inbox", id, project)

    /** A thread, or a Hive discussion (`pill://discussion/<id>`). */
    fun threadLink(id: String, project: String? = null, discussion: Boolean = false): String? =
        pathLink(if (discussion) "discussion" else "thread", id, project)

    /** The new thread composer: in a project, or the Assistant's (`project` null). */
    fun newThreadLink(project: String? = null): String? = composeLink("new", project)

    private fun pathLink(kind: String, id: String, project: String?): String? {
        if (!isSafeId(id) || (project != null && !isSafeId(project))) return null
        return "pill://$kind/$id" + if (project != null) "?project=$project" else ""
    }

    private fun composeLink(kind: String, project: String?): String? {
        if (project != null && !isSafeId(project)) return null
        return "pill://$kind" + if (project != null) "?project=$project" else ""
    }

    /** At most one value for `name`, and that a safe id. */
    private fun idParamOk(params: List<Pair<String, String>>, name: String): Boolean {
        val all = params.filter { it.first == name }
        if (all.isEmpty()) return true
        return all.size == 1 && isSafeId(all[0].second)
    }

    /**
     * `new URLSearchParams(query)`: split on `&`, skip empty pieces, split each at the first `=`, `+` is a space,
     * percent-decode bytes (a bad escape stays as written) and read them as UTF-8 with U+FFFD for bad sequences.
     */
    internal fun formUrlDecode(query: String): List<Pair<String, String>> {
        val out = ArrayList<Pair<String, String>>()
        for (piece in query.split("&")) {
            if (piece.isEmpty()) continue
            val eq = piece.indexOf('=')
            val name = if (eq < 0) piece else piece.substring(0, eq)
            val value = if (eq < 0) "" else piece.substring(eq + 1)
            out.add(percentDecode(name) to percentDecode(value))
        }
        return out
    }

    private fun percentDecode(s: String): String {
        val bytes = ByteArrayOutputStream()
        val utf8 = s.replace('+', ' ').toByteArray(Charsets.UTF_8)
        var i = 0
        while (i < utf8.size) {
            val b = utf8[i]
            if (b == '%'.code.toByte() && i + 2 < utf8.size) {
                val hi = hexVal(utf8[i + 1])
                val lo = hexVal(utf8[i + 2])
                if (hi >= 0 && lo >= 0) {
                    bytes.write(hi * 16 + lo)
                    i += 3
                    continue
                }
            }
            bytes.write(b.toInt())
            i++
        }
        // String(bytes, UTF_8) replaces malformed input with U+FFFD, as the URL standard's decoder does.
        return String(bytes.toByteArray(), Charsets.UTF_8)
    }

    private fun hexVal(b: Byte): Int = when (b.toInt().toChar()) {
        in '0'..'9' -> b - '0'.code.toByte()
        in 'a'..'f' -> b - 'a'.code.toByte() + 10
        in 'A'..'F' -> b - 'A'.code.toByte() + 10
        else -> -1
    }

    /** JavaScript's `\s` (and what `String.prototype.trim` removes): WhiteSpace and LineTerminator. */
    fun isJsWhitespace(c: Char): Boolean = when (c) {
        '\u0009', '\u000A', '\u000B', '\u000C', '\u000D', '\u0020', '\u00A0', '\u1680',
        '\u2028', '\u2029', '\u202F', '\u205F', '\u3000', '\uFEFF' -> true
        else -> c in '\u2000'..'\u200A'
    }

    fun jsTrim(s: String): String = s.trim { isJsWhitespace(it) }
}

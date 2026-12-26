package dev.pill.app

/** Approve / Decline from the lock screen, on a single-step ask. */
data class QuickApproveAction(
    val askId: String,
    val approveLabel: String,
    val declineLabel: String,
    val approveValue: String,
    val declineValue: String,
)

/** A reply typed on the lock screen to the assistant's In-app message, sent on that In-app channel. */
data class QuickReplyAction(
    /** The In-app channel, by its name, exactly as the hub named it. */
    val channel: String,
    val replyLabel: String,
    val placeholder: String,
)

/**
 * A notification as the device decrypts it (`pill.push.v1`), after [PushPayload.parse]: every optional field the hub
 * left out, or sent malformed, is null, so iOS, Android and the web read one payload the same way.
 */
data class PushPayloadV1(
    val v: Int = 1,
    val id: String,
    val kind: String,
    val title: String?,
    val body: String?,
    val projectId: String?,
    val projectName: String?,
    val deepLink: String?,
    val collapseId: String?,
    val badge: Int?,
    /** "default", "subtle" or "none". */
    val sound: String,
    /** Only on an ask (`inbox_ask_blocking`, `inbox_ask_nonblocking`). */
    val quickApprove: QuickApproveAction?,
    /** Only on the assistant's In-app message (`in_app_assistant`). */
    val quickReply: QuickReplyAction? = null,
)

/**
 * Reads a decrypted payload the one way every device reads it (`parsePushPayload` in `platform/pushCrypto.ts` is the
 * reference; the `payloads` vectors pin it). Pure Kotlin, so JVM tests run it as is.
 *
 * It uses its own strict JSON reader rather than org.json: Android's org.json is lenient (unquoted keys, `=` as a
 * separator, comments) and the desktop org.json differs again on duplicate keys, while the contract is `JSON.parse`.
 * [StrictJson] reads exactly RFC 8259 and keeps the last of duplicate keys, as `JSON.parse` does.
 */
object PushPayload {
    val KINDS = setOf(
        "inbox_notice",
        "inbox_ask_blocking",
        "inbox_ask_nonblocking",
        "thread_done",
        "discussion_done",
        "agent_activity",
        "task_done",
        "agent_ping",
        "in_app_assistant",
        "update_available",
        "dismiss",
    )
    const val MAX_BADGE = 99999
    /** APNs' limit on `apns-collapse-id`, kept on Android too so both platforms collapse alike. */
    const val MAX_COLLAPSE_ID = 64

    /** The longest lock-screen button label, and the longest answer value, in UTF-16 code units. */
    const val MAX_ACTION_LABEL = 64
    const val MAX_ACTION_VALUE = 1024
    /** The longest reply placeholder, and the longest In-app channel name a reply names, in UTF-16 code units. */
    const val MAX_REPLY_PLACEHOLDER = 128
    const val MAX_REPLY_CHANNEL = 64

    fun parse(json: String): PushPayloadV1? {
        val raw = try {
            StrictJson.parse(json)
        } catch (_: StrictJson.Malformed) {
            return null
        }
        if (raw !is Map<*, *>) return null
        // Exactly the number 1: `true`, "1", 1.5 and 1e400 (Infinity) are refused; 1, 1.0 and 1e0 are all the number 1.
        val v = raw["v"]
        if (v !is Double || v != 1.0) return null
        val id = raw["id"] as? String ?: return null
        if (!DeepLink.isSafeId(id)) return null
        val kind = raw["kind"] as? String ?: return null
        if (kind !in KINDS) return null

        val project = strOrNull(raw["project_id"])
        val collapse = strOrNull(raw["collapse_id"])
        val deep = strOrNull(raw["deep_link"])
        return PushPayloadV1(
            v = 1,
            id = id,
            kind = kind,
            title = strOrNull(raw["title"]),
            body = strOrNull(raw["body"]),
            projectId = project?.takeIf { DeepLink.isSafeId(it) },
            projectName = strOrNull(raw["project_name"]),
            deepLink = deep?.takeIf { DeepLink.isNotificationLink(it) },
            collapseId = collapse?.takeIf { it.isNotEmpty() && it.length <= MAX_COLLAPSE_ID },
            badge = badgeOf(raw["badge"]),
            sound = when (raw["sound"]) {
                "none" -> "none"
                "subtle" -> "subtle"
                else -> "default"
            },
            quickApprove = quickApprove(kind, raw["quick_approve"]),
            quickReply = quickReply(kind, raw["quick_reply"]),
        )
    }

    /**
     * The In-app channel a reply names: 1 to 64 UTF-16 units, no control character (C0, DEL, C1) and not only spaces,
     * kept exactly; else no reply is offered (a name cut short or cleaned up would name another channel).
     */
    fun isReplyChannel(name: String): Boolean {
        if (name.isEmpty() || name.length > MAX_REPLY_CHANNEL) return false
        if (name.all { it == ' ' }) return false
        return name.none { it.code < 0x20 || it.code in 0x7f..0x9f }
    }

    private fun quickReply(kind: String, v: Any?): QuickReplyAction? {
        if (kind != "in_app_assistant" || v !is Map<*, *>) return null
        val channel = v["channel"] as? String ?: return null
        if (!isReplyChannel(channel)) return null
        fun words(x: Any?, most: Int, fallback: String): String =
            (x as? String)?.takeIf { it.isNotEmpty() && it.length <= most }?.let { wellFormed(it) } ?: fallback
        return QuickReplyAction(
            channel = wellFormed(channel),
            replyLabel = words(v["reply_label"], MAX_ACTION_LABEL, "Reply"),
            placeholder = words(v["placeholder"], MAX_REPLY_PLACEHOLDER, "Message"),
        )
    }

    /**
     * What a notification's title shows: the payload's title, else its project's name, else "Pill" ([appName]);
     * empty or blank counts as missing (iOS reads it the same way).
     */
    fun displayTitle(p: PushPayloadV1, appName: String = "Pill"): String =
        p.title?.takeIf { it.isNotBlank() } ?: p.projectName?.takeIf { it.isNotBlank() } ?: appName

    /**
     * [s] with every lone surrogate replaced by U+FFFD and valid pairs kept (`wellFormed` in pushCrypto.ts):
     * JSON.parse keeps lone surrogates and Swift cannot hold them, so every device replaces them alike.
     */
    fun wellFormed(s: String): String {
        val out = StringBuilder(s.length)
        var i = 0
        while (i < s.length) {
            val c = s[i]
            if (c.isHighSurrogate() && i + 1 < s.length && s[i + 1].isLowSurrogate()) {
                out.append(c).append(s[i + 1])
                i += 2
                continue
            }
            out.append(if (c.isSurrogate()) '\uFFFD' else c)
            i++
        }
        return out.toString()
    }

    private fun strOrNull(v: Any?): String? = (v as? String)?.let { wellFormed(it) }

    /** `Number.isInteger(b) && 0 <= b <= 99999`; booleans and strings are not numbers here. */
    private fun badgeOf(b: Any?): Int? {
        if (b !is Double || b.isNaN() || b.isInfinite() || b != Math.floor(b)) return null
        if (b < 0.0 || b > MAX_BADGE) return null
        return b.toInt() // -0.0 becomes 0, as JSON.stringify(-0) is "0"
    }

    private fun quickApprove(kind: String, v: Any?): QuickApproveAction? {
        if (kind != "inbox_ask_blocking" && kind != "inbox_ask_nonblocking") return null
        if (v !is Map<*, *>) return null
        val askId = v["ask_id"] as? String ?: return null
        if (!DeepLink.isSafeId(askId)) return null
        // A value is what the answer sends: empty or not a string takes the default, but one too long drops the
        // actions (a value cut short would be a different answer).
        val approve = value(v["approve_value"], "yes") ?: return null
        val decline = value(v["decline_value"], "no") ?: return null
        return QuickApproveAction(
            askId = askId,
            approveLabel = label(v["approve_label"], "Approve"),
            declineLabel = label(v["decline_label"], "Decline"),
            approveValue = approve,
            declineValue = decline,
        )
    }

    /** A non-empty string of at most 64 units, else the default. */
    private fun label(v: Any?, fallback: String): String =
        (v as? String)?.takeIf { it.isNotEmpty() && it.length <= MAX_ACTION_LABEL }?.let { wellFormed(it) } ?: fallback

    /** Empty or not a string: the default; longer than 1024 units: null (no actions). */
    private fun value(v: Any?, fallback: String): String? {
        val s = v as? String
        if (s.isNullOrEmpty()) return fallback
        return if (s.length <= MAX_ACTION_VALUE) wellFormed(s) else null
    }
}

/**
 * RFC 8259 JSON, read the way `JSON.parse` reads it: objects become [Map] (last duplicate key wins), arrays [List],
 * numbers [Double], plus [String], [Boolean] and `null`. Anything else (comments, single quotes, trailing commas, a
 * BOM, leading zeros, control characters in strings) throws [Malformed].
 */
object StrictJson {
    class Malformed(message: String) : Exception(message)

    private val NUMBER = Regex("-?(?:0|[1-9][0-9]*)(?:\\.[0-9]+)?(?:[eE][+-]?[0-9]+)?")

    /** Deeper nesting is refused rather than risking the stack, as on iOS. */
    private const val MAX_DEPTH = 256

    /**
     * [uniqueKeys] refuses an object that says one key twice, where two readers could each take another (what a signature
     * is checked by: `OtaVerifier`).
     */
    fun parse(text: String, uniqueKeys: Boolean = false): Any? {
        val r = Reader(text, uniqueKeys)
        r.skipSpace()
        val value = r.value()
        r.skipSpace()
        if (r.i != text.length) throw Malformed("trailing data")
        return value
    }

    private class Reader(val s: String, val uniqueKeys: Boolean) {
        var i = 0
        var depth = 0

        fun skipSpace() {
            while (i < s.length) {
                when (s[i]) {
                    ' ', '\t', '\n', '\r' -> i++
                    else -> return
                }
            }
        }

        fun value(): Any? {
            if (i >= s.length) throw Malformed("unexpected end")
            return when (s[i]) {
                '{' -> nested(::obj)
                '[' -> nested(::arr)
                '"' -> str()
                't' -> literal("true", true)
                'f' -> literal("false", false)
                'n' -> literal("null", null)
                else -> num()
            }
        }

        private fun nested(read: () -> Any?): Any? {
            if (++depth > MAX_DEPTH) throw Malformed("too deep")
            return read().also { depth-- }
        }

        private fun literal(word: String, v: Any?): Any? {
            if (!s.startsWith(word, i)) throw Malformed("bad literal")
            i += word.length
            return v
        }

        private fun num(): Double {
            val m = NUMBER.matchAt(s, i) ?: throw Malformed("bad number")
            i = m.range.last + 1
            // Out-of-range values become Infinity or 0, as they do in JavaScript.
            return m.value.toDouble()
        }

        private fun obj(): Map<String, Any?> {
            i++ // {
            val out = LinkedHashMap<String, Any?>()
            skipSpace()
            if (i < s.length && s[i] == '}') {
                i++
                return out
            }
            while (true) {
                skipSpace()
                if (i >= s.length || s[i] != '"') throw Malformed("expected a key")
                val key = str()
                skipSpace()
                if (i >= s.length || s[i] != ':') throw Malformed("expected ':'")
                i++
                skipSpace()
                val value = value()
                if (uniqueKeys && key in out) throw Malformed("a key said twice")
                out[key] = value // a repeated key: the last value wins, as in JSON.parse
                skipSpace()
                if (i >= s.length) throw Malformed("unexpected end")
                when (s[i]) {
                    ',' -> i++
                    '}' -> {
                        i++
                        return out
                    }
                    else -> throw Malformed("expected ',' or '}'")
                }
            }
        }

        private fun arr(): List<Any?> {
            i++ // [
            val out = ArrayList<Any?>()
            skipSpace()
            if (i < s.length && s[i] == ']') {
                i++
                return out
            }
            while (true) {
                skipSpace()
                out.add(value())
                skipSpace()
                if (i >= s.length) throw Malformed("unexpected end")
                when (s[i]) {
                    ',' -> i++
                    ']' -> {
                        i++
                        return out
                    }
                    else -> throw Malformed("expected ',' or ']'")
                }
            }
        }

        private fun str(): String {
            i++ // opening quote
            val sb = StringBuilder()
            while (true) {
                if (i >= s.length) throw Malformed("unterminated string")
                val c = s[i++]
                when {
                    c == '"' -> return sb.toString()
                    c == '\\' -> {
                        if (i >= s.length) throw Malformed("unterminated escape")
                        when (val e = s[i++]) {
                            '"' -> sb.append('"')
                            '\\' -> sb.append('\\')
                            '/' -> sb.append('/')
                            'b' -> sb.append('\b')
                            'f' -> sb.append('\u000C')
                            'n' -> sb.append('\n')
                            'r' -> sb.append('\r')
                            't' -> sb.append('\t')
                            'u' -> {
                                if (i + 4 > s.length) throw Malformed("short \\u escape")
                                var code = 0
                                for (k in 0 until 4) {
                                    val d = Character.digit(s[i + k], 16)
                                    // Character.digit also takes non-ASCII digits; JSON allows only [0-9a-fA-F].
                                    if (d < 0 || s[i + k].code > 0x7f) throw Malformed("bad \\u escape")
                                    code = code * 16 + d
                                }
                                i += 4
                                sb.append(code.toChar()) // lone surrogates kept, as in JavaScript strings
                            }
                            else -> throw Malformed("bad escape \\$e")
                        }
                    }
                    c.code < 0x20 -> throw Malformed("control character in string")
                    else -> sb.append(c)
                }
            }
        }
    }
}

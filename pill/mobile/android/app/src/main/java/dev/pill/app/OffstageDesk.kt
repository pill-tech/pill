package dev.pill.app

import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.security.SecureRandom
import java.util.Base64
import kotlin.math.abs
import org.json.JSONException
import org.json.JSONObject

// A file drawn in a web view that is never shown, so that nothing in it can hold up the app: what may be asked of that
// view, and who has it. The view itself is a process of its own (`OffstageService`), begun and ended from this one
// (`OffstageProcess`). Nothing here is Android's, so all of it is tested as plain Kotlin. The desktop's twin is
// `pill/desktop/src/offstage.rs`, the iPhone's `PillCore/Offstage.swift`, and what asks is the page's
// (`client/app/src/deliverables/library/nativeStage.ts`).

/** Why a command was not carried out: the page reads the word, and knows no other (`faultOf` in `nativeStage.ts`). */
internal enum class OffstageFault(val word: String) {
    /** The view is at another command. */
    BUSY("busy"),
    /** Stopped: its time was up. */
    TIMEOUT("timeout"),
    /** The view's process went by itself. */
    DIED("died"),
    /** There is no such view any more, which says nothing of the file. */
    GONE("gone"),
    /** Past what may be asked. */
    REFUSED("refused"),
    /** The file does not draw; the view is as it was. */
    FAILED("failed"),
    /** There is no such view to be had here. */
    UNAVAILABLE("unavailable");

    companion object {
        fun of(word: String?): OffstageFault? = entries.firstOrNull { it.word == word }
    }
}

/** What a command came to. */
internal sealed interface OffstageTold {
    data class Opened(val sessionId: String, val drawn: Boolean, val title: String, val blurb: String) : OffstageTold
    /** `png`: base64, as the view's page gave it, its head read and found to be a PNG of the size that was asked for. */
    data class Painted(val png: String) : OffstageTold
    data class Refused(val why: OffstageFault) : OffstageTold
}

/** `offstageOpen`'s words. `timeoutMs` null: left out. */
internal class OffstageOpen(val sessionId: String?, val code: String, val kind: String, val text: String, val side: Double, val timeoutMs: Double?)

/** `offstagePaint`'s words. */
internal class OffstagePaint(val sessionId: String, val across: Double, val down: Double, val x: Double, val y: Double, val w: Double, val h: Double, val timeoutMs: Double?)

/** What may be asked, the page the view runs, and what is made of its answers. */
internal object OffstageRules {
    /** The most bytes of the app's own script. */
    const val CODE_MOST = 2 shl 20
    /**
     * The most characters of a file's text, as the page counts them: it asks for none longer (`ANDROID_TEXT_MOST` in
     * `client/app/src/platform/native.ts`). Each copy on its way is two bytes a character in this process's heap once one of them is not ASCII.
     */
    const val TEXT_MOST = 8 shl 20
    /** Every side of a picture is under this, and its points are no more than `CANVAS_MOST` (`bounds.ts`). */
    const val SIDE_MOST = 16_384
    const val CANVAS_MOST = 4_000_000
    /** The largest PNG of so many points: each as it is, and the little a PNG adds. */
    const val PNG_MOST = CANVAS_MOST * 4 + (1 shl 20)
    /** The most the view's page may say at once: that PNG as base64, and the words around it. */
    const val SAID_MOST = (PNG_MOST + 2) / 3 * 4 + (64 shl 10)
    /** The most characters of a title or a blurb. */
    const val WORDS_MOST = 4_096
    /** No place in a drawing is further out. */
    const val FAR = 1e7
    /** How long a command may take: what it asks, held between these, and what it has where it does not say. */
    const val SHORTEST_MS = 100L
    const val LONGEST_MS = 10_000L
    const val USUAL_MS = 5_000L
    /** How long a view is kept past its last command. */
    const val REST_MS = 10_000L
    /** What the view's page knows its one way out by, until it has taken it (`OffstageService`). */
    const val WAY_OUT = "pillOffstageSay"

    /**
     * The view's page. It loads nothing and may run one script, the app's own, which is the one thing in it: a file's text
     * comes later, as words. The one way out is taken off the page's `window` before that script runs, and with it the calls
     * between browsers, whose packets `OffstageService` is not asked about; each thing said bears the view's own word
     * (`token`), which only that script was given.
     */
    private const val PAGE = """<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'nonce-__NONCE__'; style-src 'unsafe-inline'; img-src data:; font-src data:; base-uri 'none'; form-action 'none'"></head><body><script nonce="__NONCE__">((offstageToken, offstageNative) => {document.currentScript.remove();__CODE__
})("__TOKEN__", ((secret) => {
  const to = window.$WAY_OUT;
  delete window.$WAY_OUT;
  for (const name of Object.getOwnPropertyNames(window)) if (/RTC|WebTransport/.test(name)) delete window[name];
  let on = null;
  const hear = (token, asked) => { if (token === secret && on) on(asked); };
  Object.defineProperty(window, "pillOffstage", { value: hear, configurable: false, writable: false, enumerable: false });
  return Object.freeze({ say: (said) => to.say(String(said)), hear: (f) => { on ??= f; } });
})("__TOKEN__"));</script></body></html>"""

    fun within(ms: Double?): Long = if (ms == null || ms.isNaN()) USUAL_MS else ms.coerceIn(SHORTEST_MS.toDouble(), LONGEST_MS.toDouble()).toLong()

    fun allows(req: OffstageOpen): Boolean =
        req.code.isNotEmpty() && fits(req.code, CODE_MOST) && req.text.length <= TEXT_MOST && req.kind in KINDS &&
            req.side >= 0.0 && req.side < SIDE_MOST && staysAScript(req.code)

    fun allows(req: OffstagePaint): Boolean {
        val side = { n: Double -> n >= 1.0 && n < SIDE_MOST && n % 1.0 == 0.0 }
        return side(req.across) && side(req.down) && req.across * req.down <= CANVAS_MOST &&
            listOf(req.x, req.y, req.w, req.h).all { it.isFinite() && abs(it) <= FAR }
    }

    private val KINDS = setOf("drawing", "slide", "site")

    /** Whether `s` is at most `most` bytes of UTF-8, counted without writing them out. */
    private fun fits(s: String, most: Int): Boolean {
        if (s.length > most) return false
        var n = 0L
        for (c in s) n += if (c < '\u0080') 1 else if (c < '\u0800' || c.isSurrogate()) 2 else 3
        return n <= most
    }

    /** Whether `code` is all of it script where it stands in `PAGE`. The app writes it so (`inlineScript`). */
    fun staysAScript(code: String): Boolean =
        !code.contains("</script", ignoreCase = true) && !(code.contains("<!--") && code.contains("<script", ignoreCase = true))

    /** `PAGE` with the app's script and the words of this one view in it: the script is never looked in for them. */
    fun page(code: String, token: String, nonce: String): String {
        val (head, tail) = PAGE.split("__CODE__", limit = 2)
        val words = { part: String -> part.replace("__NONCE__", nonce).replace("__TOKEN__", token) }
        return words(head) + code + words(tail)
    }

    /** A command as the page is given it: JSON, which is script as it stands, and never the file's text by itself. */
    fun command(token: String, asked: String): String = "window.pillOffstage(\"$token\",$asked);"

    fun asked(n: Long, req: OffstageOpen): String =
        script(JSONObject().put("n", n).put("t", "open").put("as", req.kind).put("text", req.text).put("side", req.side))

    fun asked(n: Long, req: OffstagePaint): String =
        script(JSONObject().put("n", n).put("t", "paint").put("across", req.across.toInt()).put("down", req.down.toInt()).put("x", req.x).put("y", req.y).put("w", req.w).put("h", req.h))

    /** The two line ends JSON may hold as they are and an older WebView's script may not. */
    private fun script(json: JSONObject): String = json.toString().replace("\u2028", "\\u2028").replace("\u2029", "\\u2029")

    /** Whether `png` (base64) begins as a PNG that says it is `across` by `down`. The page reads the rest of it. */
    fun isPngOf(png: String, across: Int, down: Int): Boolean {
        if (png.length < 44 || png.length > (PNG_MOST + 2) / 3 * 4) return false
        val head = try {
            Base64.getDecoder().decode(png.substring(0, 32))
        } catch (_: IllegalArgumentException) {
            return false
        }
        // Padded, those 32 characters are fewer bytes than a PNG's head.
        if (head.size < 24) return false
        val u32 = { at: Int -> (0..3).fold(0L) { n, i -> n shl 8 or (head[at + i].toLong() and 0xff) } }
        return PNG.indices.all { head[it] == PNG[it] } && u32(12) == 0x49484452L && u32(16) == across.toLong() && u32(20) == down.toLong()
    }

    private val PNG = byteArrayOf(0x89.toByte(), 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a)

    /** A word nobody can guess. */
    fun secret(): String = ByteArray(16).also(SecureRandom()::nextBytes).joinToString("") { "%02x".format(it) }
}

/** What the view's page says, read: null for anything that is not of its making. */
internal class OffstageSaid private constructor(val token: String, val n: Long, val t: String, val drawn: Boolean, val title: String, val blurb: String, val png: String) {
    companion object {
        fun of(text: String): OffstageSaid? {
            if (text.length > OffstageRules.SAID_MOST) return null
            return try {
                val o = JSONObject(text)
                val words = { key: String -> o.opt(key) as? String ?: "" }
                val n = (o.opt("n") as? Number)?.toDouble() ?: return null
                if (words("type") != "pill-offstage-native" || n < 0 || n % 1.0 != 0.0) return null
                OffstageSaid(words("token"), n.toLong(), words("t"), o.opt("drawn") == true, words("title").take(OffstageRules.WORDS_MOST), words("blurb").take(OffstageRules.WORDS_MOST), words("png"))
            } catch (_: JSONException) {
                null
            } catch (_: StackOverflowError) {
                null
            }
        }
    }
}

/**
 * The one view and who has it: one file at a time, its answer waited for so long and no longer. All of it on one thread, which
 * is not the app's own (`OffstageProcess.desk`).
 */
internal class OffstageDesk(private val stage: Stage, private val secret: () -> String = OffstageRules::secret) {
    /** A view that is there, in a process of its own. */
    interface View {
        /** Runs a script in its page. */
        fun run(js: String)
        /** Ends its process, whatever that is doing, and waits until it has gone, for a second at the most. */
        fun end()
    }

    interface Stage {
        /** A new view, about to load `page`; null where there is none to be had. What it says goes to `hear` with `id`, its end to `lost`. */
        fun raise(id: Long, page: String): View?
        fun after(ms: Long, then: () -> Unit)
    }

    private class Session(val id: String, val viewId: Long, val code: String, val token: String, val view: View, var pending: String?) {
        /** Its page has said it is there. */
        var up = false
        var waiting: Waiting? = null
        /** The last command it was given. */
        var touched = 0L
    }

    /** A command the view is at: `paint` is the size it asked for, and null for a file to open. */
    private class Waiting(val n: Long, val paint: OffstagePaint?, val tell: (OffstageTold) -> Unit)

    private var session: Session? = null
    /** Numbers the commands and the views, never the same twice. */
    private var last = 0L

    fun open(req: OffstageOpen, tell: (OffstageTold) -> Unit) {
        if (!OffstageRules.allows(req)) return refuse(tell, OffstageFault.REFUSED)
        val n = ++last
        val at = session
        // Named, it is that view or none: a file is never given the time a new one takes to start.
        if (req.sessionId != null && (at == null || at.id != req.sessionId || at.code != req.code)) return refuse(tell, OffstageFault.GONE)
        if (at?.waiting != null) return refuse(tell, OffstageFault.BUSY)
        val asked = OffstageRules.asked(n, req)
        if (at != null && at.up && at.code == req.code) {
            start(at, Waiting(n, null, tell), req.timeoutMs)
            return at.view.run(OffstageRules.command(at.token, asked))
        }
        session = null
        at?.view?.end()
        val token = secret()
        val viewId = ++last
        val view = stage.raise(viewId, OffstageRules.page(req.code, token, secret())) ?: return refuse(tell, OffstageFault.UNAVAILABLE)
        val made = Session(secret(), viewId, req.code, token, view, OffstageRules.command(token, asked))
        session = made
        start(made, Waiting(n, null, tell), req.timeoutMs)
    }

    fun paint(req: OffstagePaint, tell: (OffstageTold) -> Unit) {
        if (!OffstageRules.allows(req)) return refuse(tell, OffstageFault.REFUSED)
        val at = session
        if (at == null || at.id != req.sessionId || !at.up) return refuse(tell, OffstageFault.GONE)
        if (at.waiting != null) return refuse(tell, OffstageFault.BUSY)
        val n = ++last
        start(at, Waiting(n, req, tell), req.timeoutMs)
        at.view.run(OffstageRules.command(at.token, OffstageRules.asked(n, req)))
    }

    /** Ends the view: with `kill` whatever it is at, without only if that is nothing. One that is not `sessionId`'s stays. */
    fun close(sessionId: String?, kill: Boolean) {
        val at = session ?: return
        if ((sessionId == null || sessionId == at.id) && (kill || at.waiting == null)) end(OffstageFault.GONE)
    }

    /** The page that asked has left, or the app was put away, where a command's time runs on and the view is stopped: that is no word of the file. */
    fun left() = end(OffstageFault.GONE)

    /** What view `id`'s page said. Anything out of turn is nothing. */
    fun hear(id: Long, text: String) {
        val at = session?.takeIf { it.viewId == id } ?: return
        val said = OffstageSaid.of(text)?.takeIf { it.token == at.token } ?: return
        if (said.n == 0L) {
            if (said.t != "ready" || at.up) return
            at.up = true
            at.pending?.let(at.view::run)
            at.pending = null
            return
        }
        val waiting = at.waiting?.takeIf { it.n == said.n } ?: return
        at.waiting = null
        rest(at)
        val paint = waiting.paint
        waiting.tell(
            when {
                paint == null && said.t == "opened" -> OffstageTold.Opened(at.id, said.drawn, said.title, said.blurb)
                paint != null && said.t == "painted" && OffstageRules.isPngOf(said.png, paint.across.toInt(), paint.down.toInt()) -> OffstageTold.Painted(said.png)
                else -> OffstageTold.Refused(OffstageFault.FAILED)
            },
        )
    }

    /** View `id` is no good any more: its process went, or it never started. */
    fun lost(id: Long, why: OffstageFault) {
        if (session?.viewId == id) end(why)
    }

    private fun start(at: Session, waiting: Waiting, timeoutMs: Double?) {
        at.touched = waiting.n
        at.waiting = waiting
        stage.after(OffstageRules.within(timeoutMs)) { if (at.waiting === waiting && session === at) end(OffstageFault.TIMEOUT) }
    }

    private fun rest(at: Session) {
        val n = at.touched
        stage.after(OffstageRules.REST_MS) { if (session === at && at.touched == n && at.waiting == null) end(OffstageFault.GONE) }
    }

    private fun end(why: OffstageFault) {
        val at = session ?: return
        session = null
        at.view.end()
        val waiting = at.waiting
        at.waiting = null
        waiting?.let { refuse(it.tell, why) }
    }

    private fun refuse(tell: (OffstageTold) -> Unit, why: OffstageFault) = tell(OffstageTold.Refused(why))
}

/**
 * Words from one process to the other, through a pipe: how many bytes, then those. A binder transaction holds a megabyte for
 * the whole process, and a file or a picture may be more; one that stops short, its process ended, is none at all.
 */
internal object OffstagePipe {
    @Throws(IOException::class)
    fun write(to: OutputStream, text: String) = DataOutputStream(to).use {
        val bytes = text.toByteArray()
        it.writeInt(bytes.size)
        it.write(bytes)
    }

    @Throws(IOException::class)
    fun read(from: InputStream, most: Int): String = DataInputStream(from).use {
        val size = it.readInt()
        if (size !in 0..most) throw IOException("Too much")
        // Made as it comes, not by what it says it is.
        val got = ByteArrayOutputStream(minOf(size, 1 shl 16))
        val part = ByteArray(1 shl 16)
        while (got.size() < size) {
            val n = it.read(part, 0, minOf(part.size, size - got.size()))
            if (n < 0) throw IOException("Cut short")
            got.write(part, 0, n)
        }
        got.toString("UTF-8")
    }
}

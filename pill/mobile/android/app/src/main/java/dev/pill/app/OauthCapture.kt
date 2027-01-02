package dev.pill.app

import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.net.BindException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketTimeoutException
import java.net.URI
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Semaphore
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/**
 * The OAuth catcher on Android: for one sign-in at a time, a loopback HTTP/1.1 listener that takes the browser's return
 * (`http://127.0.0.1:<port><path>?code=…&state=…`), so nobody copies an address out of a browser. The page that asked
 * gets the query string as it came and hands it to the hub; the code's exchange, its verifier and any client secret stay
 * the hub's, and are never here.
 *
 * The rules for a return, the limits and the page the browser is left on are the desktop's
 * (`desktop/src/oauth_capture.rs`) and iOS's (PillCore `OauthCapture.swift`); `scripts/oauth-capture-contract.test.mjs`
 * keeps the three in step. Bringing Pill forward once a return is caught is the plugin's (`PillNativePlugin`).
 *
 * Bound to `127.0.0.1` only. A return is taken only as a `GET` of the exact path, addressed to this device (`Host`), with
 * exactly one `state`, equal in constant time to the sign-in's; anything else is refused, with nothing it sent said
 * back, and leaves it listening. The first return taken ends it. A page the browser is left on, the return taken or
 * refused, takes the code and the state off its own address. Nothing here is ever logged: not a state, not a query, not a port.
 *
 * Plain Java sockets and threads, no `android.*`: the JVM tests run it as is.
 *
 * @param clock milliseconds that count while the device sleeps (`SystemClock.elapsedRealtime`)
 * @param words what the page the browser is left on says, in the phone's language, read as a browser comes back
 * @param tell how a capture ended, once, on a thread of its own
 */
class OauthCapture(private val clock: () -> Long, private val words: () -> PageWords = { PageWords.ENGLISH }, private val tell: (Event) -> Unit) {
    enum class Kind(val word: String) { CAUGHT("caught"), TIMEOUT("timeout"), CANCELLED("cancelled"), ERROR("error") }

    /** `query` only when caught: the browser's, undecoded, with no `?`. No `toString`: it holds the code. */
    class Event(val id: String, val kind: Kind, val query: String? = null, val detail: String? = null)

    /** What the page says: a title and a line for each way a sign-in comes back, and the language they are in. */
    class PageWords(val lang: String, val received: Pair<String, String>, val cancelled: Pair<String, String>, val failed: Pair<String, String>) {
        companion object {
            /** The desktop's, word for word (and the English table's). */
            val ENGLISH = PageWords(
                lang = "en",
                received = "Sign-in received" to "You can close this tab and return to Pill.",
                cancelled = "Sign-in cancelled" to "You can close this tab and return to Pill.",
                // How a sign-in the page can't finish reads, whatever was wrong.
                failed = "Sign-in failed" to "You can close this tab and try again in Pill.",
            )
        }
    }

    sealed interface Started {
        data class Listening(val id: String, val port: Int) : Started
        data object PortInUse : Started
        data class Failed(val detail: String) : Started
    }

    /** A checked request. No `toString`: it holds the sign-in's `state`. */
    class Ask(val localhost: Boolean, val port: Int, val path: String, val state: String, val ttlMs: Long)

    /** `page`: the app's page that asked, as [page] counted it. */
    private class Capture(val id: String, val ask: Ask, val page: Int, val server: ServerSocket, val deadline: Long) {
        val port: Int = server.localPort
        val slots = Semaphore(MAX_CONNECTIONS)
        @Volatile var accepting: Thread? = null
        /** Open once its port is free. */
        val free = CountDownLatch(1)
    }

    /** One start at a time. */
    private val starting = Any()
    private val lock = Any()
    /** Whoever takes it out of here, under `lock`, ends it. */
    private var current: Capture? = null
    /** Taken out of `current`, their ports not yet surely free. Under `lock`. */
    private val closing = HashSet<Capture>()
    /** Counts the app's pages, under `lock`: a capture is the page's that asked. */
    private var page = 0
    /** Run once a return is taken, before it is answered (the tests have the page leave there). */
    @Volatile internal var onTaken: () -> Unit = {}
    /** How a connection is taken: `ServerSocket.accept` (a test holds its thread there). */
    @Volatile internal var acceptOne: (ServerSocket) -> Socket = { it.accept() }

    /**
     * Listens for one sign-in's return, once bound: the browser is opened only when it can be taken. A newer start ends
     * the capture before it. Waits on the network a moment: never on the main thread.
     */
    fun start(ask: Ask): Started {
        val asking = synchronized(lock) { page }
        return synchronized(starting) { listen(ask, asking) }
    }

    private fun listen(ask: Ask, asking: Int): Started {
        take(null)?.let { end(it, Kind.CANCELLED, "another sign-in was started") }
        // One ended elsewhere (a cancel, its page gone, its return just taken) may still be letting this port go.
        synchronized(lock) { closing.filter { it.port == ask.port } }.forEach { it.free.await(2 * LET_GO_MS, TimeUnit.MILLISECONDS) }
        // A `localhost` redirect may go to `[::1]` first, to whoever listens there.
        if (ask.localhost && ask.port != 0 && answers("::1", ask.port)) return Started.PortInUse
        val server = ServerSocket()
        try {
            // The port of a sign-in just done is free again at once (Linux never shares one still listened on).
            server.reuseAddress = true
            server.bind(InetSocketAddress(InetAddress.getByName("127.0.0.1"), ask.port), MAX_CONNECTIONS)
        } catch (e: IOException) {
            runCatching { server.close() }
            return if (e is BindException && ask.port != 0 && !isDenied(e)) Started.PortInUse else Started.Failed("the listener could not start")
        }
        val capture = Capture(newId(), ask, asking, server, clock() + ask.ttlMs)
        capture.accepting = thread(start = false, name = "pill-oauth-accept", isDaemon = true) { acceptLoop(capture) }
        val stays = synchronized(lock) { (page == asking).also { if (it) current = capture } }
        if (!stays) {
            runCatching { server.close() }
            return Started.Failed("the page is gone")
        }
        capture.accepting?.start()
        return Started.Listening(capture.id, capture.port)
    }

    /** Ends a capture with no return; its port is free once this answers. False for one that ended already. */
    fun cancel(id: String, detail: String? = null): Boolean {
        val capture = take(id) ?: return false
        end(capture, Kind.CANCELLED, detail)
        return true
    }

    /** Whether this capture still listens. */
    fun isOpen(id: String): Boolean = synchronized(lock) { current?.id == id }

    /**
     * The page that asked is gone: nobody knows the id any more, so nobody is told. From here on no return is taken; the
     * port is let go on a thread of its own, so the main thread may call this.
     */
    fun pageLeft() {
        val left = synchronized(lock) {
            page++
            take(null)
        } ?: return
        thread(name = "pill-oauth-close", isDaemon = true) { letGo(left) }
    }

    /** The open capture (of this id, unless null), for the caller alone to end, with [letGo]. */
    private fun take(id: String?): Capture? = synchronized(lock) {
        current?.takeIf { id == null || it.id == id }?.also {
            current = null
            closing += it
        }
    }

    /**
     * Listens no more; the port is free once this returns. Closing alone is not enough: the socket stays open under the
     * thread still waiting on it, until that has woken.
     */
    private fun letGo(capture: Capture) {
        runCatching { capture.server.close() }
        capture.accepting?.takeIf { it !== Thread.currentThread() }?.join(LET_GO_MS)
        synchronized(lock) { closing -= capture }
        capture.free.countDown()
    }

    /** Whether the page that asked is still the app's. */
    private fun hasPage(capture: Capture): Boolean = synchronized(lock) { page == capture.page }

    /** Told once the port is let go. */
    private fun end(capture: Capture, kind: Kind, detail: String?) {
        letGo(capture)
        if (hasPage(capture)) tell(Event(capture.id, kind, detail = detail))
    }

    private fun acceptLoop(capture: Capture) {
        var failures = 0
        while (!capture.server.isClosed) {
            if (clock() >= capture.deadline) {
                take(capture.id)?.let { end(it, Kind.TIMEOUT, null) }
                return
            }
            // Before the accept: past the most, a connection waits its turn in the listener's queue.
            if (!capture.slots.tryAcquire(TICK_MS, TimeUnit.MILLISECONDS)) continue
            val socket = try {
                capture.server.soTimeout = TICK_MS.toInt()
                acceptOne(capture.server)
            } catch (_: SocketTimeoutException) {
                capture.slots.release()
                continue
            } catch (_: IOException) {
                capture.slots.release()
                if (capture.server.isClosed) return
                // Out of descriptors, or a connection reset before it was taken: it passes, or the capture ends.
                if (++failures >= ACCEPT_FAILURES) {
                    take(capture.id)?.let { end(it, Kind.ERROR, "the listener failed") }
                    return
                }
                Thread.sleep(ACCEPT_PAUSE_MS)
                continue
            }
            failures = 0
            thread(name = "pill-oauth-conn", isDaemon = true) {
                try {
                    socket.use { connection(capture, it) }
                } catch (_: IOException) {
                } finally {
                    capture.slots.release()
                }
            }
        }
    }

    private fun connection(capture: Capture, socket: Socket) {
        val said = words()
        val head = try {
            readHead(socket) ?: return
        } catch (_: HeadTooLarge) {
            return answer(socket, refusal(431, said))
        }
        val query = when (val read = read(head, capture.ask, capture.port)) {
            is Read.Refused -> return answer(socket, refusal(read.status, said))
            is Read.Return -> read.query
        }
        // Ended meanwhile (another return, a cancel, its page gone), or out of time: never told it was received.
        if (clock() >= capture.deadline) return answer(socket, refusal(400, said))
        val taken = take(capture.id) ?: return answer(socket, refusal(400, said))
        letGo(taken)
        onTaken()
        // Nobody left to give it to: the sign-in is started again in Pill.
        if (!hasPage(taken)) return answer(socket, refusal(400, said))
        // The return is here whether or not the browser reads its page. The answer fits the socket's own buffer, so this
        // never waits on the browser.
        runCatching {
            socket.getOutputStream().run {
                write(completion(query, said))
                flush()
            }
        }
        if (hasPage(taken)) tell(Event(taken.id, Kind.CAUGHT, query = query))
        drain(socket)
    }

    private fun answer(socket: Socket, bytes: ByteArray) {
        socket.getOutputStream().run {
            write(bytes)
            flush()
        }
        drain(socket)
    }

    /**
     * What is still being sent is read and dropped, briefly: closing on unread bytes may reset the connection before the
     * answer is read.
     */
    private fun drain(socket: Socket) {
        runCatching {
            socket.shutdownOutput()
            val until = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(DRAIN_MS)
            val sink = ByteArray(4096)
            var dropped = 0
            while (dropped < DRAIN_BYTES) {
                val left = TimeUnit.NANOSECONDS.toMillis(until - System.nanoTime())
                if (left <= 0) break
                socket.soTimeout = left.toInt()
                val n = socket.getInputStream().read(sink)
                if (n < 0) break
                dropped += n
            }
        }
    }

    private class HeadTooLarge : IOException()

    /** The request head, up to its blank line (left out); null when it never came. */
    private fun readHead(socket: Socket): ByteArray? {
        val until = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(HEAD_TIMEOUT_MS)
        val input: InputStream = socket.getInputStream()
        val head = ByteArrayOutputStream(2048)
        val chunk = ByteArray(4096)
        while (true) {
            val left = TimeUnit.NANOSECONDS.toMillis(until - System.nanoTime())
            if (left <= 0) return null
            socket.soTimeout = left.toInt()
            val n = try {
                input.read(chunk)
            } catch (_: SocketTimeoutException) {
                return null
            }
            if (n < 0) return null
            val from = maxOf(0, head.size() - 3)
            head.write(chunk, 0, n)
            val bytes = head.toByteArray()
            val end = (from..bytes.size - 4).firstOrNull { i ->
                bytes[i] == CR && bytes[i + 1] == LF && bytes[i + 2] == CR && bytes[i + 3] == LF
            }
            if ((end ?: bytes.size) > MAX_HEAD) throw HeadTooLarge()
            if (end != null) return bytes.copyOf(end)
        }
    }

    internal sealed interface Read {
        class Return(val query: String) : Read
        class Refused(val status: Int) : Read
    }

    companion object {
        /** One capture's connections at once. Well over what one browser opens. */
        internal const val MAX_CONNECTIONS = 64
        /** The longest query taken, as the hub keeps it. */
        internal const val MAX_QUERY = 8 * 1024
        /** The longest request head: the query, and what a browser sends beside it (every `localhost` site's cookies). */
        internal const val MAX_HEAD = 32 * 1024
        private const val MAX_PATH = 512
        private const val MAX_STATE = 1024
        private const val MIN_TTL_MS = 5_000L
        private const val MAX_TTL_MS = 15 * 60_000L
        /** As long as the hub keeps a sign-in waiting. */
        private const val DEFAULT_TTL_MS = 10 * 60_000L
        private const val HEAD_TIMEOUT_MS = 10_000L
        private const val DRAIN_MS = 200L
        private const val DRAIN_BYTES = 64 * 1024
        /** How often the accept loop looks at the clock. */
        private const val TICK_MS = 500L
        private const val ACCEPT_FAILURES = 100
        private const val ACCEPT_PAUSE_MS = 50L
        private const val PROBE_MS = 250
        private const val LET_GO_MS = 1_000L
        private const val CR = '\r'.code.toByte()
        private const val LF = '\n'.code.toByte()

        /** The desktop's page, letter for letter: Pill's ground, text and second text, Light then Dark, nothing loaded. */
        internal const val PAGE_STYLE = ":root{color-scheme:light dark;--ground:#f4f4f1;--text:#121311;--text-2:#5a5c54}@media(prefers-color-scheme:dark){:root{--ground:#121311;--text:#f4f4f1;--text-2:#9fa197}}body{margin:0;min-height:100vh;min-height:100svh;display:grid;place-items:center;background:var(--ground);color:var(--text);font:400 15px/24px ui-sans-serif,system-ui,sans-serif;-webkit-text-size-adjust:100%}main{padding:24px 24px 12vh;text-align:center;text-wrap:balance}svg{display:block;width:88px;height:auto;margin:0 auto 32px}h1{margin:0;font-size:22px;line-height:28px;font-weight:600;letter-spacing:-.01em}p{margin:6px 0 0;color:var(--text-2)}"
        /** `PAGE_STYLE`'s SHA-256, in base64: the one style the policy lets the page have. The tests hold it to the style. */
        internal const val PAGE_STYLE_SHA256 = "+LmHPUNLcucfvEDrfTU8TpKRchI57qP2Zxh+abRISvc="
        /**
         * What the page runs, and all it runs: it takes the query, the code and the `state` in it, off the address bar and
         * the tab's current history entry. The browser's own history on disk may still have the address as it first came. A
         * path that begins `//` keeps one: as it is, the browser would read a host in it and refuse. It reads and sends nothing.
         */
        internal const val SCRUB_URL_SCRIPT = """try{history.replaceState(null,"",location.pathname.replace(/^\/+/,"/"))}catch(e){}"""
        /** `SCRUB_URL_SCRIPT`'s SHA-256, in base64: the one script the policy lets the page run, held to it as the style's is. */
        internal const val SCRUB_URL_SCRIPT_SHA256 = "JVgBvf/txvxtn0ROWp9MAGvuA9VtP+9LSYJmGJ9Xkqk="
        internal const val WORDMARK = """<svg viewBox="0 4 679.71 252" role="img" aria-label="pill.dev"><circle cx="56" cy="144" r="42" fill="none" stroke="currentColor" stroke-width="28"/><line x1="14" y1="102" x2="14" y2="200" stroke="currentColor" stroke-width="28"/><circle cx="14" cy="102" r="14" fill="currentColor"/><line x1="14" y1="200" x2="14" y2="242" stroke="#FF4019" stroke-width="28"/><circle cx="14" cy="242" r="14" fill="#FF4019"/><line x1="140.01" y1="102" x2="140.01" y2="186" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><circle cx="140.01" cy="56.64" r="14" fill="currentColor"/><line x1="185.97" y1="18" x2="185.97" y2="186" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><line x1="231.93" y1="18" x2="231.93" y2="186" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><circle cx="279.33" cy="186" r="14" fill="currentColor"/><circle cx="371.78" cy="144" r="42" fill="none" stroke="currentColor" stroke-width="28"/><line x1="413.78" y1="18" x2="413.78" y2="186" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><path d="M541.58 144 A42 42 0 1 0 524.27 177.98" fill="none" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><line x1="457.58" y1="144" x2="541.58" y2="144" stroke="currentColor" stroke-width="28" stroke-linecap="butt"/><polyline points="583.95,102 624.83,186 665.71,102" fill="none" stroke="currentColor" stroke-width="28" stroke-linecap="round" stroke-linejoin="round"/></svg>"""
        /** Reads what the page sent: a checked request, or which part was wrong (never what it held). */
        fun check(host: String?, port: Double?, path: String?, state: String?, ttlMs: Double?): Pair<Ask?, String> {
            if (host != "127.0.0.1" && host != "localhost") return null to "not a loopback host"
            if (port == null || port % 1.0 != 0.0 || port < 0 || port > 65535) return null to "not a port"
            if (path == null || !path.startsWith("/") || path.length > MAX_PATH || !isPrintable(path) || path.any { it == '?' || it == '#' }) {
                return null to "not a path"
            }
            if (state.isNullOrEmpty() || state.length > MAX_STATE || !isPrintable(state)) return null to "not a state"
            // `toLong` holds a huge number at the largest Long.
            val ttl = if (ttlMs == null || ttlMs.isNaN()) DEFAULT_TTL_MS else ttlMs.toLong()
            return Ask(host == "localhost", port.toInt(), path, state, ttl.coerceIn(MIN_TTL_MS, MAX_TTL_MS)) to ""
        }

        /** Visible ASCII alone: no space, control or other character. */
        internal fun isPrintable(s: String): Boolean = s.all { it in '\u0021'..'\u007e' }

        internal fun hasValue(query: String, name: String): Boolean =
            DeepLink.formUrlDecode(query).any { it.first == name && it.second.isNotEmpty() }

        /** The one `state`; null when it is missing or given twice. */
        internal fun stateOf(query: String): String? = DeepLink.formUrlDecode(query).filter { it.first == "state" }.singleOrNull()?.second

        /** Whether this is the sign-in's answer or refusal: its one `state` equal, in constant time, to the expected one. */
        internal fun isReturn(query: String, state: String): Boolean {
            if (query.length > MAX_QUERY) return false
            val given = stateOf(query) ?: return false
            if (!MessageDigest.isEqual(state.toByteArray(Charsets.UTF_8), given.toByteArray(Charsets.UTF_8))) return false
            return hasValue(query, "code") || hasValue(query, "error")
        }

        /**
         * The query of the sign-in's return, or the status anything else gets. Only the request line and `Host` need be
         * text: a cookie of another `localhost` site may be any bytes (read as Latin-1, one character each).
         */
        internal fun read(head: ByteArray, ask: Ask, port: Int): Read {
            val lines = String(head, Charsets.ISO_8859_1).split("\r\n")
            val request = lines[0].split(' ')
            if (request.size != 3 || (request[2] != "HTTP/1.1" && request[2] != "HTTP/1.0")) return Read.Refused(400)
            val target = request[1]
            if (!target.startsWith("/") || target.contains('#') || !isPrintable(target)) return Read.Refused(400)
            // A name of another's that resolves here is not this device's address.
            val hosts = lines.drop(1).filter { DeepLink.asciiLower(it.substringBefore(':', "")) == "host" }.map { it.substringAfter(':') }
            if (hosts.size != 1 || !isOwnHost(hosts[0].trim(' ', '\t'), port)) return Read.Refused(400)
            if (request[0] != "GET") return Read.Refused(405)
            if (target.substringBefore('?') != ask.path) return Read.Refused(404)
            val query = target.substringAfter('?', "")
            if (query.length > MAX_QUERY) return Read.Refused(414)
            return if (isReturn(query, ask.state)) Read.Return(query) else Read.Refused(400)
        }

        /** A `Host` that names this listener: loopback, and its port (left out for 80). */
        internal fun isOwnHost(host: String, port: Int): Boolean {
            val given = DeepLink.asciiLower(host)
            return listOf("127.0.0.1", "localhost", "[::1]").any { given == "$it:$port" || (port == 80 && given == it) }
        }

        private fun reason(status: Int): String = when (status) {
            200 -> "OK"
            404 -> "Not Found"
            405 -> "Method Not Allowed"
            414 -> "URI Too Long"
            431 -> "Request Header Fields Too Large"
            else -> "Bad Request"
        }

        private fun response(status: Int, type: String, extra: String, body: String): ByteArray {
            val bytes = body.toByteArray(Charsets.UTF_8)
            return (
                "HTTP/1.1 $status ${reason(status)}\r\nContent-Type: $type; charset=utf-8\r\nContent-Length: ${bytes.size}\r\n" +
                    "Content-Security-Policy: default-src 'none'; script-src 'sha256-$SCRUB_URL_SCRIPT_SHA256'; style-src 'sha256-$PAGE_STYLE_SHA256'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n" +
                    "Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nPermissions-Policy: camera=(), geolocation=(), microphone=()\r\n${extra}Connection: close\r\n\r\n"
                ).toByteArray(Charsets.UTF_8) + bytes
        }

        /**
         * The failed page and not why: a browser may be left on it with a code in its address. What is no `GET` brings none,
         * and gets a bare status.
         */
        internal fun refusal(status: Int, words: PageWords = PageWords.ENGLISH): ByteArray =
            if (status == 405) response(status, "text/plain", "Allow: GET\r\n", reason(status)) else response(status, "text/html", "", page(words.failed, words.lang))

        /**
         * The page the browser is left on: the code is only received here, the hub has yet to exchange it. It says
         * nothing the request sent.
         */
        internal fun completion(query: String, words: PageWords = PageWords.ENGLISH): ByteArray {
            val said = when {
                DeepLink.formUrlDecode(query).any { it.first == "error" && it.second == "access_denied" } -> words.cancelled
                hasValue(query, "error") || !hasValue(query, "code") -> words.failed
                else -> words.received
            }
            return response(200, "text/html", "", page(said, words.lang))
        }

        private fun page(said: Pair<String, String>, lang: String): String {
            val (title, line) = said
            return "<!doctype html><html lang=\"$lang\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>$title</title>" +
                "<style>$PAGE_STYLE</style></head><body><main>$WORDMARK<h1>$title</h1><p>$line</p></main><script>$SCRUB_URL_SCRIPT</script></body></html>"
        }

        /** 128 bits from the system, as hex. */
        private fun newId(): String = ByteArray(16).also { SecureRandom().nextBytes(it) }.joinToString("") { "%02x".format(it) }

        /** Whether something takes connections at this loopback address now. */
        private fun answers(address: String, port: Int): Boolean =
            runCatching { Socket().use { it.connect(InetSocketAddress(InetAddress.getByName(address), port), PROBE_MS) } }.isSuccess

        /** A port the app may not have (below 1024), not one in use. */
        private fun isDenied(e: BindException): Boolean = e.message?.contains("EACCES") == true || e.message?.contains("Permission denied") == true
    }
}

/** The addresses a sign-in opens and comes back to. */
object OauthLink {
    /** The one scheme a sign-in may come back on: the app's own, on both platforms. */
    const val SCHEME = "pill"
    const val CALLBACK = "pill://oauth-callback"
    const val DONE = "pill://oauth-done"
    /** The app's own page a sign-in may come back to, whose verified link this app takes: a host in any case, a path in this one alone. */
    private const val APP_ORIGIN = "https://app.pill.link"
    private const val APP_PATH = "/oauth/callback"
    /** It whole, as the page asks for it and a provider is given it. */
    const val APP_CALLBACK = APP_ORIGIN + APP_PATH
    private const val MAX = 16 * 1024

    /** A provider's sign-in page, when it is one: https, with a host and no user or password. */
    fun authorizeUrl(text: String?): String? {
        if (text == null || text.length > MAX || !OauthCapture.isPrintable(text)) return null
        val uri = runCatching { URI(text) }.getOrNull() ?: return null
        return text.takeIf { uri.scheme.equals("https", ignoreCase = true) && !uri.host.isNullOrEmpty() && uri.rawUserInfo == null }
    }

    /** The one `state` a sign-in page was asked with: what its return must carry. */
    fun stateOf(authorizeUrl: String): String? =
        OauthCapture.stateOf(authorizeUrl.substringBefore('#').substringAfter('?', ""))?.takeIf { it.isNotEmpty() }

    /**
     * The query of `pill://oauth-callback?…` or `https://app.pill.link/oauth/callback?…` when it is that sign-in's return,
     * as it came; null for anything else.
     */
    fun returned(link: String, state: String): String? {
        if (link.length > MAX || !OauthCapture.isPrintable(link)) return null
        return (queryAfter(link, CALLBACK) ?: appQuery(link))?.takeIf { OauthCapture.isReturn(it, state) }
    }

    /**
     * A sign-in's return, for this native side alone: never handed to the page as a link. One to the app's own page is that
     * very address, the only one the system brings here: no other host, port or path.
     */
    fun isReturn(link: String): Boolean =
        queryAfter(link, CALLBACK) != null || queryAfter(link, DONE) != null || isAppPage(link.substringBefore('#').substringBefore('?'))

    /** Whether [address], its query and fragment aside, is the app's own page: the host in any case, the path in this one alone. */
    private fun isAppPage(address: String): Boolean =
        address.endsWith(APP_PATH) && DeepLink.asciiLower(address.removeSuffix(APP_PATH)) == APP_ORIGIN

    /**
     * The apps a return begun in this device's browser may be opened in, best first: the one it came from, else the default
     * one. Each only where it is one of [browsers], the apps that open any web page: whoever starts this app names the one it
     * came from as it likes, and the return holds a code.
     */
    fun handBackTo(cameFrom: String?, default: String?, browsers: Set<String>, own: String): List<String> =
        listOfNotNull(cameFrom, default).distinct().filter { it != own && it in browsers }

    /**
     * A return to the app's own page that no sign-in here waits for: one begun in this device's browser, whose tab hears it
     * from that page. The link to open there, as it came; null for any other.
     */
    fun browsers(link: String): String? =
        link.takeIf { it.length <= MAX && OauthCapture.isPrintable(it) && !appQuery(it).isNullOrEmpty() }

    /** The query of a link to the app's own page, and to it exactly. */
    private fun appQuery(link: String): String? {
        val whole = link.substringBefore('#')
        val address = whole.substringBefore('?')
        if (address.length == whole.length || !isAppPage(address)) return null
        return whole.substringAfter('?')
    }

    /** The query after [head], a slash and the fragment aside; null when the link is not [head]. */
    private fun queryAfter(link: String, head: String): String? {
        val whole = link.substringBefore('#')
        if (DeepLink.asciiLower(whole.substringBefore('?').removeSuffix("/")) != head) return null
        return whole.substringAfter('?', "")
    }
}

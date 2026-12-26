package dev.pill.app

import java.io.BufferedInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketTimeoutException
import java.net.URI
import java.net.URL
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Collections
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

/**
 * The way to a hub over plain `http` and `ws`: the app's one place that sends anything in the clear. Android allows it
 * to `127.0.0.1` alone (`network_security_config.xml`) and the web view loads no mixed content, so a hub on the local
 * network or the tailnet is reached through here, and only where [AllowedCleartextHosts] says. A web socket's handshake
 * is held to that too, which the web view asks no client about.
 *
 * The page asks `http://127.0.0.1:<port>/h/<token>/<host>:<port>/<path>` (or `ws://…`) for `http://<host>:<port>/<path>`
 * (`plainWay.ts` in `client/sync`), and [carry] writes the same for native code.
 *
 * - IPv4 loopback only, a port the OS picks; a 256-bit random token per process, checked in constant time before the
 *   address is even read (`403` without it), so no other app on the phone goes through. Nothing here logs.
 * - An address is taken as it is written, never looked up: a name other than `localhost` is refused.
 * - One request to a connection: the request's line and head are written anew (its own `Host`, no token), its body is
 *   passed on to the byte, and nothing a client sends after it is. A web socket is passed on both ways once the hub
 *   has taken it.
 *
 * Plain Java sockets and threads, no `android.*`, as [LoopbackMediaProxy]: the JVM tests run it as is.
 */
class LoopbackHubBridge(
    /** Whether plain traffic may go to a host (tests let their own through). */
    private val allowed: (String) -> Boolean = AllowedCleartextHosts::isAllowed,
) {
    data class Info(val port: Int, val token: String)

    val token: String = ByteArray(32).also { SecureRandom().nextBytes(it) }.joinToString("") { "%02x".format(it.toInt() and 0xff) }

    @Volatile private var server: ServerSocket? = null
    private val connections = AtomicInteger(0)
    private val sockets: MutableSet<Socket> = Collections.newSetFromMap(ConcurrentHashMap())

    /** Starts the listener if it is not running (idempotent) and says where it is. */
    @Synchronized
    fun start(): Info {
        server?.let { if (!it.isClosed) return Info(it.localPort, token) }
        val listener = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
        server = listener
        thread(name = "pill-hub-accept", isDaemon = true) { acceptLoop(listener) }
        return Info(listener.localPort, token)
    }

    /** Stops the listener and every connection (tests; the app keeps it for its lifetime). */
    @Synchronized
    fun stop() {
        server?.let { runCatching { it.close() } }
        server = null
        for (socket in sockets) runCatching { socket.close() }
    }

    /**
     * Where native code asks for `url`: a plain address off this phone through the bridge, any other as it is. Refused
     * where plain traffic may not go.
     */
    fun carry(url: URL): URL {
        val host = url.host.lowercase()
        if (!url.protocol.equals("http", ignoreCase = true) || host in DIRECT) return url
        if (!goes(host)) throw IOException("Plain http is not allowed there")
        val at = start()
        return URL("http://127.0.0.1:${at.port}$PREFIX$token/$host:${if (url.port == -1) 80 else url.port}${url.file.ifEmpty { "/" }}")
    }

    /** The address `url` stands for when it is one of this bridge's ([carry]), else `url` itself. */
    fun original(url: URL): URL {
        val at = server?.localPort ?: return url
        if (url.host != "127.0.0.1" || url.port != at) return url
        return target(url.file)?.let { runCatching { URL("http://${it.authority}${it.path}") }.getOrNull() } ?: url
    }

    /** Whether plain traffic may go to `host`. One written with a last dot is a name to look up, whatever it looks like. */
    private fun goes(host: String): Boolean = !host.endsWith(".") && allowed(host)

    private fun acceptLoop(listener: ServerSocket) {
        try {
            while (!listener.isClosed) {
                val socket = try {
                    listener.accept()
                } catch (_: IOException) {
                    // Closed by `stop()`: done. Anything else (out of descriptors) passes: wait rather than spin.
                    if (listener.isClosed) break
                    Thread.sleep(LoopbackMediaProxy.ACCEPT_RETRY_MS)
                    continue
                }
                if (connections.incrementAndGet() > MAX_CONNECTIONS) {
                    connections.decrementAndGet()
                    runCatching { socket.close() }
                    continue
                }
                sockets.add(socket)
                thread(name = "pill-hub-conn", isDaemon = true) {
                    try {
                        handle(socket)
                    } catch (_: Exception) {
                    } finally {
                        runCatching { socket.close() }
                        sockets.remove(socket)
                        connections.decrementAndGet()
                    }
                }
            }
        } catch (_: InterruptedException) {
        } finally {
            // A listener that died is started again by the next `start()`.
            runCatching { listener.close() }
        }
    }

    /** Where a request goes: the hub's host and port as written, and the path and query it is asked for. */
    private class Target(val host: String, val port: Int, val authority: String, val path: String)

    /** Reads `/h/<token>/<host>:<port>/<path>`: null when it is not that, or its token is not this bridge's. */
    private fun target(file: String): Target? {
        val rest = file.removePrefix(PREFIX)
        if (rest.length == file.length) return null
        val given = rest.substringBefore('/')
        // Over all of its first argument whatever the second: a wrong length still costs a full compare.
        if (!MessageDigest.isEqual(token.toByteArray(Charsets.US_ASCII), given.toByteArray(Charsets.ISO_8859_1))) return null
        val asked = rest.substring(minOf(given.length + 1, rest.length))
        val m = AUTHORITY.find(asked) ?: return null
        val port = m.groupValues[2].toInt()
        val path = asked.substring(m.range.last + 1).ifEmpty { "/" }
        if (port !in 1..65535 || (path[0] != '/' && path[0] != '?')) return null
        return Target(m.groupValues[1], port, m.value, if (path[0] == '?') "/$path" else path)
    }

    /** A message's first line and its header lines, each as it was sent. */
    private class Head(val first: String, val lines: List<Pair<String, String>>) {
        fun all(name: String) = lines.filter { it.first.equals(name, ignoreCase = true) }.map { it.second.trim() }
        fun has(name: String, word: String) = all(name).any { v -> v.split(',').any { it.trim().equals(word, ignoreCase = true) } }
    }

    private fun handle(client: Socket) {
        client.tcpNoDelay = true
        val fromPage = BufferedInputStream(client.getInputStream(), BUFFER)
        val toPage = client.getOutputStream()
        val raw = try {
            readHead(fromPage, MAX_REQUEST_HEAD, client) ?: return
        } catch (_: HeadTooLarge) {
            return answer(client, 431)
        }
        client.soTimeout = 0
        val head = parse(raw) ?: return answer(client, 400)
        val request = head.first.split(' ')
        if (request.size != 3 || !METHOD.matches(request[0]) || request[2] != "HTTP/1.1") return answer(client, 400)
        val to = target(request[1]) ?: return answer(client, 403)
        if (!goes(to.host)) return answer(client, 403)
        val address = try {
            // An address as written, so nothing is looked up; `localhost` is this phone.
            if (to.host.equals("localhost", ignoreCase = true)) InetAddress.getByName("127.0.0.1") else InetAddress.getByName(to.host)
        } catch (_: IOException) {
            return answer(client, 502)
        }
        // Never to itself, however this phone is written (`LOCALHOST`, `127.0.0.2`, `[::ffff:127.0.0.1]`).
        if (to.port == server?.localPort && address.isLoopbackAddress) return answer(client, 403)
        // A body is passed on to its stated end: one with none stated cannot be told from what comes after it.
        if (head.all("Transfer-Encoding").isNotEmpty()) return answer(client, 411)
        val lengths = head.all("Content-Length").distinct()
        if (lengths.size > 1 || lengths.any { !LENGTH.matches(it) }) return answer(client, 400)
        val body = lengths.firstOrNull()?.toLong() ?: 0L
        val upgrade = head.has("Upgrade", "websocket") && head.has("Connection", "upgrade")
        if (upgrade && (request[0] != "GET" || body != 0L)) return answer(client, 400)

        val hub = Socket()
        sockets.add(hub)
        try {
            try {
                hub.connect(InetSocketAddress(address, to.port), CONNECT_MS)
            } catch (_: IOException) {
                return answer(client, 502)
            }
            hub.tcpNoDelay = true
            hub.keepAlive = true
            val out = StringBuilder("${request[0]} ${to.path} HTTP/1.1\r\nHost: ${to.authority.removeSuffix(":80")}\r\n")
            for ((name, value) in head.lines) if (name.lowercase() !in HOP && !name.equals("Host", ignoreCase = true)) out.append(name).append(':').append(value).append("\r\n")
            out.append(if (upgrade) "Connection: Upgrade\r\n\r\n" else "Connection: close\r\n\r\n")
            val toHub = hub.getOutputStream()
            toHub.write(out.toString().toByteArray(Charsets.ISO_8859_1))
            toHub.flush()

            // What the page sends: the body, then (a web socket alone, once taken) whatever comes. Anything else is read
            // for the page's going away alone, which ends the hub's side.
            val answered = CountDownLatch(1)
            val opened = AtomicBoolean(false)
            val gone = CountDownLatch(1)
            thread(name = "pill-hub-up", isDaemon = true) {
                try {
                    runCatching {
                        pass(fromPage, toHub, body)
                        if (upgrade) {
                            answered.await()
                            if (opened.get()) pass(fromPage, toHub, Long.MAX_VALUE)
                        }
                    }
                    val sink = ByteArray(BUFFER)
                    while (fromPage.read(sink) >= 0) Unit
                } catch (_: IOException) {
                } finally {
                    gone.countDown()
                    runCatching { hub.close() }
                }
            }
            try {
                val fromHub = BufferedInputStream(hub.getInputStream(), BUFFER)
                val status = reply(fromHub, toPage, to, upgrade)
                if (status == null) toPage.write(LoopbackMediaProxy.simpleResponse(502))
                opened.set(status == 101)
                answered.countDown()
                if (status != null) pass(fromHub, toPage, Long.MAX_VALUE)
            } finally {
                answered.countDown()
            }
            // The answer is whole: said so, and what the page still sends (a body the hub refused early) read off a
            // moment (`pill-hub-up`), or closing on it would take the answer back.
            runCatching { client.shutdownOutput() }
            gone.await(LINGER_MS, TimeUnit.MILLISECONDS)
        } finally {
            runCatching { hub.close() }
            sockets.remove(hub)
        }
    }

    /** Passes the hub's answer's head to the page, and any interim ones before it: its status, null when it is none. */
    private fun reply(fromHub: InputStream, toPage: OutputStream, to: Target, upgrade: Boolean): Int? {
        while (true) {
            val raw = try {
                readHead(fromHub, MAX_ANSWER_HEAD, null) ?: return null
            } catch (_: HeadTooLarge) {
                return null
            }
            val head = parse(raw) ?: return null
            val status = STATUS.find(head.first)?.groupValues?.get(1)?.toInt() ?: return null
            if (status == 101) {
                if (!upgrade) return null
                toPage.write(raw)
                toPage.write(END)
                toPage.flush()
                return status
            }
            val out = StringBuilder(head.first).append("\r\n")
            for ((name, value) in head.lines) {
                if (name.lowercase() in HOP_ANSWER) continue
                out.append(name).append(':').append(if (name.equals("Location", ignoreCase = true)) " ${moved(value.trim(), to)}" else value).append("\r\n")
            }
            if (status >= 200) out.append("Connection: close\r\n")
            out.append("\r\n")
            toPage.write(out.toString().toByteArray(Charsets.ISO_8859_1))
            toPage.flush()
            if (status >= 200) return status
        }
    }

    /** A redirect as the page can follow it: a plain address through here again, any other whole as it is. */
    private fun moved(location: String, to: Target): String {
        val next = runCatching { URI("http://${to.authority}${to.path}").resolve(location) }.getOrNull() ?: return location
        return runCatching { carry(next.toURL()).toString() }.getOrDefault(next.toString())
    }

    private fun answer(client: Socket, status: Int) {
        val out = client.getOutputStream()
        out.write(LoopbackMediaProxy.simpleResponse(status))
        out.flush()
        // What was sent and not read would take the answer back as the socket closes: read off a moment.
        runCatching {
            client.shutdownOutput()
            client.soTimeout = LINGER_MS.toInt()
            val sink = ByteArray(BUFFER)
            val until = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(LINGER_MS)
            while (System.nanoTime() < until && client.getInputStream().read(sink) >= 0) Unit
        }
    }

    private class HeadTooLarge : IOException()

    /** A message's head up to its blank line (excluded), or null when it ends first. `within`: held to `HEADER_TIMEOUT_MS`. */
    private fun readHead(input: InputStream, most: Int, within: Socket?): ByteArray? {
        val deadline = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(LoopbackMediaProxy.HEADER_TIMEOUT_MS)
        within?.soTimeout = LoopbackMediaProxy.HEADER_TIMEOUT_MS.toInt()
        val buf = ByteArrayOutputStream(1024)
        var tail = 0
        while (true) {
            val b = try {
                input.read()
            } catch (_: SocketTimeoutException) {
                return null
            }
            if (b < 0 || (within != null && System.nanoTime() > deadline)) return null
            buf.write(b)
            tail = (tail shl 8) or b
            if (tail == 0x0d0a0d0a) return buf.toByteArray().let { it.copyOf(it.size - 4) }
            if (buf.size() > most) throw HeadTooLarge()
        }
    }

    /** Null for a head with a line that is no header: a stray line end, one folded onto the next, a name with a space. */
    private fun parse(raw: ByteArray): Head? {
        val lines = String(raw, Charsets.ISO_8859_1).split("\r\n")
        if (lines.any { l -> l.any { it == '\r' || it == '\n' || it == '\u0000' } }) return null
        val headers = lines.drop(1).map { line ->
            val colon = line.indexOf(':')
            if (colon <= 0 || !NAME.matches(line.substring(0, colon))) return null
            line.substring(0, colon) to line.substring(colon + 1)
        }
        return Head(lines[0], headers)
    }

    /** Passes on `most` bytes, or all there are, each as it comes. */
    private fun pass(from: InputStream, to: OutputStream, most: Long) {
        val buf = ByteArray(BUFFER)
        var left = most
        while (left > 0) {
            val n = from.read(buf, 0, minOf(buf.size.toLong(), left).toInt())
            if (n < 0) return
            to.write(buf, 0, n)
            to.flush()
            left -= n
        }
    }

    companion object {
        const val PREFIX = "/h/"
        const val MAX_CONNECTIONS = 64
        const val MAX_REQUEST_HEAD = 32 * 1024
        const val MAX_ANSWER_HEAD = 64 * 1024
        const val CONNECT_MS = 10_000
        const val LINGER_MS = 1_000L
        private const val BUFFER = 64 * 1024
        private val END = "\r\n\r\n".toByteArray(Charsets.ISO_8859_1)
        /** This phone itself, which the web view and native code reach with no bridge. */
        private val DIRECT = setOf("127.0.0.1", "localhost")
        /** A host as an address or a plain name, IPv6 in brackets with no zone, and its port. */
        private val AUTHORITY = Regex("^(\\[[0-9A-Fa-f:.]+\\]|[0-9A-Za-z.-]+):([0-9]{1,5})(?=[/?]|$)")
        private val METHOD = Regex("^[A-Z]{1,16}$")
        private val NAME = Regex("^[0-9A-Za-z_.-]+$")
        private val LENGTH = Regex("^[0-9]{1,18}$")
        private val STATUS = Regex("^HTTP/1\\.[01] ([1-5][0-9]{2})(?: |$)")
        /** One connection's own headers, said anew on each side. */
        private val HOP_ANSWER = setOf("connection", "keep-alive", "proxy-connection")
        private val HOP = HOP_ANSWER + "expect"

        /** The app's one bridge, started on first use. */
        val shared: LoopbackHubBridge by lazy { LoopbackHubBridge() }
    }
}

package dev.pill.app

import java.io.BufferedInputStream
import java.io.IOException
import java.io.InputStream
import java.net.InetAddress
import java.net.NetworkInterface
import java.net.ServerSocket
import java.net.Socket
import java.net.URL
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** The way to a hub over plain http and ws (`LoopbackHubBridge`), over real sockets. */
class LoopbackHubBridgeTest {
    private lateinit var bridge: LoopbackHubBridge
    private lateinit var info: LoopbackHubBridge.Info
    private lateinit var hub: ServerSocket
    /** Each connection the hub was given. */
    private val taken = LinkedBlockingQueue<Socket>()
    private val open = ArrayList<Socket>()

    @Before
    fun up() {
        bridge = LoopbackHubBridge()
        info = bridge.start()
        hub = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
        thread(isDaemon = true) { runCatching { while (true) taken.add(hub.accept().also { it.soTimeout = 5_000 }) } }
    }

    @After
    fun down() {
        open.forEach { runCatching { it.close() } }
        taken.forEach { runCatching { it.close() } }
        bridge.stop()
        hub.close()
    }

    private val at get() = "127.0.0.1:${hub.localPort}"
    private fun path(rest: String, to: String = at, token: String = info.token) = "/h/$token/$to$rest"

    private fun page(text: String): Socket = Socket("127.0.0.1", info.port).also {
        it.soTimeout = 5_000
        open.add(it)
        it.getOutputStream().write(text.toByteArray(Charsets.ISO_8859_1))
    }

    private fun head(input: InputStream): String {
        val out = StringBuilder()
        while (!out.endsWith("\r\n\r\n")) {
            val b = input.read()
            if (b < 0) return out.toString()
            out.append(b.toChar())
        }
        return out.toString()
    }

    private fun asked(): Socket = taken.poll(5, TimeUnit.SECONDS) ?: throw AssertionError("the hub was not asked").also { }
    private fun Socket.say(text: String) = getOutputStream().write(text.toByteArray(Charsets.ISO_8859_1))
    private fun Socket.rest(): String = getInputStream().readBytes().toString(Charsets.ISO_8859_1)
    private fun notAsked() = assertNull("the hub was asked", taken.poll(150, TimeUnit.MILLISECONDS))

    @Test
    fun aRequestReachesTheHubAsIfAskedThereItself() {
        val page = page("GET ${path("/pill.json?a=1&b=%20")} HTTP/1.1\r\nHost: 127.0.0.1:${info.port}\r\nConnection: keep-alive\r\nOrigin: https://localhost\r\nAccept: */*\r\n\r\n")
        val said = asked().let { h ->
            val said = head(h.getInputStream())
            h.say("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: keep-alive\r\nKeep-Alive: timeout=5\r\nAccess-Control-Allow-Origin: *\r\n\r\n{}")
            h.close()
            said
        }
        assertEquals("GET /pill.json?a=1&b=%20 HTTP/1.1\r\nHost: $at\r\nOrigin: https://localhost\r\nAccept: */*\r\nConnection: close\r\n\r\n", said)
        assertFalse("the token stays on the phone", said.contains(info.token))
        assertEquals("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n{}", page.rest())
    }

    @Test
    fun anAddressWithNoPathIsItsRoot() {
        page("GET ${path("")} HTTP/1.1\r\nHost: x\r\n\r\n")
        assertTrue(head(asked().getInputStream()).startsWith("GET / HTTP/1.1\r\n"))
        page("GET ${path("?q=1")} HTTP/1.1\r\nHost: x\r\n\r\n")
        assertTrue(head(asked().getInputStream()).startsWith("GET /?q=1 HTTP/1.1\r\n"))
    }

    @Test
    fun aBodyIsPassedToTheByteAndNothingAfterItIs() {
        val body = ByteArray(300_000) { (it * 31).toByte() }
        val page = page("PUT ${path("/files/upload/ab")} HTTP/1.1\r\nHost: x\r\nContent-Length: ${body.size}\r\n\r\n")
        page.getOutputStream().write(body)
        // A second request on the same connection: never the hub's to hear, with the token in it.
        page.say("GET ${path("/second")} HTTP/1.1\r\nHost: x\r\n\r\n")
        val h = asked()
        val input = BufferedInputStream(h.getInputStream())
        assertTrue(head(input).contains("Content-Length: ${body.size}\r\n"))
        val got = ByteArray(body.size)
        var n = 0
        while (n < got.size) n += input.read(got, n, got.size - n)
        assertArrayEquals(body, got)
        h.say("HTTP/1.1 204 No Content\r\n\r\n")
        h.soTimeout = 300
        val more = runCatching { input.read() }
        assertTrue("nothing more, or its end", more.isFailure || more.getOrNull() == -1)
        h.close()
        assertTrue(page.rest().startsWith("HTTP/1.1 204 No Content\r\n"))
        notAsked()
    }

    @Test
    fun onlyTheTokensHolderIsAnswered() {
        for (bad in listOf(
            path("/pill.json", token = "0".repeat(64)),
            path("/pill.json", token = ""),
            path("/pill.json", token = info.token.dropLast(1)),
            path("/pill.json", token = info.token + "0"),
            "/$at/pill.json",
            "/",
            "/h/",
            "/h/${info.token}",
            "/bridge?t=${info.token}",
            "http://$at/pill.json",
        )) assertTrue(bad, page("GET $bad HTTP/1.1\r\nHost: x\r\n\r\n").rest().startsWith("HTTP/1.1 403 "))
        notAsked()
        assertEquals(64, info.token.length)
        assertNotEquals(LoopbackHubBridge().token, info.token)
        assertEquals("the same for the app's life", info, bridge.start())
    }

    @Test
    fun nothingGoesWherePlainTrafficMayNot() {
        for (host in listOf("8.8.8.8", "hub.example.com", "mbp.tail1234.ts.net", "100.128.0.1", "[2001:db8::1]", "010.0.0.1", "10.0.0.1.", "localhost.", "127.0.0.1.", "[fd7a::1%25eth0]", "user@10.0.0.1", "")) {
            val said = page("GET ${path("/", to = "$host:${hub.localPort}")} HTTP/1.1\r\nHost: x\r\n\r\n").rest()
            assertTrue("$host: $said", said.startsWith("HTTP/1.1 403 "))
            // And a web socket's handshake, which the web view asks nobody about.
            val ws = page("GET ${path("/", to = "$host:${hub.localPort}")} HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: a\r\nSec-WebSocket-Version: 13\r\n\r\n").rest()
            assertTrue("$host: $ws", ws.startsWith("HTTP/1.1 403 "))
        }
        for (port in listOf("0", "65536", "", "x")) {
            assertTrue(port, page("GET ${path("/", to = "127.0.0.1:$port")} HTTP/1.1\r\nHost: x\r\n\r\n").rest().startsWith("HTTP/1.1 403 "))
        }
        notAsked()
    }

    @Test
    fun nothingGoesThroughItself() {
        for (self in listOf("127.0.0.1", "localhost", "LOCALHOST", "LocalHost", "127.0.0.2", "127.255.255.254", "[::1]", "[::ffff:127.0.0.1]", "[::FFFF:7f00:1]", "[0:0:0:0:0:ffff:7f00:1]")) {
            // What it asks itself for would reach the hub: `403` here is the bridge's own, and the hub hears nothing.
            val said = page("GET ${path(path("/"), to = "$self:${info.port}")} HTTP/1.1\r\nHost: x\r\n\r\n").rest()
            assertTrue("$self: $said", said.startsWith("HTTP/1.1 403 "))
        }
        notAsked()
        // This phone's other ports are still reached, however it is written.
        for (here in listOf("LOCALHOST", "[::ffff:127.0.0.1]")) {
            page("GET ${path("/x", to = "$here:${hub.localPort}")} HTTP/1.1\r\nHost: x\r\n\r\n")
            assertTrue(here, head(asked().getInputStream()).startsWith("GET /x HTTP/1.1\r\nHost: $here:${hub.localPort}\r\n"))
        }
    }

    @Test
    fun aRequestThatCouldBeReadTwoWaysIsRefused() {
        for ((status, headers) in listOf(
            "411" to "Transfer-Encoding: chunked\r\n",
            "400" to "Content-Length: 1\r\nContent-Length: 2\r\n",
            "400" to "Content-Length: +1\r\n",
            "400" to "Content-Length : 1\r\n",
            "400" to "X: a\r\n folded\r\n",
            "400" to "X: a\nY: b\r\n",
            "400" to "Upgrade: websocket\r\nConnection: Upgrade\r\nContent-Length: 4\r\n",
        )) {
            val said = page("GET ${path("/")} HTTP/1.1\r\nHost: x\r\n$headers\r\n").rest()
            assertTrue("$headers: $said", said.startsWith("HTTP/1.1 $status "))
        }
        assertTrue(page("GET ${path("/")} HTTP/1.0\r\n\r\n").rest().startsWith("HTTP/1.1 400 "))
        assertTrue(page("GET ${path("/${"a".repeat(40_000)}")} HTTP/1.1\r\n\r\n").rest().startsWith("HTTP/1.1 431 "))
        notAsked()
    }

    @Test
    fun aWebSocketIsPassedOnBothWays() {
        val page = page("GET ${path("/e2e")} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nOrigin: https://localhost\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n")
        val h = asked()
        val fromPage = BufferedInputStream(h.getInputStream())
        val said = head(fromPage)
        assertTrue(said, said.startsWith("GET /e2e HTTP/1.1\r\nHost: $at\r\n") && said.contains("\r\nConnection: Upgrade\r\n") && said.contains("Upgrade: websocket\r\n") && said.contains("Origin: https://localhost\r\n") && said.contains("Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"))
        val yes = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n"
        // The first frame in the same packet as the answer.
        h.say("${yes}hello")
        val fromHub = BufferedInputStream(page.getInputStream())
        assertEquals(yes, head(fromHub))
        val hello = ByteArray(5)
        assertEquals(5, fromHub.read(hello))
        assertEquals("hello", String(hello))
        val frame = ByteArray(200_000) { (it * 13).toByte() }
        thread(isDaemon = true) { page.getOutputStream().write(frame) }
        val got = ByteArray(frame.size)
        var n = 0
        while (n < got.size) n += fromPage.read(got, n, got.size - n)
        assertArrayEquals(frame, got)
        // The hub ends it, and the page hears.
        h.close()
        assertEquals(-1, fromHub.read())
    }

    @Test
    fun aHandshakeTheHubRefusesIsAPlainAnswer() {
        val page = page("GET ${path("/")} HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: a\r\n\r\nearly")
        val h = asked()
        val input = h.getInputStream()
        head(input)
        h.say("HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n")
        h.soTimeout = 300
        val more = runCatching { input.read() }
        assertTrue("what came before the answer is not passed on", more.isFailure || more.getOrNull() == -1)
        h.close()
        assertTrue(page.rest().startsWith("HTTP/1.1 503 "))
        // And one that says 101 to a plain request is no answer.
        val plain = page("GET ${path("/")} HTTP/1.1\r\nHost: x\r\n\r\n")
        asked().let { head(it.getInputStream()); it.say("HTTP/1.1 101 Switching Protocols\r\n\r\n"); it.close() }
        assertTrue(plain.rest().startsWith("HTTP/1.1 502 "))
    }

    @Test
    fun thePageGoingAwayEndsTheHubsSide() {
        val page = page("GET ${path("/files/stream/ab")} HTTP/1.1\r\nHost: x\r\n\r\n")
        val h = asked()
        head(h.getInputStream())
        h.say("HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\n\r\nstart")
        assertTrue(head(page.getInputStream()).startsWith("HTTP/1.1 200 OK"))
        page.close()
        val end = runCatching { h.getInputStream().read() }
        assertTrue("closed, or reset", end.getOrDefault(-1) == -1)
        assertFalse(end.exceptionOrNull() is java.net.SocketTimeoutException)
    }

    @Test
    fun aRedirectIsFollowedThroughHereOnlyWherePlainTrafficMayGo() {
        fun moved(location: String): String {
            val page = page("GET ${path("/a/b")} HTTP/1.1\r\nHost: x\r\n\r\n")
            asked().let { head(it.getInputStream()); it.say("HTTP/1.1 302 Found\r\nLocation: $location\r\nContent-Length: 0\r\n\r\n"); it.close() }
            return Regex("Location: (.*)\r\n").find(page.rest())!!.groupValues[1]
        }
        val here = "http://127.0.0.1:${info.port}/h/${info.token}"
        assertEquals("$here/192.168.1.20:7420/x?y=1", moved("http://192.168.1.20:7420/x?y=1"))
        assertEquals("$here/192.168.1.20:80/", moved("http://192.168.1.20/"))
        // On the hub itself, which here is this phone: asked with no bridge.
        assertEquals("http://$at/c", moved("/c"))
        assertEquals("http://$at/a/c", moved("c"))
        assertEquals("https://hub.example.com/x", moved("https://hub.example.com/x"))
        assertEquals("http://hub.example.com/x", moved("http://hub.example.com/x"))
    }

    @Test
    fun aHubThatIsNotThereIsABadGateway() {
        val port = hub.localPort
        hub.close()
        assertTrue(page("GET ${path("/", to = "127.0.0.1:$port")} HTTP/1.1\r\nHost: x\r\n\r\n").rest().startsWith("HTTP/1.1 502 "))
    }

    @Test
    fun nativeCodeAsksThroughHereToo() {
        val here = "http://127.0.0.1:${info.port}/h/${info.token}"
        for ((url, asked) in listOf(
            "http://192.168.1.20:7420/files/stream/ab" to "$here/192.168.1.20:7420/files/stream/ab",
            "http://100.64.0.10/x?y=1" to "$here/100.64.0.10:80/x?y=1",
            "http://[fd7a:115c:a1e0::1]:7420/x" to "$here/[fd7a:115c:a1e0::1]:7420/x",
        )) {
            assertEquals(asked, bridge.carry(URL(url)).toString())
            val back = bridge.original(URL(asked))
            assertTrue("$back", sameOrigin(URL(url), back) && back.file == URL(url).file)
        }
        for (as_is in listOf("https://hub.example.com/x", "http://127.0.0.1:7420/x", "http://localhost:7420/x", "http://LOCALHOST:7420/x", "HTTP://LocalHost/x")) {
            assertEquals(URL(as_is).toString(), bridge.carry(URL(as_is)).toString())
            assertEquals(URL(as_is).toString(), bridge.original(URL(as_is)).toString())
        }
        for (bad in listOf("http://hub.example.com/x", "http://8.8.8.8/x", "http://10.0.0.1./x")) assertThrows(bad, IOException::class.java) { bridge.carry(URL(bad)) }
        // Another token's, or another port's: not this bridge's to read.
        val other = "http://127.0.0.1:${info.port}/h/${"0".repeat(64)}/10.0.0.1:80/x"
        assertEquals(other, bridge.original(URL(other)).toString())
        // Fetched, by the way native code fetches.
        thread(isDaemon = true) { asked().let { head(it.getInputStream()); it.say("HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nfile"); it.close() } }
        assertEquals("file", URL(here + "/$at/files/stream/ab").readText())
    }

    @Test
    fun nothingOffThisPhoneReachesIt() {
        val others = NetworkInterface.getNetworkInterfaces().asSequence().flatMap { it.inetAddresses.asSequence() }.filter { !it.isLoopbackAddress && it is java.net.Inet4Address }.toList()
        for (address in others) assertThrows(address.toString(), IOException::class.java) { Socket(address, info.port).close() }
        bridge.stop()
        // The JVM lets go of the port once the thread waiting on it has woken: a moment after `stop()`, not always before.
        val until = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
        while (runCatching { Socket("127.0.0.1", info.port).close() }.isSuccess) {
            assertTrue("still answered after it was stopped", System.nanoTime() < until)
            Thread.sleep(10)
        }
        val again = bridge.start()
        assertEquals("started again with the same token", info.token, again.token)
    }
}

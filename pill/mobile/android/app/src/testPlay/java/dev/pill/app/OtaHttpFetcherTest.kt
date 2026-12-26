package dev.pill.app

import java.io.File
import java.net.CookieHandler
import java.net.ServerSocket
import java.net.Socket
import java.net.URI
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.concurrent.thread
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/**
 * What an update's requests say, read off the wire, with the process's cookies set as Capacitor sets them
 * (`CookieHandler.setDefault`, `CapacitorCookies.load`).
 */
class OtaHttpFetcherTest {
    @get:Rule val scratch = TemporaryFolder()

    /** Has a cookie for everywhere, and writes down each time it is asked for one or given one. */
    private class Recording : CookieHandler() {
        val calls = CopyOnWriteArrayList<String>()

        override fun get(uri: URI, headers: Map<String, List<String>>): Map<String, List<String>> {
            calls += "get $uri"
            return mapOf("Cookie" to listOf("session=secret"))
        }

        override fun put(uri: URI, headers: Map<String, List<String>>) {
            calls += "put $uri"
        }
    }

    private val cookies = Recording()
    private val before: CookieHandler? = CookieHandler.getDefault()
    private val server = ServerSocket(0)
    private val base = "http://127.0.0.1:${server.localPort}"
    private val requests = CopyOnWriteArrayList<List<String>>()
    private val body = ByteArray(200_000) { it.toByte() }

    @Before
    fun serve() {
        CookieHandler.setDefault(cookies)
        thread(isDaemon = true) {
            while (!server.isClosed) runCatching { server.accept() }.getOrNull()?.use(::answer)
        }
    }

    @After
    fun stop() {
        server.close()
        CookieHandler.setDefault(before)
    }

    private fun answer(socket: Socket) {
        val lines = generateSequence(socket.getInputStream().bufferedReader()::readLine).takeWhile { it.isNotEmpty() }.toList()
        requests += lines
        val out = socket.getOutputStream()
        val always = "Set-Cookie: tracked=1; Path=/\r\nConnection: close\r\n"
        when (lines.first().split(' ')[1]) {
            "/file" -> out.write("HTTP/1.1 200 OK\r\nContent-Length: ${body.size}\r\n$always\r\n".toByteArray() + body)
            "/unsized" -> out.write("HTTP/1.1 200 OK\r\n$always\r\n".toByteArray() + body)
            "/moved" -> out.write("HTTP/1.1 302 Found\r\nLocation: /file\r\nContent-Length: 0\r\n$always\r\n".toByteArray())
            "/away" -> out.write("HTTP/1.1 302 Found\r\nLocation: https://evil.example/file\r\nContent-Length: 0\r\n$always\r\n".toByteArray())
            "/round" -> out.write("HTTP/1.1 302 Found\r\nLocation: /round\r\nContent-Length: 0\r\n$always\r\n".toByteArray())
            else -> out.write("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n$always\r\n".toByteArray())
        }
        out.flush()
    }

    private val fetcher = OtaHttpFetcher("pill-mobile/1.0.1", testBase = base)

    private fun codeOf(body: () -> Unit): String = try {
        body()
        "ok"
    } catch (e: OtaException) {
        e.code.text
    }

    @Test
    fun noCookieIsSentOrKeptAndNothingElseIsSaid() {
        val file = File(scratch.root, "a.zip")
        repeat(2) { assertArrayEquals(body, fetcher.fetch("$base/file", body.size)) }
        fetcher.download("$base/moved", file, body.size.toLong())
        assertArrayEquals(body, file.readBytes())
        assertEquals("missing", "network", codeOf { fetcher.fetch("$base/none", 10) })

        assertEquals("the process's cookies are never asked", emptyList<String>(), cookies.calls)
        assertEquals(5, requests.size)
        for (request in requests) {
            val headers = request.drop(1).associate { it.substringBefore(':').lowercase() to it.substringAfter(':').trim() }
            assertEquals(setOf("host", "connection", "user-agent", "accept-encoding"), headers.keys)
            assertEquals("pill-mobile/1.0.1", headers["user-agent"])
            assertEquals("identity", headers["accept-encoding"])
        }
        assertFalse(requests.flatten().any { "secret" in it || "tracked" in it })
    }

    @Test
    fun stopsPastTheSizeAndNeverGoesElsewhere() {
        assertEquals("size_mismatch", codeOf { fetcher.fetch("$base/file", body.size - 1) })
        assertEquals("size_mismatch", codeOf { fetcher.fetch("$base/unsized", body.size - 1) })
        assertEquals("ok", codeOf { fetcher.fetch("$base/unsized", body.size) })
        assertEquals("bad_url", codeOf { fetcher.fetch("$base/away", 10) })
        assertEquals("network", codeOf { fetcher.fetch("$base/round", 10) })
        assertEquals("bad_url", codeOf { fetcher.fetch("nowhere", 10) })
        // An app has no server of its own to be sent on to.
        assertEquals("bad_url", codeOf { OtaHttpFetcher("pill-mobile/1.0.1").fetch("$base/moved", 10) })
    }
}

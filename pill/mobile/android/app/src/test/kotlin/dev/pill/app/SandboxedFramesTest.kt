package dev.pill.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** Where a frame of the page may go, and what the sandbox host page is served with (`SandboxedFrames`). */
class SandboxedFramesTest {
    /** Left to Chromium, which holds them to the page's `frame-src`: never opened anywhere else either way. */
    @Test
    fun whatAFrameMayLoad() {
        for ((scheme, path) in listOf("https" to "/sandbox/frame.html", "https" to "/document/d/1/preview", "https" to "", "http" to "/", "HTTPS" to "/", "about" to null, "blob" to null)) {
            assertTrue("$scheme $path", SandboxedFrames.mayLoad(scheme, path))
        }
    }

    /** Pill's own links, other apps', a script's own and the phone's files: refused, and opened in no app. */
    @Test
    fun noFrameOpensAnotherApp() {
        for (scheme in listOf("pill", "PILL", "intent", "android-app", "market", "tel", "sms", "mailto", "geo", "whatsapp", "data", "javascript", "file", "content", "capacitor", "ws", "ftp", "", null)) {
            assertFalse("$scheme", SandboxedFrames.mayLoad(scheme, "/x"))
            assertFalse("$scheme", SandboxedFrames.mayLoad(scheme, null))
        }
    }

    @Test
    fun noFrameReadsCapacitorsOwnRoutes() {
        for (path in listOf("/_capacitor_file_/data/user/0/dev.pill.app/files/a", "/_capacitor_content_/media/1", "/_capacitor_http_interceptor_?u=https://x.example")) {
            assertFalse(path, SandboxedFrames.mayLoad("https", path))
            assertFalse(path, SandboxedFrames.mayLoad("http", path))
        }
    }

    @Test
    fun theSandboxPageHasItsPolicy() {
        val served = mapOf("Cache-Control" to "no-cache", "content-security-policy" to "default-src *")
        val headers = SandboxedFrames.headersFor("/sandbox/frame.html", served)
        assertEquals(setOf("Cache-Control", "Content-Security-Policy", "Connection-Allowlist"), headers.keys)
        assertEquals("no-cache", headers["Cache-Control"])
        assertTrue(headers.getValue("Content-Security-Policy").startsWith("sandbox allow-scripts allow-forms; default-src 'none'; "))
        assertEquals("()", headers["Connection-Allowlist"])
        assertEquals(SandboxedFrames.HEADERS, SandboxedFrames.headersFor("/sandbox/frame.html", null))
    }

    /** As a file's path is read: a web UI taken over the air answers each of these with the same page. */
    @Test
    fun theSandboxPageIsKnownHoweverItIsWritten() {
        for (path in listOf("//sandbox/frame.html", "/sandbox//frame.html", "///sandbox///frame.html", "/./sandbox/frame.html", "/sandbox/./frame.html", "/x/../sandbox/frame.html", "/sandbox/x/../frame.html", "/../sandbox/frame.html", "/sandbox/frame.html/", "/sandbox/frame.html/.")) {
            assertTrue(path, SandboxedFrames.isPage(path))
            assertEquals(path, SandboxedFrames.HEADERS, SandboxedFrames.headersFor(path, null))
            // The file it is read from: the same one.
            if (!path.startsWith("/..")) assertEquals(path, File("/ota/web/sandbox/frame.html"), File("/ota/web$path").canonicalFile)
        }
        for (path in listOf("/sandbox/../frame.html", "/sandbox/frame.html/..", "/sandbox/frame.html/x", "/x/sandbox/frame.html", "/sandbox/.../frame.html", "/sandbox/ frame.html", "/Sandbox/frame.html", "/sandbox\\frame.html", "/sandbox%2Fframe.html", "/..", "", null)) {
            assertFalse("$path", SandboxedFrames.isPage(path))
        }
    }

    @Test
    fun everyOtherPageIsServedAsItWas() {
        val served = mapOf("Cache-Control" to "no-cache")
        for (path in listOf("/", "/index.html", "/sandbox/", "/assets/sandbox/frame.html", "/sandbox/frame.html.js", null)) {
            assertEquals("$path", served, SandboxedFrames.headersFor(path, served))
        }
        assertEquals(emptyMap<String, String>(), SandboxedFrames.headersFor("/", null))
    }
}

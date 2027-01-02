package dev.pill.app

import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.PipedInputStream
import java.io.PipedOutputStream
import java.nio.ByteBuffer
import java.util.Base64
import kotlin.concurrent.thread
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** The view that is never shown: what may be asked of it, and who has it. The desktop's matrix (`offstage.rs`). */
class OffstageDeskTest {
    /** A view that runs nothing and keeps what it was given; its page's answers are the test's to say. */
    private class Raised(val id: Long, val page: String) : OffstageDesk.View {
        val ran = mutableListOf<String>()
        var ended = 0
        val token = Regex("\\}\\)\\(\"([0-9a-f]{32})\"\\)\\);</script>").find(page)!!.groupValues[1]

        override fun run(js: String) {
            assertEquals("nothing is run in a view that has ended", 0, ended)
            ran += js
        }

        override fun end() {
            ended++
        }

        /** The command it was last given. */
        val asked: JSONObject get() = ran.last().let { js ->
            val head = "window.pillOffstage(\"$token\","
            assertTrue(js, js.startsWith(head) && js.endsWith(");"))
            JSONObject(js.substring(head.length, js.length - 2))
        }
    }

    private class Stage : OffstageDesk.Stage {
        val raised = mutableListOf<Raised>()
        val timers = mutableListOf<Pair<Long, () -> Unit>>()
        var now = 0L
        var none = false

        override fun raise(id: Long, page: String): OffstageDesk.View? {
            assertTrue("one at a time", raised.all { it.ended == 1 })
            return if (none) null else Raised(id, page).also { raised += it }
        }

        override fun after(ms: Long, then: () -> Unit) {
            timers += now + ms to then
        }

        fun pass(ms: Long) {
            now += ms
            val due = timers.filter { it.first <= now }
            timers.removeAll(due)
            due.forEach { it.second() }
        }
    }

    private val stage = Stage()
    private val desk = OffstageDesk(stage)
    private val told = mutableListOf<OffstageTold>()
    private val view get() = stage.raised.last()

    private fun open(sessionId: String? = null, code: String = "run()", kind: String = "drawing", text: String = "<svg/>", side: Double = 640.0, timeoutMs: Double? = 5_000.0) =
        OffstageOpen(sessionId, code, kind, text, side, timeoutMs)

    private fun paint(sessionId: String, across: Double = 8.0, down: Double = 8.0, x: Double = 0.0, timeoutMs: Double? = 5_000.0) =
        OffstagePaint(sessionId, across, down, x, 0.0, 8.0, 8.0, timeoutMs)

    private fun say(t: String, n: Long = view.asked.getLong("n"), token: String = view.token, more: JSONObject.() -> Unit = {}) =
        desk.hear(view.id, JSONObject().put("type", "pill-offstage-native").put("token", token).put("n", n).put("t", t).apply(more).toString())

    private fun ready() = desk.hear(view.id, JSONObject().put("type", "pill-offstage-native").put("token", view.token).put("n", 0).put("t", "ready").toString())

    private fun refused(why: OffstageFault) = OffstageTold.Refused(why)

    private fun png(across: Int, down: Int): String {
        val b = ByteBuffer.allocate(45)
        b.put(byteArrayOf(0x89.toByte(), 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a)).putInt(13).putInt(0x49484452).putInt(across).putInt(down)
        return Base64.getEncoder().encodeToString(b.array())
    }

    /** A view that is up, with a file open in it: its name. */
    private fun up(): String {
        desk.open(open()) { told += it }
        ready()
        say("opened") { put("drawn", true) }
        return (told.removeAt(told.lastIndex) as OffstageTold.Opened).sessionId
    }

    @Test
    fun `a file is opened and painted in a view made for it, and the next has the same one`() {
        desk.open(open(text = "<svg a=\"\u2028\u2029</script>\"/>")) { told += it }
        assertTrue("nothing is run before its page is there", view.ran.isEmpty())
        ready()
        assertEquals(1, view.ran.size)
        assertFalse(view.ran[0].contains('\u2028') || view.ran[0].contains('\u2029'))
        assertEquals("open", view.asked.getString("t"))
        assertEquals("drawing", view.asked.getString("as"))
        assertEquals("<svg a=\"\u2028\u2029</script>\"/>", view.asked.getString("text"))
        assertEquals(640, view.asked.getInt("side"))
        say("opened") { put("drawn", true).put("title", "T").put("blurb", "b".repeat(5_000)) }
        val got = told.single() as OffstageTold.Opened
        assertEquals(listOf(true, "T", 4_096), listOf(got.drawn, got.title, got.blurb.length))
        told.clear()

        desk.paint(OffstagePaint(got.sessionId, 32.0, 20.0, -4.0, 0.0, 328.5, 200.0, null)) { told += it }
        assertEquals("""{"across":32,"down":20,"h":200,"t":"paint","w":328.5,"x":-4,"y":0}""", view.asked.run { remove("n"); "{" + keys().asSequence().toList().sorted().joinToString(",") { "\"$it\":" + if (get(it) is String) "\"${get(it)}\"" else (get(it) as Number).toDouble().let { d -> if (d % 1.0 == 0.0) d.toLong().toString() else d.toString() } } + "}" })
        say("painted") { put("png", png(32, 20)) }
        assertEquals(listOf(OffstageTold.Painted(png(32, 20))), told)

        desk.open(open(got.sessionId, text = "two")) { told += it }
        assertEquals(1, stage.raised.size)
        assertEquals("two", view.asked.getString("text"))
    }

    @Test
    fun `its time up, the process is ended and the next file has one of its own`() {
        val id = up()
        desk.paint(paint(id)) { told += it }
        stage.pass(4_999)
        assertEquals(0, view.ended)
        stage.pass(1)
        assertEquals(1, view.ended)
        assertEquals(listOf(refused(OffstageFault.TIMEOUT)), told)
        // What it still says is nobody's, and its name no one's.
        say("painted", n = 3) { put("png", png(8, 8)) }
        desk.paint(paint(id)) { told += it }
        desk.open(open(id)) { told += it }
        assertEquals(List(2) { refused(OffstageFault.GONE) }, told.drop(1))
        assertEquals(1, stage.raised.size)
        val old = view.token
        assertNotEquals(id, up())
        assertEquals(2, stage.raised.size)
        assertNotEquals(old, view.token)
    }

    @Test
    fun `a view whose page never comes has its time too`() {
        desk.open(open(timeoutMs = 8_000.0)) { told += it }
        stage.pass(7_999)
        assertTrue(told.isEmpty())
        stage.pass(1)
        assertEquals(listOf(refused(OffstageFault.TIMEOUT)), told)
        assertEquals(1, view.ended)
    }

    @Test
    fun `an answer in time is not stopped by the time it had, nor the next one's`() {
        val id = up()
        desk.paint(paint(id)) { told += it }
        stage.pass(4_000)
        say("painted") { put("png", png(8, 8)) }
        desk.paint(paint(id)) { told += it }
        stage.pass(2_000)
        assertEquals(0, view.ended)
        stage.pass(3_000)
        assertEquals(listOf(OffstageTold.Painted(png(8, 8)), refused(OffstageFault.TIMEOUT)), told)
    }

    @Test
    fun `one thing at a time, and a file by name in that view alone`() {
        desk.open(open()) { told += it }
        desk.open(open()) { told += it }
        ready()
        desk.open(open(code = "other()")) { told += it }
        assertEquals(List(2) { refused(OffstageFault.BUSY) }, told)
        told.clear()
        say("opened")
        val id = (told.removeAt(0) as OffstageTold.Opened).sessionId
        desk.open(open("another")) { told += it }
        desk.open(open(id, code = "other()")) { told += it }
        desk.paint(paint("another")) { told += it }
        assertEquals(List(3) { refused(OffstageFault.GONE) }, told)
        desk.paint(paint(id)) { told += it }
        desk.paint(paint(id)) { told += it }
        assertEquals(refused(OffstageFault.BUSY), told.last())
        assertEquals(1, stage.raised.size)
    }

    @Test
    fun `another script has another view, the old one ended first`() {
        up()
        val old = view
        desk.open(open(code = "other()")) { told += it }
        assertEquals(listOf(1, 0), stage.raised.map { it.ended })
        assertTrue(view.page.contains("other()") && !old.page.contains("other()"))
    }

    @Test
    fun `a process that goes is said of the file it was at, and of none when it was at none`() {
        val id = up()
        desk.paint(paint(id)) { told += it }
        desk.lost(view.id + 7, OffstageFault.DIED)
        assertTrue(told.isEmpty())
        desk.lost(view.id, OffstageFault.DIED)
        assertEquals(listOf(refused(OffstageFault.DIED)), told)
        up()
        desk.lost(view.id, OffstageFault.DIED)
        assertEquals(1, told.size)
        assertTrue(stage.raised.all { it.ended == 1 })
    }

    @Test
    fun `no view to be had is said so`() {
        stage.none = true
        desk.open(open()) { told += it }
        assertEquals(listOf(refused(OffstageFault.UNAVAILABLE)), told)
    }

    @Test
    fun `close with kill ends it at anything, without only at nothing, and another's never`() {
        val id = up()
        desk.paint(paint(id)) { told += it }
        desk.close(id, false)
        desk.close("another", true)
        assertEquals(0, view.ended)
        desk.close(id, true)
        assertEquals(1, view.ended)
        assertEquals(listOf(refused(OffstageFault.GONE)), told)
        up()
        desk.close(null, false)
        assertEquals(1, view.ended)
        desk.close(null, true)
    }

    @Test
    fun `the page that asked gone, or the app put away, says nothing of the file`() {
        desk.left()
        val id = up()
        desk.paint(paint(id)) { told += it }
        desk.left()
        assertEquals(listOf(refused(OffstageFault.GONE)), told)
        assertEquals(1, view.ended)
    }

    @Test
    fun `it is let go of once nothing is asked for a while`() {
        val id = up()
        stage.pass(6_000)
        desk.paint(paint(id)) { told += it }
        say("painted") { put("png", png(8, 8)) }
        stage.pass(6_000)
        assertEquals(0, view.ended)
        stage.pass(4_000)
        assertEquals(1, view.ended)
    }

    @Test
    fun `what is out of turn, or has not its word, is nothing`() {
        desk.open(open()) { told += it }
        val n = 1L
        say("opened", n = n)  // Its page has not said it is there: an answer all the same, as only the app's script has the word.
        assertEquals(1, told.size)
        told.clear()
        desk.close(null, true)
        desk.open(open()) { told += it }
        ready()
        val at = view.asked.getLong("n")
        say("opened", token = "0".repeat(32))
        say("opened", n = at + 1)
        for (text in listOf("", "{", "[]", "null", "{}", "{\"n\":\"1\"}", "[".repeat(100_000), "x".repeat(OffstageRules.SAID_MOST + 1))) desk.hear(view.id, text)
        desk.hear(view.id + 1, JSONObject().put("type", "pill-offstage-native").put("token", view.token).put("n", at).put("t", "opened").toString())
        ready()
        assertTrue(told.isEmpty())
        assertEquals("ready once is ready", 1, view.ran.size)
        say("failed")
        assertEquals(listOf(refused(OffstageFault.FAILED)), told)
        assertEquals("the view is as it was", 0, view.ended)
    }

    @Test
    fun `a picture is a PNG of the size asked for, or none`() {
        val id = up()
        // The head of one of 8 by 8, cut at 22 bytes and at 23 and padded there, with as much after it as a whole one has.
        val cut = listOf("iVBORw0KGgoAAAANSUhEUgAAAAgAAA==", "iVBORw0KGgoAAAANSUhEUgAAAAgAAAA=")
        assertEquals(listOf(22, 23), cut.map { Base64.getDecoder().decode(it).size })
        for (bad in listOf("", "AAAA", png(8, 9), png(9, 8), "!".repeat(60), "AAAA" + png(8, 8), png(8, 8).take(40)) + cut.map { it + "A".repeat(28) }) {
            desk.paint(paint(id)) { told += it }
            say("painted") { put("png", bad) }
            assertEquals(bad, refused(OffstageFault.FAILED), told.last())
        }
        desk.paint(paint(id)) { told += it }
        say("opened")
        assertEquals(refused(OffstageFault.FAILED), told.last())
        assertEquals("the view is as it was", 0, view.ended)
    }

    @Test
    fun `a file's text is bounded by its characters, whatever they are`() {
        val most = "•" + "x".repeat(OffstageRules.TEXT_MOST - 1)
        assertEquals(8 shl 20, most.length)
        val id = up()
        desk.open(open(id, kind = "slide", text = most)) { told += it }
        assertEquals(most, view.asked.getString("text"))
        say("opened") { put("drawn", true) }
        assertTrue((told.removeAt(0) as OffstageTold.Opened).drawn)
        val ran = view.ran.size
        desk.open(open(id, kind = "slide", text = most + "x")) { told += it }
        assertEquals(listOf(refused(OffstageFault.REFUSED)), told)
        assertEquals("it is not given to the view, which is as it was", listOf(ran, 0), listOf(view.ran.size, view.ended))
        for (text in listOf("•".repeat(OffstageRules.TEXT_MOST), "x".repeat(OffstageRules.TEXT_MOST))) {
            assertTrue(OffstageRules.allows(open(text = text)))
            assertFalse(OffstageRules.allows(open(text = text + "•")))
        }
    }

    @Test
    fun `what may be asked is bounded`() {
        val fine = listOf(open(), open(kind = "slide"), open(kind = "site", side = 0.0), open(text = ""), open(code = "x".repeat(OffstageRules.CODE_MOST)), open(code = "'<!--'"), open(code = "'<script'"))
        fine.forEachIndexed { i, req -> assertTrue("$i", OffstageRules.allows(req)) }
        val not = listOf(
            open(code = ""), open(code = "x".repeat(OffstageRules.CODE_MOST + 1)), open(code = "é".repeat(OffstageRules.CODE_MOST / 2) + "x"), open(code = "€".repeat(OffstageRules.CODE_MOST / 3 + 1)),
            open(kind = "page"), open(kind = ""), open(side = -1.0), open(side = 16_384.0), open(side = Double.NaN), open(side = Double.POSITIVE_INFINITY),
            open(code = "'</SCRIPT'"), open(code = "'<!--<Script'"),
        )
        not.forEachIndexed { i, req -> assertFalse("$i", OffstageRules.allows(req)) }
        desk.open(not[0]) { told += it }
        desk.paint(paint("s", across = 0.0)) { told += it }
        assertEquals(List(2) { refused(OffstageFault.REFUSED) }, told)
        assertTrue(stage.raised.isEmpty())

        for ((across, down) in listOf(1.0 to 1.0, 2_000.0 to 2_000.0, 16_383.0 to 244.0)) assertTrue("$across $down", OffstageRules.allows(paint("s", across, down)))
        for ((across, down) in listOf(0.0 to 1.0, 1.0 to 0.0, 1.5 to 1.0, 2_000.0 to 2_001.0, 16_384.0 to 1.0, Double.NaN to 1.0)) assertFalse("$across $down", OffstageRules.allows(paint("s", across, down)))
        assertTrue(OffstageRules.allows(paint("s", x = -1e7)))
        for (x in listOf(1e7 + 1, Double.NaN, Double.NEGATIVE_INFINITY)) assertFalse("$x", OffstageRules.allows(paint("s", x = x)))
    }

    @Test
    fun `time is held between a tenth of a second and ten`() {
        for ((asked, had) in listOf(null to 5_000L, Double.NaN to 5_000L, 0.0 to 100L, 99.0 to 100L, 4_000.0 to 4_000L, 10_001.0 to 10_000L, Double.POSITIVE_INFINITY to 10_000L, -5.0 to 100L)) assertEquals("$asked", had, OffstageRules.within(asked))
    }

    @Test
    fun `the page is the app's script and nothing else of anyone's`() {
        val code = "a('__TOKEN__ __NONCE__ __CODE__ $& \$1')"
        val page = OffstageRules.page(code, "tok", "non")
        assertTrue(page.contains("document.currentScript.remove();$code\n"))
        assertEquals(1, page.split(code).size - 1)
        val rest = page.replace(code, "")
        assertFalse(rest.contains("__"))
        assertEquals(2, rest.split("tok\"").size - 1)
        assertTrue(rest.contains("default-src 'none'; script-src 'nonce-non'") && rest.contains("<script nonce=\"non\">"))
        assertTrue(rest.contains("delete window.${OffstageRules.WAY_OUT};"))
        assertTrue(rest.contains("if (/RTC|WebTransport/.test(name)) delete window[name];"))
        for (word in listOf("connect-src", "frame-src", "http:", "https:", "blob:", "unsafe-eval", "Capacitor")) assertFalse(word, rest.contains(word))
        assertTrue(Regex("[0-9a-f]{32}").matches(OffstageRules.secret()))
        assertNotEquals(OffstageRules.secret(), OffstageRules.secret())
    }

    @Test
    fun `it loads what it has in hand and nothing from anywhere`() {
        for (s in listOf("data", "about", "DATA")) assertTrue(s, OffstageShut.lets(s))
        for (s in listOf("http", "https", "file", "content", "ws", "wss", "blob", "javascript", "intent", "capacitor", "", null)) assertFalse("$s", OffstageShut.lets(s))
    }

    @Test
    fun `words past a binder transaction's size go through a pipe whole, or not at all`() {
        val text = "é€😀<>\"\n".repeat(600_000)
        val from = PipedInputStream(1 shl 12)
        val to = PipedOutputStream(from)
        val writes = thread { OffstagePipe.write(to, text) }
        assertEquals(text, OffstagePipe.read(from, OffstageRules.TEXT_MOST * 6))
        writes.join()

        val whole = ByteArrayOutputStream().also { OffstagePipe.write(it, "words") }.toByteArray()
        assertEquals("words", OffstagePipe.read(ByteArrayInputStream(whole), 5))
        for (bad in listOf(whole.copyOf(whole.size - 1), whole.copyOf(2), ByteArray(0), byteArrayOf(-1, -1, -1, -1, 0))) assertThrows(IOException::class.java) { OffstagePipe.read(ByteArrayInputStream(bad), 100) }
        assertThrows(IOException::class.java) { OffstagePipe.read(ByteArrayInputStream(whole), 4) }
    }
}

package dev.pill.app

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PushPayloadTest {
    private fun str(o: JSONObject, k: String): String? = if (o.isNull(k)) null else o.getString(k)

    /** The payload as the vectors write it (snake_case, nulls explicit). */
    private fun assertMatches(name: String, expect: JSONObject, p: PushPayloadV1) {
        assertEquals(name, expect.getInt("v"), p.v)
        assertEquals(name, expect.getString("id"), p.id)
        assertEquals(name, expect.getString("kind"), p.kind)
        assertEquals(name, str(expect, "title"), p.title)
        assertEquals(name, str(expect, "body"), p.body)
        assertEquals(name, str(expect, "project_id"), p.projectId)
        assertEquals(name, str(expect, "project_name"), p.projectName)
        assertEquals(name, str(expect, "deep_link"), p.deepLink)
        assertEquals(name, str(expect, "collapse_id"), p.collapseId)
        assertEquals(name, if (expect.isNull("badge")) null else expect.getInt("badge"), p.badge)
        assertEquals(name, expect.getString("sound"), p.sound)
        if (expect.isNull("quick_approve")) {
            assertNull(name, p.quickApprove)
        } else {
            val qa = expect.getJSONObject("quick_approve")
            val got = p.quickApprove
            assertNotNull(name, got)
            assertEquals(name, qa.getString("ask_id"), got!!.askId)
            assertEquals(name, qa.getString("approve_label"), got.approveLabel)
            assertEquals(name, qa.getString("decline_label"), got.declineLabel)
            assertEquals(name, qa.getString("approve_value"), got.approveValue)
            assertEquals(name, qa.getString("decline_value"), got.declineValue)
        }
        if (expect.isNull("quick_reply")) {
            assertNull(name, p.quickReply)
        } else {
            val qr = expect.getJSONObject("quick_reply")
            assertEquals(name, QuickReplyAction(qr.getString("channel"), qr.getString("reply_label"), qr.getString("placeholder")), p.quickReply)
        }
        // No field the vectors do not know about.
        assertEquals(name, 13, expect.length())
    }

    @Test
    fun vectorPayloadsParseExactly() {
        val payloads = Vectors.json.getJSONArray("payloads")
        assertTrue(payloads.length() >= 42)
        for (i in 0 until payloads.length()) {
            val c = payloads.getJSONObject(i)
            val name = c.getString("name")
            val got = PushPayload.parse(c.getString("json"))
            if (c.isNull("expect")) {
                assertNull(name, got)
            } else {
                assertNotNull(name, got)
                assertMatches(name, c.getJSONObject("expect"), got!!)
            }
        }
    }

    @Test
    fun vectorPlaintextsParseToTheirFields() {
        val v = Vectors.json.getJSONArray("vectors").getJSONObject(0)
        val p = PushPayload.parse(v.getString("plaintext"))!!
        assertEquals("inbox_ask_blocking", p.kind)
        assertEquals("ask:ask_01M9V5TESTASK00000000000001", p.collapseId)
        assertEquals(3, p.badge)
        assertEquals("pill://inbox/ask_01M9V5TESTASK00000000000001", p.deepLink)
        assertEquals("prj_01M9V5TESTPROJECT000000000", p.projectId)
        assertEquals("ask_01M9V5TESTASK00000000000001", p.quickApprove!!.askId)
    }

    private fun parse(extra: String, kind: String = "inbox_notice"): PushPayloadV1? =
        PushPayload.parse("{\"v\":1,\"id\":\"ntf_a\",\"kind\":\"$kind\"${if (extra.isEmpty()) "" else ",$extra"}}")

    @Test
    fun versionIsExactlyTheNumberOne() {
        assertNotNull(PushPayload.parse("{\"v\":1.0,\"id\":\"a\",\"kind\":\"dismiss\"}"))
        assertNotNull(PushPayload.parse("{\"v\":1e0,\"id\":\"a\",\"kind\":\"dismiss\"}"))
        assertNotNull(PushPayload.parse("{\"v\":10e-1,\"id\":\"a\",\"kind\":\"dismiss\"}"))
        assertNull(PushPayload.parse("{\"v\":true,\"id\":\"a\",\"kind\":\"dismiss\"}"))
        assertNull(PushPayload.parse("{\"v\":\"1\",\"id\":\"a\",\"kind\":\"dismiss\"}"))
        assertNull(PushPayload.parse("{\"v\":1.5,\"id\":\"a\",\"kind\":\"dismiss\"}"))
        assertNull(PushPayload.parse("{\"v\":[1],\"id\":\"a\",\"kind\":\"dismiss\"}"))
        assertNull(PushPayload.parse("{\"id\":\"a\",\"kind\":\"dismiss\"}"))
        // A repeated key: the last one counts, as in JSON.parse.
        assertNotNull(PushPayload.parse("{\"v\":2,\"v\":1,\"id\":\"a\",\"kind\":\"dismiss\"}"))
        assertNull(PushPayload.parse("{\"v\":1,\"v\":2,\"id\":\"a\",\"kind\":\"dismiss\"}"))
    }

    @Test
    fun idAndKind() {
        assertNull(PushPayload.parse("{\"v\":1,\"id\":\"_a\",\"kind\":\"dismiss\"}"))
        assertNull(PushPayload.parse("{\"v\":1,\"id\":\"a\\n\",\"kind\":\"dismiss\"}"))
        assertNull(PushPayload.parse("{\"v\":1,\"id\":\"${"a".repeat(129)}\",\"kind\":\"dismiss\"}"))
        assertNotNull(PushPayload.parse("{\"v\":1,\"id\":\"${"a".repeat(128)}\",\"kind\":\"dismiss\"}"))
        assertNull(PushPayload.parse("{\"v\":1,\"id\":7,\"kind\":\"dismiss\"}"))
        assertNull(PushPayload.parse("{\"v\":1,\"id\":\"a\",\"kind\":\"Dismiss\"}"))
        for (k in PushPayload.KINDS) assertEquals(k, parse("", k)!!.kind)
    }

    /** Every kind the hub sends is kept, and Agent activity lands with the completions, quiet as sent. */
    @Test
    fun agentActivityIsKeptAndShownWithCompletions() {
        assertEquals(
            setOf("inbox_notice", "inbox_ask_blocking", "inbox_ask_nonblocking", "thread_done", "discussion_done", "agent_activity", "task_done", "agent_ping", "in_app_assistant", "update_available", "dismiss"),
            PushPayload.KINDS,
        )
        val p = PushPayload.parse("{\"v\":1,\"id\":\"ntf_g\",\"kind\":\"agent_activity\",\"collapse_id\":\"thread:thr_g\",\"sound\":\"none\"}")!!
        assertEquals("agent_activity", p.kind)
        assertEquals("none", p.sound)
        assertEquals("thread:thr_g", p.collapseId)
        for (k in listOf("thread_done", "discussion_done", "agent_activity", "task_done")) {
            assertEquals(k, PillNotifications.CHANNEL_COMPLETIONS, PillNotifications.channelFor(k))
        }
    }

    @Test
    fun strictJson() {
        assertNull(PushPayload.parse("{'v':1,'id':'a','kind':'dismiss'}"))
        assertNull(PushPayload.parse("{v:1,id:\"a\",kind:\"dismiss\"}"))
        assertNull(PushPayload.parse("{\"v\":1,\"id\":\"a\",\"kind\":\"dismiss\",}"))
        assertNull(PushPayload.parse("{\"v\":01,\"id\":\"a\",\"kind\":\"dismiss\"}"))
        assertNull(PushPayload.parse("{\"v\":1,\"id\":\"a\",\"kind\":\"dismiss\"} x"))
        assertNull(PushPayload.parse("\uFEFF{\"v\":1,\"id\":\"a\",\"kind\":\"dismiss\"}"))
        assertNull(PushPayload.parse("{\"v\":1,\"id\":\"a\",\"kind\":\"dismiss\"/* c */}"))
        assertNull(PushPayload.parse(""))
        assertNull(PushPayload.parse("null"))
        assertNull(PushPayload.parse("\"x\""))
        assertNotNull(PushPayload.parse(" \n\t{ \"v\" : 1 , \"id\" : \"a\" , \"kind\" : \"dismiss\" }\r\n"))
        assertEquals("é\u0000", parse("\"title\":\"\\u00e9\\u0000\"")!!.title)
        assertNull(parse("\"title\":\"\\u00g9\""))
        assertNull(parse("\"title\":\"tab\there\""))
    }

    @Test
    fun optionalFieldsDropToNull() {
        val p = parse("\"title\":7,\"body\":null,\"project_id\":\"../x\",\"project_name\":false,\"extra\":{\"a\":[1,2]}")!!
        assertNull(p.title)
        assertNull(p.body)
        assertNull(p.projectId)
        assertNull(p.projectName)
        assertEquals("prj_1", parse("\"project_id\":\"prj_1\"")!!.projectId)
    }

    @Test
    fun badge() {
        assertEquals(0, parse("\"badge\":0")!!.badge)
        assertEquals(0, parse("\"badge\":-0")!!.badge)
        assertEquals(2, parse("\"badge\":2.0")!!.badge)
        assertEquals(99999, parse("\"badge\":99999")!!.badge)
        assertNull(parse("\"badge\":100000")!!.badge)
        assertNull(parse("\"badge\":-1")!!.badge)
        assertNull(parse("\"badge\":1.5")!!.badge)
        assertNull(parse("\"badge\":true")!!.badge)
        assertNull(parse("\"badge\":\"3\"")!!.badge)
        assertNull(parse("\"badge\":1e400")!!.badge)
    }

    @Test
    fun collapseIdAndSound() {
        assertNull(parse("\"collapse_id\":\"\"")!!.collapseId)
        assertEquals("c".repeat(64), parse("\"collapse_id\":\"${"c".repeat(64)}\"")!!.collapseId)
        assertNull(parse("\"collapse_id\":\"${"c".repeat(65)}\"")!!.collapseId)
        assertNull(parse("\"collapse_id\":5")!!.collapseId)
        assertEquals("none", parse("\"sound\":\"none\"")!!.sound)
        assertEquals("default", parse("\"sound\":\"None\"")!!.sound)
        assertEquals("default", parse("\"sound\":null")!!.sound)
    }

    @Test
    fun quickApprove() {
        val full = parse(
            "\"quick_approve\":{\"ask_id\":\"ask_1\",\"approve_label\":\"Ship it\",\"decline_label\":\"Hold\"," +
                "\"approve_value\":\"go\",\"decline_value\":\"stop\"}",
            "inbox_ask_blocking",
        )!!.quickApprove!!
        assertEquals(QuickApproveAction("ask_1", "Ship it", "Hold", "go", "stop"), full)
        val defaults = parse(
            "\"quick_approve\":{\"ask_id\":\"ask_1\",\"approve_label\":\"\",\"decline_label\":3,\"approve_value\":null}",
            "inbox_ask_nonblocking",
        )!!.quickApprove!!
        assertEquals(QuickApproveAction("ask_1", "Approve", "Decline", "yes", "no"), defaults)
        assertNull(parse("\"quick_approve\":{\"ask_id\":\"ask_1\"}", "inbox_notice")!!.quickApprove)
        assertNull(parse("\"quick_approve\":{\"ask_id\":5}", "inbox_ask_blocking")!!.quickApprove)
        assertNull(parse("\"quick_approve\":[\"ask_1\"]", "inbox_ask_blocking")!!.quickApprove)
        assertNull(parse("\"quick_approve\":true", "inbox_ask_blocking")!!.quickApprove)
    }

    @Test
    fun notificationLinks() {
        val ok = listOf(
            "pill://inbox/ask_x",
            "pill://inbox/ask_x/",
            "PILL://INBOX/ask_x",
            "pill://thread/thr_1?project=prj_1",
            "pill://discussion/thr_1",
            "pill://task/itm_1?outcome=out_1&project=prj_1",
            "pill://task/itm_1?outcome=out_1",
            "pill://inbox/a?",
            "pill://inbox/a?&",
            "pill://inbox/a?project=p%5F1",
            "pill://inbox/a?proj%65ct=p",
            "pill://settings/updates",
            "PILL://Settings/Updates/",
        )
        for (link in ok) assertTrue(link, DeepLink.isNotificationLink(link))
        val bad = listOf(
            "pill://share",
            "pill://pair?relay=https%3A%2F%2Fpill.link&hub=abcdefghijklmnopqrstuvwxyz234567#k=x&t=y",
            "https://pill.link/pair/abcdefghijklmnopqrstuvwxyz234567",
            "pill://inbox/a#frag",
            "pill://inbox/a#",
            " pill://inbox/a",
            "pill://inbox/a ",
            "pill://inbox/a\u00A0",
            "pill://inbox/a\n",
            "pill://inbox/a//",
            "pill://inbox/../x",
            "pill://inbox/_x",
            "pill://inbox",
            "pill://inbox/",
            "pill://settings",
            "pill://settings/vault",
            "pill://settings/updates/whats-new",
            "pill://settings/updates?project=p",
            "pill://settings/updates#",
            "pill://thread/t?outcome=o",
            "pill://inbox/a?project=p&project=q",
            "pill://inbox/a?project=",
            "pill://inbox/a?project=a/b",
            "pill://inbox/a?x=1",
            "pill:/inbox/a",
            "javascript:alert(1)",
            "pill://inbox/a\u2003b",
            "",
            // ASCII-only case folding: Unicode letters that fold to i or k are not Pill's.
            "p\u0131ll://inbox/x",
            "p\u0130ll://inbox/x",
            "pill://tas\u212A/x",
            "pill://\u0130nbox/x",
        )
        for (link in bad) assertFalse(link, DeepLink.isNotificationLink(link))
        assertNull(parse("\"deep_link\":\" pill://inbox/a\"")!!.deepLink)
        assertEquals("pill://inbox/a", parse("\"deep_link\":\"pill://inbox/a\"")!!.deepLink)
    }

    @Test
    fun loneSurrogatesBecomeReplacementCharacters() {
        assertEquals("\uFFFDx", PushPayload.wellFormed("\uD800x"))
        assertEquals("\uFFFD\uFFFD", PushPayload.wellFormed("\uDC00\uD800"))
        assertEquals("a\uFFFD", PushPayload.wellFormed("a\uD83D"))
        assertEquals("\uD83D\uDE80", PushPayload.wellFormed("\uD83D\uDE80"))
        assertEquals("plain é", PushPayload.wellFormed("plain é"))
        assertEquals("\uFFFDx", parse("\"body\":\"\\ud800x\"")!!.body)
        assertEquals("\uD83D\uDE80", parse("\"title\":\"\\ud83d\\ude80\"")!!.title)
        // A key written with escapes is the same key.
        assertEquals("esc", parse("\"\\u0074itle\":\"esc\"")!!.title)
    }

    @Test
    fun quickApproveBounds() {
        val qa = { extra: String -> parse("\"quick_approve\":{\"ask_id\":\"ask_x\"$extra}", "inbox_ask_blocking")!!.quickApprove }
        assertEquals("A".repeat(64), qa(",\"approve_label\":\"${"A".repeat(64)}\"")!!.approveLabel)
        assertEquals("Approve", qa(",\"approve_label\":\"${"A".repeat(65)}\"")!!.approveLabel)
        assertEquals("Decline", qa(",\"decline_label\":\"\"")!!.declineLabel)
        assertEquals("v".repeat(1024), qa(",\"approve_value\":\"${"v".repeat(1024)}\"")!!.approveValue)
        assertNull(qa(",\"approve_value\":\"${"v".repeat(1025)}\""))
        assertNull(qa(",\"decline_value\":\"${"v".repeat(1025)}\""))
        assertEquals("no", qa(",\"decline_value\":\"\"")!!.declineValue)
    }

    @Test
    fun displayTitleFallsBackToProjectThenPill() {
        assertEquals("Hello", PushPayload.displayTitle(parse("\"title\":\"Hello\",\"project_name\":\"P\"")!!))
        assertEquals("P", PushPayload.displayTitle(parse("\"title\":\"\",\"project_name\":\"P\"")!!))
        assertEquals("P", PushPayload.displayTitle(parse("\"title\":\"  \",\"project_name\":\"P\"")!!))
        assertEquals("Pill", PushPayload.displayTitle(parse("\"title\":\" \",\"project_name\":\"\"")!!))
        assertEquals("Pill", PushPayload.displayTitle(parse("")!!))
    }

    @Test
    fun quickAnswerValuesAreCapped() {
        assertTrue(QuickAnswerQueue.isValid("ask_1", "v".repeat(1024)))
        assertFalse(QuickAnswerQueue.isValid("ask_1", "v".repeat(1025)))
        assertFalse(QuickAnswerQueue.isValid("ask_1", ""))
        assertFalse(QuickAnswerQueue.isValid("../x", "yes"))
        val long = "v".repeat(1025)
        assertEquals(emptyList<QuickAnswer>(), QuickAnswerQueue.decode("[{\"askId\":\"a\",\"value\":\"$long\",\"at\":5}]"))
    }

    @Test
    fun quickAnswerQueueMerges() {
        var list = emptyList<QuickAnswer>()
        list = QuickAnswerQueue.merge(list, QuickAnswer("ask_1", "yes", 1))
        list = QuickAnswerQueue.merge(list, QuickAnswer("ask_2", "no", 2))
        list = QuickAnswerQueue.merge(list, QuickAnswer("ask_1", "no", 3))
        assertEquals(listOf(QuickAnswer("ask_2", "no", 2), QuickAnswer("ask_1", "no", 3)), list)
        for (i in 0 until 60) list = QuickAnswerQueue.merge(list, QuickAnswer("ask_n$i", "yes", 10L + i))
        assertEquals(QuickAnswerQueue.MAX, list.size)
        assertEquals("ask_n59", list.last().askId)
        assertEquals(list, QuickAnswerQueue.decode(QuickAnswerQueue.encode(list)))
        assertEquals(emptyList<QuickAnswer>(), QuickAnswerQueue.decode("not json"))
        assertEquals(listOf(QuickAnswer("a", "v", 5)), QuickAnswerQueue.decode("[{\"askId\":\"a\",\"value\":\"v\",\"at\":5},{\"askId\":\"../x\",\"value\":\"v\",\"at\":1},7]"))
    }
}

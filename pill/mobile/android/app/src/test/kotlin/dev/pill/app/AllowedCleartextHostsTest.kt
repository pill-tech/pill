package dev.pill.app

import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Plain http only to this machine, the local network and the tailnet (`AllowedCleartextHosts`). */
class AllowedCleartextHostsTest {
    private fun yes(vararg hosts: String) = hosts.forEach { assertTrue(it, AllowedCleartextHosts.isAllowed(it)) }
    private fun no(vararg hosts: String?) = hosts.forEach { assertFalse(it.toString(), AllowedCleartextHosts.isAllowed(it)) }

    @Test
    fun thisMachine() {
        yes("localhost", "LOCALHOST", "127.0.0.1", "127.9.8.7", "::1", "[::1]", "0:0:0:0:0:0:0:1")
        no("a.localhost", "127.1", "127.0.0.256", "::2", "0.0.0.0")
    }

    @Test
    fun theLocalNetwork() {
        yes("10.0.0.1", "10.255.255.255", "172.16.0.1", "172.31.255.255", "192.168.1.20", "[fd12:3456::1]", "fc00::1")
        no("172.15.255.255", "172.32.0.1", "192.167.1.1", "192.169.0.1", "11.0.0.1", "fe80::1")
    }

    @Test
    fun theTailnet() {
        yes("100.64.0.0", "100.64.0.1", "100.64.0.10", "100.127.255.255", "fd7a:115c:a1e0::1", "[FD7A:115C:A1E0:AB12::9]", "::ffff:100.101.1.2")
        // The mapped form as Chromium hands it over: hex groups (100.101.1.2).
        yes("::ffff:6465:102", "[::ffff:6465:102]", "0:0:0:0:0:ffff:6465:102")
        no("100.63.255.255", "100.128.0.0", "100.128.0.1", "fe7a::1", "::ffff:808:808", "::ffff:6480:1")
    }

    @Test
    fun anythingElse() {
        no(null, "", " ", "hub.example.com", "mbp.tail1234.ts.net", "8.8.8.8", "2001:db8::1", "::ffff:8.8.8.8", "1:2:3:4:5:6:7:8:9", "1::2::3", "100.64.0.1.example.com", "gggg::1")
    }

    /** A leading-zero octet reads as octal to some resolvers (`010.0.0.1` is `8.0.0.1`): refused, as `tailnet.ts` does. */
    @Test
    fun leadingZeroOctets() {
        no("010.0.0.1", "0127.0.0.1", "127.0.0.01", "100.077.0.1", "100.64.00.1", "192.168.001.1", "00.0.0.0", "::ffff:100.064.0.1")
        yes("100.64.0.1", "10.0.0.0", "127.0.0.0")
    }

    /** The web view itself speaks plain http to this phone alone: a hub elsewhere is `LoopbackHubBridge`'s to reach. */
    @Test
    fun whatTheWebViewAsksFor() {
        for ((scheme, host) in listOf("https" to "hub.example.com", "https" to "localhost", "data" to null, "blob" to null, null to null, "HTTP" to "127.0.0.1", "ws" to "127.0.0.1", "http" to "localhost")) {
            assertTrue("$scheme $host", AllowedCleartextHosts.allowsWebView(scheme, host))
        }
        for ((scheme, host) in listOf("http" to "100.64.0.10", "ws" to "192.168.1.20", "http" to "[fd7a:115c:a1e0::1]", "http" to "hub.example.com", "WS" to "8.8.8.8", "http" to "127.0.0.2", "http" to null)) {
            assertFalse("$scheme $host", AllowedCleartextHosts.allowsWebView(scheme, host))
        }
    }

    /** Native fetches (`PillNativePlugin.streamUrl`, which every redirect goes through too) keep the same rule. */
    @Test
    fun nativeFileFetches() {
        val path = "/files/stream/" + "a".repeat(64)
        for (ok in listOf(
            "https://hub.example.com$path",
            "http://127.0.0.1:7420$path",
            "http://localhost:7420$path",
            "http://192.168.1.20:7420$path",
            "http://100.64.0.10:7420$path",
            "http://[fd7a:115c:a1e0::1]:7420$path",
            "http://[::ffff:6465:102]:7420$path",
        )) assertNotNull(ok, streamUrl(ok))
        for (bad in listOf(
            "http://hub.example.com$path",
            "http://mbp.tail1234.ts.net:7420$path",
            "http://8.8.8.8$path",
            "http://100.128.0.1:7420$path",
            "http://[2001:db8::1]$path",
            "http://[::ffff:808:808]$path",
            "http://010.0.0.1:7420$path",
            "http://100.077.0.1:7420$path",
            "http://192.168.001.20:7420$path",
        )) assertNull(bad, streamUrl(bad))
    }
}

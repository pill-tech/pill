package dev.pill.app

/**
 * Where the app may speak plain `http` (and plain `ws`): this machine, the local network and the tailnet, as the hub
 * reads them (`proto/src/api.rs` `near_host`). Nowhere else. [LoopbackHubBridge] is what speaks it; the web view itself
 * may only to this machine ([allowsWebView]).
 *
 * - this machine: `localhost`, `127.0.0.0/8`, `::1`
 * - the local network: `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, IPv6 unique local `fc00::/7`
 * - the tailnet: `100.64.0.0/10` and `fd7a:115c:a1e0::/48`, whose traffic WireGuard carries encrypted
 *
 * Addresses only, read as written: a name other than `localhost` is never resolved here (where it goes is DNS's to
 * say), so `hub.example.com` over plain http is refused. Pure Kotlin, so it is tested on the JVM.
 */
object AllowedCleartextHosts {
    /** Whether plain http to `host` (a URL's host, IPv6 with or without `[…]`) is allowed. */
    fun isAllowed(host: String?): Boolean {
        val h = host?.trim()?.lowercase()?.removePrefix("[")?.removeSuffix("]")?.removeSuffix(".") ?: return false
        if (h.isEmpty()) return false
        if (h == "localhost") return true
        ipv4(h)?.let { return allowedV4(it) }
        ipv6(h)?.let { return allowedV6(it) }
        return false
    }

    /**
     * Whether a request the web view makes may go: anything but plain `http` / `ws` goes (https, the app's own
     * `https://localhost`, `data:`, `blob:`), and plain only to this phone, by the two names the network security
     * config has.
     */
    fun allowsWebView(scheme: String?, host: String?): Boolean {
        val s = scheme?.lowercase() ?: return true
        if (s != "http" && s != "ws") return true
        return host?.lowercase() in setOf("127.0.0.1", "localhost")
    }

    private fun allowedV4(o: IntArray): Boolean {
        val (a, b) = o[0] to o[1]
        return a == 127 || a == 10 || (a == 172 && b in 16..31) || (a == 192 && b == 168) || (a == 100 && b in 64..127)
    }

    private fun allowedV6(g: IntArray): Boolean {
        // ::1
        if (g.take(7).all { it == 0 } && g[7] == 1) return true
        // ::ffff:a.b.c.d, an IPv4 address written as IPv6.
        if (g.take(5).all { it == 0 } && g[5] == 0xffff) {
            return allowedV4(intArrayOf(g[6] shr 8, g[6] and 0xff, g[7] shr 8, g[7] and 0xff))
        }
        // fc00::/7 (fd7a:115c:a1e0::/48, the tailnet's, lies inside it).
        return (g[0] and 0xfe00) == 0xfc00
    }

    /**
     * Four decimal octets, each 0 to 255, nothing else (no `127.1`, no leading `+`, no leading zero: `010.0.0.1` reads
     * as octal to some resolvers, so it is refused, as `tailnet.ts` `IPV4` refuses it).
     */
    private fun ipv4(h: String): IntArray? {
        val parts = h.split('.')
        if (parts.size != 4) return null
        val out = IntArray(4)
        for ((i, p) in parts.withIndex()) {
            if (p.isEmpty() || p.length > 3 || !p.all { it in '0'..'9' }) return null
            if (p.length > 1 && p[0] == '0') return null
            val v = p.toInt()
            if (v > 255) return null
            out[i] = v
        }
        return out
    }

    /** Eight 16-bit groups, `::` expanded, a dotted IPv4 tail read as two groups; null when it is not one. */
    private fun ipv6(raw: String): IntArray? {
        if (!raw.contains(':')) return null
        val h = raw.substringBefore('%')
        val halves = h.split("::")
        if (halves.size > 2) return null
        fun groups(part: String): List<Int>? {
            if (part.isEmpty()) return emptyList()
            val out = ArrayList<Int>()
            val bits = part.split(':')
            for ((i, b) in bits.withIndex()) {
                if (b.contains('.')) {
                    if (i != bits.size - 1) return null
                    val v4 = ipv4(b) ?: return null
                    out.add((v4[0] shl 8) or v4[1])
                    out.add((v4[2] shl 8) or v4[3])
                } else {
                    if (b.isEmpty() || b.length > 4 || !b.all { it in '0'..'9' || it in 'a'..'f' }) return null
                    out.add(b.toInt(16))
                }
            }
            return out
        }
        val head = groups(halves[0]) ?: return null
        val tail = if (halves.size == 2) groups(halves[1]) ?: return null else emptyList()
        val gap = 8 - head.size - tail.size
        if (halves.size == 2 && gap < 1) return null
        if (halves.size == 1 && head.size != 8) return null
        return (head + List(if (halves.size == 2) gap else 0) { 0 } + tail).toIntArray()
    }
}

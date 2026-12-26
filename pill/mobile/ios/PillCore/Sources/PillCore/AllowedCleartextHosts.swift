// Where the app's own fetches may speak plain http, and what a share may link to: rules the app target asks
// (`PillNativePlugin`), kept here so they are tested without it.

import Foundation

/// Where native code may fetch over plain `http`: this machine, the local network and the tailnet, as the hub reads
/// them (`proto/src/api.rs` `near_host`), and as Android's `AllowedCleartextHosts.kt` does; the two are kept the same.
/// App Transport Security holds the web view to its own list (`Info.plist`), which also lets a `.local` name through.
///
/// Addresses only, read as written: a name other than `localhost` is never resolved here (where it goes is DNS's to
/// say), so `hub.example.com` over plain http is refused.
public enum AllowedCleartextHosts {
    /// Whether plain http to `host` (a URL's host, IPv6 with or without `[…]`) is allowed.
    public static func isAllowed(_ host: String?) -> Bool {
        guard var h = host?.lowercased() else { return false }
        if h.hasPrefix("["), h.hasSuffix("]") { h = String(h.dropFirst().dropLast()) }
        if h == "localhost" { return true }
        if let v4 = ipv4(h) { return allowedV4(v4) }
        if let v6 = ipv6(h) { return allowedV6(v6) }
        return false
    }

    private static func allowedV4(_ o: [Int]) -> Bool {
        let (a, b) = (o[0], o[1])
        return a == 127 || a == 10 || (a == 172 && (16...31).contains(b)) || (a == 192 && b == 168) || (a == 100 && (64...127).contains(b))
    }

    private static func allowedV6(_ g: [Int]) -> Bool {
        // ::1
        if g.dropLast().allSatisfy({ $0 == 0 }), g[7] == 1 { return true }
        // ::ffff:a.b.c.d, an IPv4 address written as IPv6.
        if g.prefix(5).allSatisfy({ $0 == 0 }), g[5] == 0xFFFF {
            return allowedV4([g[6] >> 8, g[6] & 0xFF, g[7] >> 8, g[7] & 0xFF])
        }
        // fc00::/7 (fd7a:115c:a1e0::/48, the tailnet's, lies inside it).
        return (g[0] & 0xFE00) == 0xFC00
    }

    /// Four decimal octets, each 0 to 255, nothing else: no `127.1`, no sign, and no leading zero (`010.0.0.1` reads as
    /// octal to some resolvers).
    private static func ipv4(_ h: String) -> [Int]? {
        let parts = h.split(separator: ".", omittingEmptySubsequences: false)
        guard parts.count == 4 else { return nil }
        var out: [Int] = []
        for p in parts {
            guard (1...3).contains(p.utf8.count), p.utf8.allSatisfy({ (0x30...0x39).contains($0) }), p.utf8.count == 1 || p.first != "0",
                  let v = Int(p), v <= 255 else { return nil }
            out.append(v)
        }
        return out
    }

    /// Eight 16-bit groups, `::` expanded, a dotted IPv4 tail read as two groups; nil when it is not one.
    private static func ipv6(_ raw: String) -> [Int]? {
        guard raw.contains(":") else { return nil }
        // A zone (`%en0`) names no address of its own.
        let h = raw.prefix(while: { $0 != "%" })
        var halves: [Substring] = [h]
        if let gap = h.range(of: "::") {
            halves = [h[..<gap.lowerBound], h[gap.upperBound...]]
            if halves[1].contains("::") || halves[1].hasPrefix(":") { return nil }
        }
        func groups(_ part: Substring) -> [Int]? {
            if part.isEmpty { return [] }
            var out: [Int] = []
            let bits = part.split(separator: ":", omittingEmptySubsequences: false)
            for (i, b) in bits.enumerated() {
                if b.contains(".") {
                    guard i == bits.count - 1, let v4 = ipv4(String(b)) else { return nil }
                    out.append(v4[0] << 8 | v4[1])
                    out.append(v4[2] << 8 | v4[3])
                } else {
                    guard (1...4).contains(b.utf8.count), b.utf8.allSatisfy({ (0x30...0x39).contains($0) || (0x61...0x66).contains($0) }),
                          let v = Int(b, radix: 16) else { return nil }
                    out.append(v)
                }
            }
            return out
        }
        guard let head = groups(halves[0]) else { return nil }
        if halves.count == 1 { return head.count == 8 ? head : nil }
        guard let tail = groups(halves[1]) else { return nil }
        let gap = 8 - head.count - tail.count
        return gap < 1 ? nil : head + Array(repeating: 0, count: gap) + tail
    }
}

/// A link the page asks to share: a web address alone. The share sheet hands a `file:` URL on as the file it names, so
/// any other scheme could carry a file of the app's out of it.
public enum ShareLink {
    public static func url(_ text: String?) -> URL? {
        guard let text, let url = URL(string: text), let scheme = url.scheme?.lowercased(), scheme == "https" || scheme == "http",
              let host = url.host, !host.isEmpty else { return nil }
        return url
    }
}

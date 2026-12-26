// Which `pill://` links a notification may carry: a port of `isNotificationLink` in the web client's
// `platform/deepLink.ts`, read just as strictly. Only an ask or notice, a thread, a discussion, a task or Updates qualifies:
//
//   pill://inbox/<id>   pill://thread/<id>   pill://discussion/<id>   pill://task/<id>[?outcome=<id>]
//   any of these may add ?project=<id>; a trailing slash is allowed; no fragment and no other query key.
//   pill://settings/updates   (a release found; no other page of Settings, and no query)
//
// Never a pairing link (a notification must not be able to pair the app with another hub) nor the share inbox.

import Foundation

public enum DeepLink {
    static let maxLength = 4096
    static let pathKinds: Set<String> = ["inbox", "thread", "discussion", "task"]

    public static func isNotificationLink(_ raw: String) -> Bool {
        // No surrounding space (nor any inside: the reference refuses whitespace and control characters anywhere).
        let scalars = Array(raw.unicodeScalars)
        guard !scalars.isEmpty, raw.utf16.count <= maxLength, !scalars.contains(where: isSpaceOrControl) else { return false }
        // The scheme is `pill`, in any case.
        let prefix = Array("pill://".unicodeScalars)
        guard scalars.count >= prefix.count else { return false }
        for (got, want) in zip(scalars, prefix) where lowerASCII(got) != want { return false }
        // Split on scalars, not Characters: a combining mark must not glue itself onto a `/`, `?` or `#`.
        let rest = scalars[prefix.count...]

        // `#` anywhere refuses: a notification link has no fragment.
        guard !rest.contains("#") else { return false }
        let path: ArraySlice<Unicode.Scalar>
        var query: ArraySlice<Unicode.Scalar> = []
        if let q = rest.firstIndex(of: "?") {
            path = rest[rest.startIndex..<q]
            query = rest[rest.index(after: q)...]
        } else {
            path = rest
        }

        var parts = path.split(separator: "/", omittingEmptySubsequences: false).map { String(String.UnicodeScalarView($0)) }
        // ASCII case folding only, as the reference's `asciiLower`: `.lowercased()` would fold the Kelvin sign into
        // `k`, and Swift's `==` treats it as `K` (canonical equivalence), so compare ASCII bytes.
        let head = asciiLower(parts.first ?? "")
        if head.utf8.elementsEqual("settings".utf8) {
            if parts.count == 3, parts[2].isEmpty { parts.removeLast() }
            return parts.count == 2 && asciiLower(parts[1]).utf8.elementsEqual("updates".utf8) && query.isEmpty
        }
        guard head.utf8.allSatisfy({ $0 < 0x80 }), pathKinds.contains(head) else { return false }
        // Exactly `<kind>/<id>`, an optional trailing slash aside.
        if parts.count == 3, parts[2].isEmpty { parts.removeLast() }
        guard parts.count == 2, SafeId.isValid(parts[1]) else { return false }

        var seen: [String: Int] = [:]
        for (key, value) in formParams(String(String.UnicodeScalarView(query))) {
            let allowed = key == "project" || (head == "task" && key == "outcome")
            guard allowed, SafeId.isValid(value) else { return false }
            seen[key, default: 0] += 1
            guard seen[key]! == 1 else { return false }
        }
        return true
    }

    /// JavaScript's `\s` and the C0 controls and DEL, the characters the reference refuses anywhere in a link.
    static func isSpaceOrControl(_ s: Unicode.Scalar) -> Bool {
        switch s.value {
        case 0x00...0x20, 0x7f, 0xa0, 0x1680, 0x2000...0x200a, 0x2028, 0x2029, 0x202f, 0x205f, 0x3000, 0xfeff:
            return true
        default:
            return false
        }
    }

    /// A-Z to a-z, nothing else.
    public static func asciiLower(_ text: String) -> String {
        String(String.UnicodeScalarView(text.unicodeScalars.map(lowerASCII)))
    }

    private static func lowerASCII(_ s: Unicode.Scalar) -> Unicode.Scalar {
        (0x41...0x5a).contains(s.value) ? Unicode.Scalar(s.value + 0x20)! : s
    }

    /// A query string read as `new URLSearchParams(text)` reads it (WHATWG application/x-www-form-urlencoded): one
    /// leading `?` dropped, split on `&`, empty pieces skipped, `+` as space, then percent-decoded as UTF-8.
    static func formParams(_ text: String) -> [(String, String)] {
        var bytes = Array(text.utf8)
        if bytes.first == UInt8(ascii: "?") { bytes.removeFirst() }
        var out: [(String, String)] = []
        for piece in bytes.split(separator: UInt8(ascii: "&"), omittingEmptySubsequences: true) {
            let name: ArraySlice<UInt8>
            let value: ArraySlice<UInt8>
            if let eq = piece.firstIndex(of: UInt8(ascii: "=")) {
                name = piece[piece.startIndex..<eq]
                value = piece[piece.index(after: eq)...]
            } else {
                name = piece
                value = []
            }
            out.append((formDecode(name), formDecode(value)))
        }
        return out
    }

    private static func formDecode(_ raw: ArraySlice<UInt8>) -> String {
        let bytes = raw.map { $0 == UInt8(ascii: "+") ? UInt8(ascii: " ") : $0 }
        var out = [UInt8]()
        out.reserveCapacity(bytes.count)
        var i = 0
        while i < bytes.count {
            if bytes[i] == UInt8(ascii: "%"), i + 2 < bytes.count, let hi = hexValue(bytes[i + 1]), let lo = hexValue(bytes[i + 2]) {
                out.append(hi << 4 | lo)
                i += 3
            } else {
                out.append(bytes[i])
                i += 1
            }
        }
        return String(decoding: out, as: UTF8.self)
    }

    private static func hexValue(_ c: UInt8) -> UInt8? {
        switch c {
        case 0x30...0x39: return c - 0x30
        case 0x41...0x46: return c - 0x41 + 10
        case 0x61...0x66: return c - 0x61 + 10
        default: return nil
        }
    }
}

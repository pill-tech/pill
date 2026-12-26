// A small JSON reader that reads text exactly as JavaScript's `JSON.parse` does, so a payload means the same on
// every device (`parsePushPayload` in the web client is the reference; the `payloads` vectors pin it). Neither
// `JSONDecoder` nor `JSONSerialization` can promise that: they differ on duplicate keys, on numbers too large for a
// double, and on lone surrogates.
//
//   - strict RFC 8259 grammar: no leading zeros, no trailing garbage, whitespace only space, tab, CR and LF
//   - a later duplicate key wins
//   - every number is a double (`1.0` and `1e0` are 1; `1e400` is infinite), booleans are never numbers
//   - `\u` escapes are read in keys and values; a lone surrogate becomes U+FFFD (the reference's `wellFormed`), a
//     valid escaped pair stays one character

import Foundation

public enum JSONValue: Equatable {
    case null
    case bool(Bool)
    case number(Double)
    case string(String)
    case array([JSONValue])
    case object([String: JSONValue])

    public var string: String? {
        if case .string(let s) = self { return s }
        return nil
    }
}

public enum StrictJSON {
    /// Deeper nesting is refused rather than risking the stack; no payload comes close.
    static let maxDepth = 256

    /// `uniqueKeys` refuses an object that says one key twice, where two readers could each take another (what a
    /// signature is checked by: `OtaVerifier`).
    public static func parse(_ text: String, uniqueKeys: Bool = false) -> JSONValue? {
        var reader = Reader(units: Array(text.utf16), uniqueKeys: uniqueKeys)
        reader.skipSpace()
        guard let value = reader.value(depth: 0) else { return nil }
        reader.skipSpace()
        return reader.at == reader.units.count ? value : nil
    }

    public static func parse(_ data: Data, uniqueKeys: Bool = false) -> JSONValue? {
        // The envelope's plaintext is already strict UTF-8 (PushCrypto.open); anything else is refused.
        let text = String(decoding: data, as: UTF8.self)
        guard Data(text.utf8) == data else { return nil }
        return parse(text, uniqueKeys: uniqueKeys)
    }

    private struct Reader {
        let units: [UInt16]
        let uniqueKeys: Bool
        var at = 0

        init(units: [UInt16], uniqueKeys: Bool) {
            self.units = units
            self.uniqueKeys = uniqueKeys
        }

        private func peek() -> UInt16? {
            at < units.count ? units[at] : nil
        }

        private mutating func eat(_ c: Character) -> Bool {
            guard peek() == UInt16(c.asciiValue!) else { return false }
            at += 1
            return true
        }

        mutating func skipSpace() {
            while let c = peek(), c == 0x20 || c == 0x09 || c == 0x0a || c == 0x0d { at += 1 }
        }

        mutating func value(depth: Int) -> JSONValue? {
            guard depth <= StrictJSON.maxDepth, let c = peek() else { return nil }
            switch c {
            case 0x7b: return object(depth: depth)
            case 0x5b: return array(depth: depth)
            case 0x22: return string().map { .string($0) }
            case 0x74: return literal("true", .bool(true))
            case 0x66: return literal("false", .bool(false))
            case 0x6e: return literal("null", .null)
            case 0x2d, 0x30...0x39: return number()
            default: return nil
            }
        }

        private mutating func literal(_ word: String, _ value: JSONValue) -> JSONValue? {
            for c in word.utf16 {
                guard peek() == c else { return nil }
                at += 1
            }
            return value
        }

        private mutating func object(depth: Int) -> JSONValue? {
            at += 1
            var out: [String: JSONValue] = [:]
            skipSpace()
            if eat("}") { return .object(out) }
            while true {
                skipSpace()
                guard peek() == 0x22, let key = string() else { return nil }
                skipSpace()
                guard eat(":") else { return nil }
                skipSpace()
                guard let value = value(depth: depth + 1) else { return nil }
                if uniqueKeys, out[key] != nil { return nil }
                out[key] = value
                skipSpace()
                if eat(",") { continue }
                return eat("}") ? .object(out) : nil
            }
        }

        private mutating func array(depth: Int) -> JSONValue? {
            at += 1
            var out: [JSONValue] = []
            skipSpace()
            if eat("]") { return .array(out) }
            while true {
                skipSpace()
                guard let value = value(depth: depth + 1) else { return nil }
                out.append(value)
                skipSpace()
                if eat(",") { continue }
                return eat("]") ? .array(out) : nil
            }
        }

        /// A string, its UTF-16 units decoded with each lone surrogate as U+FFFD.
        private mutating func string() -> String? {
            at += 1
            var out: [UInt16] = []
            while let c = peek() {
                at += 1
                switch c {
                case 0x22:
                    return String(decoding: out, as: UTF16.self)
                case 0x5c:
                    guard let e = peek() else { return nil }
                    at += 1
                    switch e {
                    case 0x22, 0x5c, 0x2f: out.append(e)
                    case 0x62: out.append(0x08)
                    case 0x66: out.append(0x0c)
                    case 0x6e: out.append(0x0a)
                    case 0x72: out.append(0x0d)
                    case 0x74: out.append(0x09)
                    case 0x75:
                        guard at + 4 <= units.count else { return nil }
                        var unit: UInt16 = 0
                        for h in units[at..<(at + 4)] {
                            guard let d = Self.hex(h) else { return nil }
                            unit = unit << 4 | d
                        }
                        at += 4
                        out.append(unit)
                    default:
                        return nil
                    }
                case 0x00...0x1f:
                    return nil
                default:
                    out.append(c)
                }
            }
            return nil
        }

        private static func hex(_ c: UInt16) -> UInt16? {
            switch c {
            case 0x30...0x39: return c - 0x30
            case 0x41...0x46: return c - 0x41 + 10
            case 0x61...0x66: return c - 0x61 + 10
            default: return nil
            }
        }

        /// `-? (0 | [1-9][0-9]*) (. [0-9]+)? ([eE] [+-]? [0-9]+)?`, read as the nearest double.
        private mutating func number() -> JSONValue? {
            let start = at
            func digits() -> Int {
                var n = 0
                while let c = peek(), (0x30...0x39).contains(c) {
                    at += 1
                    n += 1
                }
                return n
            }
            _ = eat("-")
            if eat("0") {
                // A leading zero stands alone: `03` is not a number.
            } else {
                guard let c = peek(), (0x31...0x39).contains(c) else { return nil }
                _ = digits()
            }
            if eat(".") {
                guard digits() > 0 else { return nil }
            }
            var negativeExponent = false
            if eat("e") || eat("E") {
                if eat("-") { negativeExponent = true } else { _ = eat("+") }
                guard digits() > 0 else { return nil }
            }
            let text = String(decoding: units[start..<at], as: UTF16.self)
            if let n = Double(text) { return .number(n) }
            // Out of range: JavaScript gives ±Infinity for a huge exponent and ±0 for a tiny one.
            let negative = text.hasPrefix("-")
            let magnitude = negativeExponent ? 0.0 : Double.infinity
            return .number(negative ? -magnitude : magnitude)
        }
    }
}
